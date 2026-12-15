//! Sends chosen files, or a whole folder, to the Recycle Bin or Trash.
//!
//! Nothing is removed for good. A drive with no bin (a network share) is
//! refused, because deleting there would be permanent. A folder that holds
//! an online-only file is refused too, and that file is not opened, so it
//! is not downloaded. Undo does not reach into the bin: a file comes back
//! from the bin itself.

use std::collections::HashSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Mutex;

use serde::Serialize;

use rusqlite::OptionalExtension;

use crate::Result;
use crate::changer;
use crate::disk::Disk;
use crate::index::Index;
use crate::library::drive_keeps_a_bin;

/// Held by tests that point the bin at a temporary folder, so two of them
/// do not change that folder at the same time.
#[cfg(test)]
pub(crate) static TRASH_LOCK: Mutex<()> = Mutex::new(());

/// Points the bin at a folder inside `scratch` for the duration of `body`.
/// The previous setting is put back even when `body` panics.
#[cfg(test)]
pub(crate) fn in_private_bin<T>(scratch: &Path, body: impl FnOnce() -> T) -> T {
    let _guard = TRASH_LOCK.lock().unwrap();
    let home = scratch.join("trash-home");
    fs::create_dir_all(&home).unwrap();
    let previous = std::env::var_os("XDG_DATA_HOME");
    unsafe { std::env::set_var("XDG_DATA_HOME", &home) };
    struct Restore(Option<std::ffi::OsString>);
    impl Drop for Restore {
        fn drop(&mut self) {
            match self.0.take() {
                Some(value) => unsafe { std::env::set_var("XDG_DATA_HOME", value) },
                None => unsafe { std::env::remove_var("XDG_DATA_HOME") },
            }
        }
    }
    let _restore = Restore(previous);
    body()
}

/// What the dialog shows before anything is deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletePreview {
    pub sentence: String,
    pub count: u32,
    pub blocked: Option<String>,
}

/// What a confirmed delete did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteDone {
    pub deleted: u32,
    pub skipped: u32,
    pub sentence: String,
    /// The items that went to the bin, so the grid can drop them at once.
    /// Empty when nothing was deleted. A folder delete does not list them:
    /// the folder leaving the library is what updates that grid.
    pub removed: Vec<u32>,
}

/// The sentence for the dialog. No file is changed.
pub fn preview(index: &Index, ids: &[i64]) -> Result<DeletePreview> {
    preview_with(index, ids, &drive_keeps_a_bin)
}

/// Sends the files to the bin, then takes them out of the index.
pub fn commit(index: &Index, ids: &[i64]) -> Result<DeleteDone> {
    commit_with(index, ids, &drive_keeps_a_bin)
}

pub(crate) fn preview_with(
    index: &Index,
    ids: &[i64],
    keeps_a_bin: &dyn Fn(&Path) -> bool,
) -> Result<DeletePreview> {
    let rows = load(index, ids)?;
    Ok(sentence_for(&rows, keeps_a_bin))
}

pub(crate) fn commit_with(
    index: &Index,
    ids: &[i64],
    keeps_a_bin: &dyn Fn(&Path) -> bool,
) -> Result<DeleteDone> {
    let rows = load(index, ids)?;
    let shown = sentence_for(&rows, keeps_a_bin);
    if shown.blocked.is_some() || rows.is_empty() {
        return Ok(DeleteDone {
            deleted: 0,
            skipped: 0,
            sentence: shown.sentence,
            removed: Vec::new(),
        });
    }

    let mut trashed = Vec::new();
    let mut skipped = 0u32;
    for row in &rows {
        if !ready(row) {
            skipped += 1;
            continue;
        }
        if trash::delete(&row.path).is_err() {
            skipped += 1;
            continue;
        }
        trashed.push(row.id);
    }
    if !trashed.is_empty() {
        let ids = trashed.clone();
        index.write(move |transaction| {
            for id in &ids {
                transaction.execute("DELETE FROM items WHERE id = ?1", [id])?;
            }
            transaction.execute(
                "UPDATE folders SET item_count = (
                     SELECT count(*) FROM items WHERE items.folder_id = folders.id
                 )",
                [],
            )?;
            Ok(())
        })?;
    }
    let deleted = trashed.len() as u32;
    let removed = trashed
        .iter()
        .filter_map(|id| u32::try_from(*id).ok())
        .collect();
    Ok(DeleteDone {
        deleted,
        skipped,
        sentence: done_sentence(deleted, skipped),
        removed,
    })
}

/// Puts a folder in the bin. False when the bin refuses it, and the folder
/// is then left where it is.
pub(crate) fn to_bin(path: &Path) -> bool {
    send_to_bin(path).is_ok()
}

/// The same as `to_bin`, keeping the reason the bin gave.
fn send_to_bin(path: &Path) -> std::result::Result<(), String> {
    trash::delete(path).map_err(|error| error.to_string())
}

fn sentence_for(rows: &[Row], keeps_a_bin: &dyn Fn(&Path) -> bool) -> DeletePreview {
    if rows.is_empty() {
        return blocked("Those items are no longer in the library.");
    }
    if rows.iter().any(|row| row.offline) {
        return blocked("This folder is offline, so nothing was deleted.");
    }
    if rows.iter().any(|row| !keeps_a_bin(&row.path)) {
        return blocked(
            "These files are on a drive with no Recycle Bin or Trash, so nothing was deleted.",
        );
    }
    let count = rows.len() as u32;
    let sentence = if count == 1 {
        "1 file goes to the Recycle Bin or Trash when you confirm. Undo will not bring it back."
            .to_owned()
    } else {
        format!(
            "{count} files go to the Recycle Bin or Trash when you confirm. Undo will not bring it back."
        )
    };
    DeletePreview {
        sentence,
        count,
        blocked: None,
    }
}

fn blocked(reason: &str) -> DeletePreview {
    DeletePreview {
        sentence: reason.to_owned(),
        count: 0,
        blocked: Some(reason.to_owned()),
    }
}

fn done_sentence(deleted: u32, skipped: u32) -> String {
    let mut sentence = if deleted == 0 {
        "Nothing was deleted.".to_owned()
    } else if deleted == 1 {
        "Deleted 1 file. It is in the Recycle Bin or Trash.".to_owned()
    } else {
        format!("Deleted {deleted} files. They are in the Recycle Bin or Trash.")
    };
    if skipped > 0 {
        sentence.push_str(&format!(" {skipped} left as they were."));
    }
    sentence
}

/// A file the bin can take: still the file the index recorded, and not a link.
fn ready(row: &Row) -> bool {
    let Ok(meta) = fs::symlink_metadata(&row.path) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return false;
    }
    let Ok((size, modified_ns)) = changer::file_stamp(&row.path) else {
        return false;
    };
    size == row.size.max(0) as u64 && modified_ns == row.modified_ns
}

#[derive(Clone)]
struct Row {
    id: i64,
    size: i64,
    modified_ns: i64,
    path: PathBuf,
    offline: bool,
}

fn load(index: &Index, ids: &[i64]) -> Result<Vec<Row>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let list = ids
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT items.id, items.name, items.size, items.modified_ns, folders.rel_path,
                library_folders.path, library_folders.offline
         FROM items
         JOIN folders ON folders.id = items.folder_id
         JOIN library_folders ON library_folders.id = folders.library_folder_id
         WHERE items.id IN ({list})"
    );
    let mut rows = index.read(|connection| {
        let mut query = connection.prepare(&sql)?;
        let found = query
            .query_map([], |row| {
                let rel_path: String = row.get(4)?;
                let root: String = row.get(5)?;
                let name: String = row.get(1)?;
                Ok((
                    row.get::<_, i64>(0)?,
                    Row {
                        id: row.get(0)?,
                        size: row.get(2)?,
                        modified_ns: row.get(3)?,
                        path: under(&root, &rel_path).join(name),
                        offline: row.get::<_, i64>(6)? != 0,
                    },
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(found)
    })?;
    let by_id: std::collections::HashMap<i64, Row> = rows.drain(..).collect();
    Ok(ids.iter().filter_map(|id| by_id.get(id).cloned()).collect())
}

fn under(root: &str, rel: &str) -> PathBuf {
    let mut path = PathBuf::from(root);
    if !rel.is_empty() {
        for part in rel.split('/') {
            path.push(part);
        }
    }
    path
}

/// Which folder the window asked to delete. A folder number is a folder the
/// library lists. A library folder plus the path below it is a folder that
/// only holds other folders, and so has no number of its own.
pub(crate) struct FolderAsk {
    pub folder_id: Option<i64>,
    pub library_folder_id: Option<i64>,
    pub rel_path: Option<String>,
}

/// What the dialog shows before a folder is deleted. Nothing is deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderDeletePreview {
    pub sentence: String,
    pub name: String,
    pub path: String,
    pub count: u32,
    pub blocked: Option<String>,
}

/// Where a folder sits, from the index alone. The disk is not touched.
struct Located {
    library_folder_id: i64,
    rel_path: String,
    /// The added folder, as the index has it.
    root_path: PathBuf,
    path: PathBuf,
    name: String,
    offline: bool,
    /// This is the folder that was added, not a folder inside it.
    root: bool,
}

/// What a confirmed folder delete did, and what the library still has to do.
pub(crate) struct FolderCommit {
    pub done: DeleteDone,
    /// The added folder itself went to the bin. The caller takes it out of
    /// the library. Its rows are still in the index until then.
    pub take_library: Option<i64>,
    /// A folder inside an added folder left the index, so the window should
    /// be told.
    pub changed: bool,
}

/// The sentence for the dialog. No file is changed, and nothing is opened.
pub(crate) fn preview_folder(
    index: &Index,
    ask: &FolderAsk,
    keeps_a_bin: &dyn Fn(&Path) -> bool,
    disk: &dyn Disk,
) -> Result<FolderDeletePreview> {
    Ok(prepare(index, ask, keeps_a_bin, disk)?.preview)
}

/// Sends one folder to the bin, then drops it from the index.
///
/// The folder is only moved. There is no second attempt that would remove
/// it for good. An online-only file stops the whole delete, and is not opened.
pub(crate) fn commit_folder(
    index: &Index,
    ask: &FolderAsk,
    keeps_a_bin: &dyn Fn(&Path) -> bool,
    disk: &dyn Disk,
) -> Result<FolderCommit> {
    let prepared = prepare(index, ask, keeps_a_bin, disk)?;
    let Some(ready) = prepared.ready else {
        return Ok(FolderCommit {
            done: DeleteDone {
                deleted: 0,
                skipped: 0,
                sentence: prepared.preview.sentence,
                removed: Vec::new(),
            },
            take_library: None,
            changed: false,
        });
    };

    let name = ready.located.name.clone();
    if let Err(error) = send_to_bin(&ready.bin_path) {
        return Ok(refused_commit(&format!(
            "\"{name}\" was not deleted. The Recycle Bin or Trash refused it ({error}). The folder is still where it was. Nothing was removed for good."
        )));
    }
    // The bin said yes. Do not touch the index unless the folder is actually
    // gone: a bin that left it in place must not be followed by a wipe.
    match fs::symlink_metadata(&ready.bin_path) {
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Ok(_) => {
            return Ok(refused_commit(&format!(
                "\"{name}\" was not deleted. The Recycle Bin or Trash did not take it. The folder is still where it was. Nothing was removed for good."
            )));
        }
        Err(error) => {
            return Ok(refused_commit(&format!(
                "\"{name}\" may be in the Recycle Bin or Trash, but Lightfolder could not check ({error}). It was not removed from the library."
            )));
        }
    }

    if ready.located.root {
        return Ok(FolderCommit {
            done: DeleteDone {
                deleted: 1,
                skipped: 0,
                sentence: deleted_sentence(&name),
                removed: Vec::new(),
            },
            take_library: Some(ready.located.library_folder_id),
            changed: false,
        });
    }

    if let Err(error) = forget(
        index,
        ready.located.library_folder_id,
        &ready.located.rel_path,
    ) {
        return Ok(FolderCommit {
            done: DeleteDone {
                deleted: 1,
                skipped: 0,
                sentence: format!(
                    "\"{name}\" is in the Recycle Bin or Trash, but it is still listed. {error}"
                ),
                removed: Vec::new(),
            },
            take_library: None,
            changed: false,
        });
    }
    Ok(FolderCommit {
        done: DeleteDone {
            deleted: 1,
            skipped: 0,
            sentence: deleted_sentence(&name),
            removed: Vec::new(),
        },
        take_library: None,
        changed: true,
    })
}

struct Prepared {
    preview: FolderDeletePreview,
    ready: Option<Ready>,
}

struct Ready {
    located: Located,
    /// The real folder, not a link, and still inside the added folder.
    bin_path: PathBuf,
}

fn refused_commit(sentence: &str) -> FolderCommit {
    FolderCommit {
        done: DeleteDone {
            deleted: 0,
            skipped: 1,
            sentence: sentence.to_owned(),
            removed: Vec::new(),
        },
        take_library: None,
        changed: false,
    }
}

fn prepare(
    index: &Index,
    ask: &FolderAsk,
    keeps_a_bin: &dyn Fn(&Path) -> bool,
    disk: &dyn Disk,
) -> Result<Prepared> {
    let Some(located) = locate(index, ask)? else {
        let sentence = "That folder is no longer in the library.".to_owned();
        return Ok(Prepared {
            preview: FolderDeletePreview {
                sentence: sentence.clone(),
                name: String::new(),
                path: String::new(),
                count: 0,
                blocked: Some(sentence),
            },
            ready: None,
        });
    };
    let rows = folders_of(index, located.library_folder_id)?;
    if !located.root && ids_under(&rows, &located.rel_path).is_empty() {
        let sentence = "That folder is no longer in the library.".to_owned();
        return Ok(Prepared {
            preview: FolderDeletePreview {
                sentence: sentence.clone(),
                name: located.name,
                path: plain_text(&located.path.display().to_string()),
                count: 0,
                blocked: Some(sentence),
            },
            ready: None,
        });
    }

    let name = located.name.clone();
    let path = located.path.clone();
    if located.offline {
        return Ok(stopped(blocked_at(
            &name,
            &path,
            format!("\"{name}\" is offline, so nothing was deleted."),
        )));
    }
    if !keeps_a_bin(&path) {
        return Ok(stopped(blocked_at(
            &name,
            &path,
            format!(
                "\"{name}\" is on a drive with no Recycle Bin or Trash, so nothing was deleted. Deleting it there would remove it for good."
            ),
        )));
    }

    let bin_path = match examine(&located, disk)? {
        Ok(bin_path) => bin_path,
        Err(sentence) => return Ok(stopped(blocked_at(&name, &path, sentence))),
    };

    let count = listed_count(&rows, &located.rel_path);
    let sentence = format!(
        "\"{name}\" goes to the Recycle Bin or Trash when you confirm. This is not Hide, and it is not Remove from library. Undo will not bring it back."
    );
    Ok(Prepared {
        preview: FolderDeletePreview {
            sentence,
            name,
            path: plain_text(&path.display().to_string()),
            count,
            blocked: None,
        },
        ready: Some(Ready { located, bin_path }),
    })
}

fn stopped(preview: FolderDeletePreview) -> Prepared {
    Prepared {
        preview,
        ready: None,
    }
}

fn blocked_at(name: &str, path: &Path, sentence: String) -> FolderDeletePreview {
    FolderDeletePreview {
        sentence: sentence.clone(),
        name: name.to_owned(),
        path: plain_text(&path.display().to_string()),
        count: 0,
        blocked: Some(sentence),
    }
}

fn deleted_sentence(name: &str) -> String {
    format!(
        "Deleted the folder \"{name}\". It is in the Recycle Bin or Trash. Restore it from there to get it back. Undo will not bring it back."
    )
}

/// Reads names and attributes only. Never opens a file, so an online-only
/// file is not downloaded. A link is not followed. The folder that would be
/// sent to the bin has to be the real folder, still inside the added folder.
fn examine(located: &Located, disk: &dyn Disk) -> Result<std::result::Result<PathBuf, String>> {
    let name = &located.name;
    let path = &located.path;
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(Err(format!(
                "\"{name}\" is no longer there, so nothing was deleted."
            )));
        }
        Err(error) => return Ok(Err(could_not_look(name, &error))),
    };
    if meta.file_type().is_symlink() {
        return Ok(Err(format!(
            "\"{name}\" is a link, not the folder itself, so nothing was deleted."
        )));
    }
    if !meta.is_dir() {
        return Ok(Err(format!(
            "\"{name}\" is not a folder, so nothing was deleted."
        )));
    }
    // Before the path is resolved: resolving a cloud-only folder can fetch it.
    match disk.is_cloud_only(path) {
        Ok(true) => {
            return Ok(Err(format!(
                "\"{name}\" is online only, so nothing was deleted and nothing was downloaded."
            )));
        }
        Ok(false) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(Err(format!(
                "\"{name}\" is no longer there, so nothing was deleted."
            )));
        }
        Err(error) => return Ok(Err(could_not_look(name, &error))),
    }

    let canonical = match dunce::canonicalize(path) {
        Ok(canonical) => canonical,
        Err(error) => return Ok(Err(could_not_look(name, &error))),
    };
    let root = match dunce::canonicalize(&located.root_path) {
        Ok(root) => root,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(Err(format!(
                "\"{name}\" is no longer there, so nothing was deleted."
            )));
        }
        Err(error) => return Ok(Err(could_not_look(name, &error))),
    };
    if !canonical.starts_with(&root) {
        return Ok(Err(format!(
            "\"{name}\" is not inside the library folder, so nothing was deleted."
        )));
    }
    let resolved = match fs::symlink_metadata(&canonical) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(Err(format!(
                "\"{name}\" is no longer there, so nothing was deleted."
            )));
        }
        Err(error) => return Ok(Err(could_not_look(name, &error))),
    };
    if resolved.file_type().is_symlink() || !resolved.is_dir() {
        return Ok(Err(format!(
            "\"{name}\" is a link, not the folder itself, so nothing was deleted."
        )));
    }
    match disk.is_cloud_only(&canonical) {
        Ok(true) => {
            return Ok(Err(format!(
                "\"{name}\" is online only, so nothing was deleted and nothing was downloaded."
            )));
        }
        Ok(false) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(Err(format!(
                "\"{name}\" is no longer there, so nothing was deleted."
            )));
        }
        Err(error) => return Ok(Err(could_not_look(name, &error))),
    }
    match walk(&canonical, name, disk)? {
        Ok(()) => Ok(Ok(canonical)),
        Err(sentence) => Ok(Err(sentence)),
    }
}

fn could_not_look(name: &str, error: &io::Error) -> String {
    format!(
        "\"{name}\" was not deleted. Lightfolder could not look through it ({error}). Nothing was downloaded, and the folder is still where it was."
    )
}

/// Looks through `dir`. A link is skipped, not opened and not followed.
/// A directory we have already seen is skipped, so a folder that contains
/// itself cannot make this run forever.
fn walk(dir: &Path, folder_name: &str, disk: &dyn Disk) -> Result<std::result::Result<(), String>> {
    let mut pending = vec![dir.to_path_buf()];
    let mut seen = HashSet::new();
    if let Ok(meta) = fs::symlink_metadata(dir)
        && let Some(key) = directory_key(&meta)
    {
        seen.insert(key);
    }
    while let Some(current) = pending.pop() {
        let entries = match fs::read_dir(&current) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Ok(Err(could_not_look(folder_name, &error))),
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => return Ok(Err(could_not_look(folder_name, &error))),
            };
            let child = entry.path();
            let meta = match fs::symlink_metadata(&child) {
                Ok(meta) => meta,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Ok(Err(could_not_look(folder_name, &error))),
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            let online = match disk.is_cloud_only(&child) {
                Ok(online) => online,
                Err(error) if error.kind() == ErrorKind::NotFound => false,
                Err(error) => return Ok(Err(could_not_look(folder_name, &error))),
            };
            if online {
                let file = child
                    .file_name()
                    .map(|file| file.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "A file".to_owned());
                let file = plain_text(&file);
                return Ok(Err(format!(
                    "\"{folder_name}\" was not deleted. {file} is online only, so moving this folder could download it. Nothing was downloaded, and the folder is still where it was."
                )));
            }
            if meta.is_dir() {
                if let Some(key) = directory_key(&meta)
                    && !seen.insert(key)
                {
                    continue;
                }
                pending.push(child);
            }
        }
    }
    Ok(Ok(()))
}

#[cfg(unix)]
fn directory_key(meta: &fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn directory_key(_meta: &fs::Metadata) -> Option<(u64, u64)> {
    None
}

/// The folder's path from the index, or `None` when it is not one this
/// library knows. The disk is not touched.
pub(crate) fn folder_path(index: &Index, ask: &FolderAsk) -> Result<Option<PathBuf>> {
    Ok(locate(index, ask)?.map(|located| located.path))
}

fn locate(index: &Index, ask: &FolderAsk) -> Result<Option<Located>> {
    if let Some(folder_id) = ask.folder_id {
        let found: Option<(String, i64, String, bool)> = index.read(|connection| {
            connection
                .query_row(
                    "SELECT folders.rel_path, folders.library_folder_id, library_folders.path,
                            library_folders.offline
                     FROM folders
                     JOIN library_folders ON library_folders.id = folders.library_folder_id
                     WHERE folders.id = ?1",
                    [folder_id],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get::<_, i64>(3)? != 0,
                        ))
                    },
                )
                .optional()
        })?;
        let Some((rel_path, library_folder_id, root, offline)) = found else {
            return Ok(None);
        };
        let Some(path) = push_rel(Path::new(&root), &rel_path) else {
            return Ok(None);
        };
        return Ok(Some(located_at(
            library_folder_id,
            rel_path,
            path,
            Path::new(&root),
            offline,
        )));
    }

    let Some(library_folder_id) = ask.library_folder_id else {
        return Ok(None);
    };
    let Some(rel_path) = ask.rel_path.as_deref() else {
        return Ok(None);
    };
    let found: Option<(String, bool)> = index.read(|connection| {
        connection
            .query_row(
                "SELECT path, offline FROM library_folders WHERE id = ?1",
                [library_folder_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? != 0)),
            )
            .optional()
    })?;
    let Some((root, offline)) = found else {
        return Ok(None);
    };
    let Some(path) = push_rel(Path::new(&root), rel_path) else {
        return Ok(None);
    };
    if !rel_path.is_empty() {
        let rows = folders_of(index, library_folder_id)?;
        if ids_under(&rows, rel_path).is_empty() {
            return Ok(None);
        }
    }
    Ok(Some(located_at(
        library_folder_id,
        rel_path.to_owned(),
        path,
        Path::new(&root),
        offline,
    )))
}

fn located_at(
    library_folder_id: i64,
    rel_path: String,
    path: PathBuf,
    root: &Path,
    offline: bool,
) -> Located {
    let name = display_name(root, &rel_path);
    Located {
        library_folder_id,
        root: rel_path.is_empty(),
        rel_path,
        root_path: root.to_path_buf(),
        path,
        name,
        offline,
    }
}

/// Joins `rel` onto `root` only when every part is a plain name. `..` and
/// an empty part are refused, so the path cannot climb out of the folder.
fn push_rel(root: &Path, rel: &str) -> Option<PathBuf> {
    if rel.contains('\\') || rel.contains('\0') {
        return None;
    }
    let mut path = root.to_path_buf();
    if rel.is_empty() {
        return Some(path);
    }
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return None;
        }
        path.push(part);
    }
    if path.starts_with(root) {
        Some(path)
    } else {
        None
    }
}

fn display_name(root: &Path, rel: &str) -> String {
    let raw = if rel.is_empty() {
        root.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "this folder".to_owned())
    } else {
        rel.rsplit('/').next().unwrap_or("this folder").to_owned()
    };
    plain_name(&raw)
}

fn plain_name(name: &str) -> String {
    let cleaned = plain_text(name);
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        "this folder".to_owned()
    } else {
        cleaned.to_owned()
    }
}

fn plain_text(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn covers(path: &str, root: &str) -> bool {
    if root.is_empty() {
        return true;
    }
    path == root || path.starts_with(&format!("{root}/"))
}

fn folders_of(index: &Index, library_folder_id: i64) -> Result<Vec<(i64, String, i64)>> {
    index.read(|connection| {
        let mut query = connection
            .prepare("SELECT id, rel_path, item_count FROM folders WHERE library_folder_id = ?1")?;
        let rows = query
            .query_map([library_folder_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

fn ids_under(rows: &[(i64, String, i64)], rel: &str) -> Vec<i64> {
    rows.iter()
        .filter(|(_, path, _)| covers(path, rel))
        .map(|(id, _, _)| *id)
        .collect()
}

fn listed_count(rows: &[(i64, String, i64)], rel: &str) -> u32 {
    rows.iter()
        .filter(|(_, path, _)| covers(path, rel))
        .map(|(_, _, count)| u32::try_from((*count).max(0)).unwrap_or(u32::MAX))
        .fold(0u32, |sum, count| sum.saturating_add(count))
}

fn forget(index: &Index, library_folder_id: i64, rel: &str) -> Result<()> {
    let rows = folders_of(index, library_folder_id)?;
    let ids = ids_under(&rows, rel);
    if ids.is_empty() {
        return Ok(());
    }
    index.write(move |transaction| {
        for id in &ids {
            transaction.execute("DELETE FROM folders WHERE id = ?1", [id])?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;
    use rusqlite::params;
    use std::io::Write;

    fn write_file(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = fs::File::create(path).unwrap();
        file.write_all(bytes).unwrap();
    }

    struct Sample {
        _scratch: tempfile::TempDir,
        index: Index,
        photo: PathBuf,
        id: i64,
    }

    fn sample() -> Sample {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("Photos");
        let photo = root.join("Lisbon").join("a.jpg");
        write_file(&photo, b"photo-a");
        write_file(&root.join("Lisbon").join("a.jpg.xmp"), b"sidecar");
        let index = Index::open(&scratch.path().join("index.db")).unwrap();
        let (size, modified) = changer::file_stamp(&photo).unwrap();
        let root_text = root.display().to_string();
        index
            .write(move |transaction| {
                transaction.execute(
                    "INSERT INTO library_folders (path, added_at_ms) VALUES (?1, 0)",
                    [root_text],
                )?;
                let library_id = transaction.last_insert_rowid();
                transaction.execute(
                    "INSERT INTO folders (library_folder_id, rel_path, item_count) VALUES (?1, 'Lisbon', 1)",
                    [library_id],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns)
                     SELECT id, 'a.jpg', 0, ?1, ?2 FROM folders WHERE rel_path = 'Lisbon'",
                    params![size as i64, modified],
                )?;
                Ok(())
            })
            .unwrap();
        let id: i64 = index
            .read(|connection| {
                connection.query_row("SELECT id FROM items WHERE name = 'a.jpg'", [], |row| {
                    row.get(0)
                })
            })
            .unwrap();
        Sample {
            _scratch: scratch,
            index,
            photo,
            id,
        }
    }

    fn with_a_private_bin<T>(sample: &Sample, body: impl FnOnce() -> T) -> T {
        in_private_bin(sample._scratch.path(), body)
    }

    #[test]
    fn a_delete_goes_to_the_bin_and_leaves_the_sidecar() {
        let sample = sample();
        let shown = preview(&sample.index, &[sample.id]).unwrap();
        assert!(shown.blocked.is_none(), "{}", shown.sentence);
        assert!(shown.sentence.contains("Recycle Bin or Trash"));
        assert!(shown.sentence.contains("Undo will not"));
        assert!(!shown.sentence.contains("restore it"), "{}", shown.sentence);
        assert!(sample.photo.exists());

        let done = with_a_private_bin(&sample, || commit(&sample.index, &[sample.id]).unwrap());
        assert_eq!(done.deleted, 1, "{}", done.sentence);
        assert_eq!(done.removed, vec![u32::try_from(sample.id).unwrap()]);
        assert!(!sample.photo.exists());
        assert_eq!(
            fs::read(sample.photo.with_file_name("a.jpg.xmp")).unwrap(),
            b"sidecar"
        );
        let left: i64 = sample
            .index
            .read(|connection| {
                connection.query_row("SELECT count(*) FROM items", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(left, 0);

        let again = preview(&sample.index, &[sample.id]).unwrap();
        assert!(again.blocked.is_some(), "{}", again.sentence);
    }

    #[test]
    fn a_changed_file_and_a_drive_with_no_bin_are_left() {
        let sample = sample();
        fs::write(&sample.photo, b"photo-a-edited").unwrap();
        let done = commit(&sample.index, &[sample.id]).unwrap();
        assert_eq!(done.deleted, 0, "{}", done.sentence);
        assert!(done.removed.is_empty());
        assert!(sample.photo.exists());
        assert!(done.sentence.contains("left as they were"));

        fs::write(&sample.photo, b"photo-a").unwrap();
        // The stamp no longer matches, so this copy is also left. The no-bin
        // case is checked before that, on the sentence.
        let blocked = preview_with(&sample.index, &[sample.id], &|_| false).unwrap();
        assert!(
            blocked.blocked.unwrap().contains("no Recycle Bin"),
            "{}",
            blocked.sentence
        );
        let done = commit_with(&sample.index, &[sample.id], &|_| false).unwrap();
        assert_eq!(done.deleted, 0);
        assert!(sample.photo.exists());
    }

    #[test]
    fn an_offline_folder_is_not_deleted() {
        let sample = sample();
        sample
            .index
            .write(|transaction| {
                transaction.execute("UPDATE library_folders SET offline = 1", [])?;
                Ok(())
            })
            .unwrap();
        let shown = preview(&sample.index, &[sample.id]).unwrap();
        assert_eq!(
            shown.blocked.as_deref(),
            Some("This folder is offline, so nothing was deleted.")
        );
        assert!(sample.photo.exists());
    }

    struct Tree {
        scratch: tempfile::TempDir,
        index: Index,
        root: PathBuf,
        trip_id: i64,
        library_id: i64,
    }

    fn tree() -> Tree {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("Photos");
        fs::create_dir_all(root.join("Trip").join("nested")).unwrap();
        fs::create_dir_all(root.join("Trip extra")).unwrap();
        fs::write(root.join("Trip").join("a.jpg"), b"photo-a").unwrap();
        fs::write(root.join("Trip").join("readme.txt"), b"readme").unwrap();
        fs::write(root.join("Trip").join("nested").join("c.jpg"), b"photo-c").unwrap();
        fs::write(root.join("Trip extra").join("b.jpg"), b"photo-b").unwrap();
        fs::write(root.join("top.jpg"), b"top").unwrap();
        fs::write(scratch.path().join("outside.txt"), b"outside").unwrap();
        let index = Index::open(&scratch.path().join("index.db")).unwrap();
        let root_text = root.display().to_string();
        index
            .write(move |transaction| {
                transaction.execute(
                    "INSERT INTO library_folders (path, added_at_ms) VALUES (?1, 0)",
                    [root_text],
                )?;
                let library_id = transaction.last_insert_rowid();
                for (rel, count) in [
                    ("", 1_i64),
                    ("Trip", 1),
                    ("Trip/nested", 1),
                    ("Trip extra", 1),
                ] {
                    transaction.execute(
                        "INSERT INTO folders (library_folder_id, rel_path, item_count)
                         VALUES (?1, ?2, ?3)",
                        params![library_id, rel, count],
                    )?;
                }
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns)
                     SELECT id, 'a.jpg', 0, 7, 1 FROM folders WHERE rel_path = 'Trip'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        let (library_id, trip_id) = index
            .read(|connection| {
                Ok((
                    connection.query_row("SELECT id FROM library_folders", [], |row| row.get(0))?,
                    connection.query_row(
                        "SELECT id FROM folders WHERE rel_path = 'Trip'",
                        [],
                        |row| row.get(0),
                    )?,
                ))
            })
            .unwrap();
        Tree {
            scratch,
            index,
            root,
            trip_id,
            library_id,
        }
    }

    fn by_id(id: i64) -> FolderAsk {
        FolderAsk {
            folder_id: Some(id),
            library_folder_id: None,
            rel_path: None,
        }
    }

    fn by_place(library_id: i64, rel: &str) -> FolderAsk {
        FolderAsk {
            folder_id: None,
            library_folder_id: Some(library_id),
            rel_path: Some(rel.to_owned()),
        }
    }

    fn folder_rows(index: &Index) -> Vec<String> {
        index
            .read(|connection| {
                let mut query =
                    connection.prepare("SELECT rel_path FROM folders ORDER BY rel_path")?;
                let rows = query
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?;
                Ok(rows)
            })
            .unwrap()
    }

    /// True when `bytes` is sitting in the private bin. Links are not followed.
    fn bytes_under(dir: &Path, bytes: &[u8]) -> bool {
        let Ok(entries) = fs::read_dir(dir) else {
            return false;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if bytes_under(&path, bytes) {
                    return true;
                }
            } else if meta.is_file() && fs::read(&path).ok().as_deref() == Some(bytes) {
                return true;
            }
        }
        false
    }

    #[test]
    fn deleting_a_folder_sends_the_whole_folder_to_the_bin() {
        let tree = tree();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                tree.scratch.path().join("outside.txt"),
                tree.root.join("Trip").join("shortcut"),
            )
            .unwrap();
        }
        let disk = crate::disk::testing::TestDisk::default();
        let shown = preview_folder(&tree.index, &by_id(tree.trip_id), &|_| true, &disk).unwrap();
        assert!(shown.blocked.is_none(), "{}", shown.sentence);
        assert!(shown.sentence.contains("\"Trip\""), "{}", shown.sentence);
        assert!(shown.sentence.contains("not Hide"), "{}", shown.sentence);
        assert!(
            shown.sentence.contains("not Remove from library"),
            "{}",
            shown.sentence
        );
        assert!(
            shown.sentence.contains("Recycle Bin or Trash"),
            "{}",
            shown.sentence
        );
        assert!(
            shown.sentence.contains("Undo will not"),
            "{}",
            shown.sentence
        );
        assert!(!shown.sentence.contains("restore it"), "{}", shown.sentence);
        assert!(
            !shown.sentence.contains("library lists"),
            "{}",
            shown.sentence
        );
        assert_eq!(shown.count, 2);
        assert!(disk.opened().is_empty());

        let done = in_private_bin(tree.scratch.path(), || {
            commit_folder(&tree.index, &by_id(tree.trip_id), &|_| true, &disk).unwrap()
        });
        assert_eq!(done.done.deleted, 1, "{}", done.done.sentence);
        assert!(done.done.sentence.contains("Recycle Bin or Trash"));
        assert!(done.take_library.is_none());
        assert!(done.changed);
        assert!(!tree.root.join("Trip").exists());
        assert_eq!(
            fs::read(tree.root.join("Trip extra").join("b.jpg")).unwrap(),
            b"photo-b"
        );
        assert_eq!(fs::read(tree.root.join("top.jpg")).unwrap(), b"top");
        assert_eq!(
            fs::read(tree.scratch.path().join("outside.txt")).unwrap(),
            b"outside"
        );
        // Linux puts the bin under XDG_DATA_HOME, which this test points at
        // a private folder, so the bytes can be found there. macOS uses the
        // real Trash, and that setting does not change it. The folder being
        // gone, and the call succeeding, is what shows it was trashed.
        #[cfg(target_os = "linux")]
        {
            let home = tree.scratch.path().join("trash-home");
            assert!(
                bytes_under(&home, b"photo-a"),
                "the photo was removed for good"
            );
            assert!(
                bytes_under(&home, b"readme"),
                "a file the library does not list was removed for good"
            );
            assert!(
                bytes_under(&home, b"photo-c"),
                "a folder inside was removed for good"
            );
            assert!(!bytes_under(&home, b"photo-b"));
            assert!(!bytes_under(&home, b"outside"));
        }
        assert_eq!(
            folder_rows(&tree.index),
            vec![String::new(), "Trip extra".to_owned()]
        );
        let items: i64 = tree
            .index
            .read(|connection| {
                connection.query_row("SELECT count(*) FROM items", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(items, 0);
        assert!(disk.opened().is_empty());
    }

    #[test]
    fn deleting_a_nested_folder_leaves_the_folder_around_it() {
        let tree = tree();
        let disk = crate::disk::testing::TestDisk::default();
        let done = in_private_bin(tree.scratch.path(), || {
            commit_folder(
                &tree.index,
                &by_place(tree.library_id, "Trip/nested"),
                &|_| true,
                &disk,
            )
            .unwrap()
        });
        assert_eq!(done.done.deleted, 1, "{}", done.done.sentence);
        assert!(done.done.sentence.contains("\"nested\""));
        assert!(!tree.root.join("Trip").join("nested").exists());
        assert_eq!(
            fs::read(tree.root.join("Trip").join("a.jpg")).unwrap(),
            b"photo-a"
        );
        assert_eq!(
            fs::read(tree.root.join("Trip").join("readme.txt")).unwrap(),
            b"readme"
        );
        assert_eq!(
            folder_rows(&tree.index),
            vec![String::new(), "Trip".to_owned(), "Trip extra".to_owned()]
        );
        assert!(disk.opened().is_empty());
    }

    #[test]
    fn an_online_only_file_stops_the_folder_delete_and_is_not_opened() {
        let tree = tree();
        let disk = crate::disk::testing::TestDisk::default();
        disk.mark_cloud_only("a.jpg");
        let shown = preview_folder(
            &tree.index,
            &by_place(tree.library_id, "Trip"),
            &|_| true,
            &disk,
        )
        .unwrap();
        let blocked = shown.blocked.expect(&shown.sentence);
        assert!(blocked.contains("a.jpg"), "{blocked}");
        assert!(blocked.contains("online only"), "{blocked}");
        assert!(blocked.contains("Nothing was downloaded"), "{blocked}");
        let done = commit_folder(
            &tree.index,
            &by_place(tree.library_id, "Trip"),
            &|_| true,
            &disk,
        )
        .unwrap();
        assert_eq!(done.done.deleted, 0, "{}", done.done.sentence);
        assert_eq!(
            fs::read(tree.root.join("Trip").join("a.jpg")).unwrap(),
            b"photo-a"
        );
        assert!(disk.opened().is_empty());

        let disk = crate::disk::testing::TestDisk::default();
        disk.mark_cloud_only("nested");
        let shown = preview_folder(&tree.index, &by_id(tree.trip_id), &|_| true, &disk).unwrap();
        let blocked = shown.blocked.expect(&shown.sentence);
        assert!(blocked.contains("nested"), "{blocked}");
        assert!(blocked.contains("Nothing was downloaded"), "{blocked}");
        assert!(
            tree.root
                .join("Trip")
                .join("nested")
                .join("c.jpg")
                .is_file()
        );
        assert!(disk.opened().is_empty());
    }

    #[test]
    fn a_folder_on_a_drive_with_no_bin_or_offline_or_missing_is_left() {
        let tree = tree();
        let disk = crate::disk::testing::TestDisk::default();
        let shown = preview_folder(&tree.index, &by_id(tree.trip_id), &|_| false, &disk).unwrap();
        assert!(
            shown.blocked.unwrap().contains("no Recycle Bin"),
            "{}",
            shown.sentence
        );
        let done = commit_folder(&tree.index, &by_id(tree.trip_id), &|_| false, &disk).unwrap();
        assert_eq!(done.done.deleted, 0);
        assert!(tree.root.join("Trip").join("a.jpg").is_file());

        tree.index
            .write(|transaction| {
                transaction.execute("UPDATE library_folders SET offline = 1", [])?;
                Ok(())
            })
            .unwrap();
        let shown = preview_folder(&tree.index, &by_id(tree.trip_id), &|_| true, &disk).unwrap();
        assert!(
            shown.blocked.unwrap().contains("offline"),
            "{}",
            shown.sentence
        );
        assert!(tree.root.join("Trip").exists());

        tree.index
            .write(|transaction| {
                transaction.execute("UPDATE library_folders SET offline = 0", [])?;
                Ok(())
            })
            .unwrap();
        fs::remove_dir_all(tree.root.join("Trip")).unwrap();
        let shown = preview_folder(&tree.index, &by_id(tree.trip_id), &|_| true, &disk).unwrap();
        assert!(
            shown.blocked.unwrap().contains("no longer there"),
            "{}",
            shown.sentence
        );
        assert_eq!(folder_rows(&tree.index).len(), 4);

        let shown = preview_folder(
            &tree.index,
            &by_place(tree.library_id, "Trip/../../outside.txt"),
            &|_| true,
            &disk,
        )
        .unwrap();
        assert!(
            shown.blocked.unwrap().contains("no longer in the library"),
            "{}",
            shown.sentence
        );
        assert_eq!(
            fs::read(tree.scratch.path().join("outside.txt")).unwrap(),
            b"outside"
        );
        assert!(disk.opened().is_empty());
    }

    #[test]
    fn deleting_the_added_folder_asks_for_it_to_leave_the_library() {
        let tree = tree();
        let disk = crate::disk::testing::TestDisk::default();
        let done = in_private_bin(tree.scratch.path(), || {
            commit_folder(
                &tree.index,
                &by_place(tree.library_id, ""),
                &|_| true,
                &disk,
            )
            .unwrap()
        });
        assert_eq!(done.done.deleted, 1, "{}", done.done.sentence);
        assert_eq!(done.take_library, Some(tree.library_id));
        assert!(!done.changed);
        assert!(!tree.root.exists());
        let libraries: i64 = tree
            .index
            .read(|connection| {
                connection.query_row("SELECT count(*) FROM library_folders", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(libraries, 1);
        assert_eq!(folder_rows(&tree.index).len(), 4);
        assert!(disk.opened().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_folder_and_one_that_cannot_be_read_are_left() {
        use std::os::unix::fs::PermissionsExt;

        let tree = tree();
        let link = tree.root.join("Link");
        std::os::unix::fs::symlink(tree.root.join("Trip"), &link).unwrap();
        let library_id = tree.library_id;
        tree.index
            .write(move |transaction| {
                transaction.execute(
                    "INSERT INTO folders (library_folder_id, rel_path, item_count)
                     VALUES (?1, 'Link', 0)",
                    [library_id],
                )?;
                Ok(())
            })
            .unwrap();
        let disk = crate::disk::testing::TestDisk::default();
        let shown = preview_folder(
            &tree.index,
            &by_place(tree.library_id, "Link"),
            &|_| true,
            &disk,
        )
        .unwrap();
        assert!(
            shown.blocked.unwrap().contains("link"),
            "{}",
            shown.sentence
        );
        assert_eq!(
            fs::read(tree.root.join("Trip").join("a.jpg")).unwrap(),
            b"photo-a"
        );

        let locked = tree.root.join("Trip").join("locked");
        fs::create_dir(&locked).unwrap();
        fs::write(locked.join("secret.jpg"), b"secret").unwrap();
        struct Restore(PathBuf);
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
            }
        }
        let _restore = Restore(locked.clone());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o0)).unwrap();
        let shown = preview_folder(&tree.index, &by_id(tree.trip_id), &|_| true, &disk).unwrap();
        assert!(
            shown.blocked.unwrap().contains("could not look"),
            "{}",
            shown.sentence
        );
        let done = commit_folder(&tree.index, &by_id(tree.trip_id), &|_| true, &disk).unwrap();
        assert_eq!(done.done.deleted, 0, "{}", done.done.sentence);
        assert!(tree.root.join("Trip").join("a.jpg").is_file());
        assert!(disk.opened().is_empty());
    }
}
