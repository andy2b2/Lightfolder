//! Sends chosen files to the Recycle Bin or Trash.
//!
//! Nothing is removed for good. A drive with no bin (a network share) is
//! refused, because deleting there would be permanent. Undo does not reach
//! into the bin: a file comes back from the bin itself.

use std::fs;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Mutex;

use serde::Serialize;

use crate::Result;
use crate::changer;
use crate::index::Index;
use crate::library::drive_keeps_a_bin;

/// Held by tests that point the bin at a temporary folder, so two of them
/// do not change that folder at the same time.
#[cfg(test)]
pub(crate) static TRASH_LOCK: Mutex<()> = Mutex::new(());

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
    Ok(DeleteDone {
        deleted,
        skipped,
        sentence: done_sentence(deleted, skipped),
    })
}

/// Puts a folder in the bin. False when the bin refuses it, and the folder
/// is then left where it is.
pub(crate) fn to_bin(path: &Path) -> bool {
    trash::delete(path).is_ok()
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
        "Delete 1 file? It will go to the Recycle Bin or Trash. To get it back, restore it from there. Undo will not bring it back.".to_owned()
    } else {
        format!(
            "Delete {count} files? They will go to the Recycle Bin or Trash. To get one back, restore it from there. Undo will not bring it back."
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
        let _guard = TRASH_LOCK.lock().unwrap();
        let home = sample._scratch.path().join("trash-home");
        fs::create_dir_all(&home).unwrap();
        let previous = std::env::var_os("XDG_DATA_HOME");
        unsafe { std::env::set_var("XDG_DATA_HOME", &home) };
        let result = body();
        match previous {
            Some(value) => unsafe { std::env::set_var("XDG_DATA_HOME", value) },
            None => unsafe { std::env::remove_var("XDG_DATA_HOME") },
        }
        result
    }

    #[test]
    fn a_delete_goes_to_the_bin_and_leaves_the_sidecar() {
        let sample = sample();
        let shown = preview(&sample.index, &[sample.id]).unwrap();
        assert!(shown.blocked.is_none(), "{}", shown.sentence);
        assert!(shown.sentence.contains("Recycle Bin or Trash"));
        assert!(shown.sentence.contains("Undo will not"));
        assert!(sample.photo.exists());

        let done = with_a_private_bin(&sample, || commit(&sample.index, &[sample.id]).unwrap());
        assert_eq!(done.deleted, 1, "{}", done.sentence);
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
}
