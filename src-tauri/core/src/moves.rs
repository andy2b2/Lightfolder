//! Moving, splitting, and merging folders of photos.
//!
//! The window asks for a preview first, shows that sentence, and only then
//! asks for the move. The move itself is done by `changer`, which writes the
//! plan into the index before the first file changes.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::OptionalExtension;
use rusqlite::params;
use serde::Serialize;

use crate::Result;
use crate::changer::{self, MoveRequest};
use crate::index::Index;

/// What the window asked to do. Nothing is changed while building a preview.
#[derive(Debug, Clone)]
pub enum Ask {
    /// Move these items into a folder that is already in the library.
    Items { ids: Vec<i64>, dest_folder: i64 },
    /// Make a new folder next to the files' folder and move them into it.
    NewFolder { ids: Vec<i64>, name: String },
    /// Move the photos and videos directly inside one folder into another.
    /// Subfolders stay where they are.
    Merge { source: i64, dest: i64 },
}

/// The sentence shown before anything happens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovePreview {
    pub sentence: String,
    pub count: u32,
    pub renamed: u32,
    /// Set when the move must not start. `sentence` says why.
    pub blocked: Option<String>,
}

/// What a confirmed move, or an undo, did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveDone {
    pub moved: u32,
    pub skipped: u32,
    pub sentence: String,
}

/// The sentence for the dialog. No file is changed.
pub fn preview(index: &Index, ask: &Ask) -> Result<MovePreview> {
    let plan = plan(index, ask)?;
    Ok(preview_of(&plan))
}

/// Does the move the preview described.
pub fn commit(index: &Index, ask: &Ask) -> Result<MoveDone> {
    let plan = plan(index, ask)?;
    let shown = preview_of(&plan);
    if shown.blocked.is_some() || plan.requests.is_empty() {
        return Ok(MoveDone {
            moved: 0,
            skipped: 0,
            sentence: shown.sentence,
        });
    }
    if let Some(folder) = &plan.create {
        fs::create_dir(&folder.path)?;
        if let Err(error) = insert_folder(index, folder.library_id, folder.rel.clone()) {
            let _ = fs::remove_dir(&folder.path);
            return Err(error);
        }
    }
    let report = match changer::move_files(index, &plan.requests, false) {
        Ok(report) => report,
        Err(error) => {
            recount(index)?;
            return Err(error);
        }
    };
    recount(index)?;
    if report.moved.is_empty()
        && let Some(folder) = &plan.create
    {
        let _ = fs::remove_dir(&folder.path);
        let rel = folder.rel.clone();
        let library_id = folder.library_id;
        index.write(move |transaction| {
            transaction.execute(
                "DELETE FROM folders WHERE library_folder_id = ?1 AND rel_path = ?2 AND item_count = 0",
                params![library_id, rel],
            )?;
            Ok(())
        })?;
    }
    if let Some((folder_id, path)) = &plan.remove_source_if_empty
        && retire_merged_source(path)
    {
        let folder_id = *folder_id;
        index.write(move |transaction| {
            transaction.execute("DELETE FROM folders WHERE id = ?1", [folder_id])?;
            Ok(())
        })?;
    }
    let moved = report.moved.len() as u32;
    let skipped = report.skipped.len() as u32;
    let mut sentence = format!("Moved {moved} files to {}.", plan.dest_name);
    if skipped > 0 {
        sentence.push_str(&format!(" {skipped} left as they were."));
    }
    Ok(MoveDone {
        moved,
        skipped,
        sentence,
    })
}

/// Puts back the latest move. A file that changed since is left in place.
pub fn undo(index: &Index) -> Result<Option<MoveDone>> {
    let Some(report) = changer::undo_last(index)? else {
        return Ok(None);
    };
    recount(index)?;
    let moved = report.moved.len() as u32;
    let skipped = report.skipped.len() as u32;
    let mut sentence = format!("Put {moved} files back.");
    if skipped > 0 {
        sentence.push_str(&format!(" {skipped} had changed and were left."));
    }
    Ok(Some(MoveDone {
        moved,
        skipped,
        sentence,
    }))
}

/// The sentence for renaming one file. Nothing is changed.
pub fn preview_rename(index: &Index, id: i64, requested: &str) -> Result<MovePreview> {
    let plan = plan_rename(index, id, requested)?;
    Ok(preview_of_rename(&plan))
}

/// Renames the file the preview described, and any companion file with it.
pub fn commit_rename(index: &Index, id: i64, requested: &str) -> Result<MoveDone> {
    let plan = plan_rename(index, id, requested)?;
    let shown = preview_of_rename(&plan);
    if shown.blocked.is_some() || plan.requests.is_empty() {
        return Ok(MoveDone {
            moved: 0,
            skipped: 0,
            sentence: shown.sentence,
        });
    }
    let report = changer::move_files(index, &plan.requests, false)?;
    let moved = report.moved.len() as u32;
    let skipped = report.skipped.len() as u32;
    let mut sentence = if moved == 0 {
        "Nothing was renamed.".to_owned()
    } else {
        format!("Renamed {} to {}.", plan.old_name, plan.new_name)
    };
    if moved > 0 && plan.companions > 0 {
        sentence.push_str(&format!(
            " {} companion {} renamed with it.",
            plan.companions,
            if plan.companions == 1 {
                "file was"
            } else {
                "files were"
            }
        ));
    }
    if skipped > 0 {
        sentence.push_str(&format!(" {skipped} left as they were."));
    }
    Ok(MoveDone {
        moved,
        skipped,
        sentence,
    })
}

struct RenamePlan {
    requests: Vec<MoveRequest>,
    old_name: String,
    new_name: String,
    companions: u32,
    blocked: Option<String>,
}

fn preview_of_rename(plan: &RenamePlan) -> MovePreview {
    if let Some(reason) = &plan.blocked {
        return MovePreview {
            sentence: reason.clone(),
            count: 0,
            renamed: 0,
            blocked: Some(reason.clone()),
        };
    }
    let mut sentence = format!("Rename {} to {}.", plan.old_name, plan.new_name);
    if plan.companions == 1 {
        sentence.push_str(" 1 companion file will be renamed with it.");
    } else if plan.companions > 1 {
        sentence.push_str(&format!(
            " {} companion files will be renamed with it.",
            plan.companions
        ));
    }
    MovePreview {
        sentence,
        count: 1 + plan.companions,
        renamed: 0,
        blocked: None,
    }
}

fn plan_rename(index: &Index, id: i64, requested: &str) -> Result<RenamePlan> {
    let rows = load_items(index, &[id])?;
    let Some(row) = rows.into_iter().next() else {
        return Ok(rename_blocked("That item is no longer in the library."));
    };
    if row.offline {
        return Ok(rename_blocked(
            "This folder is offline, so nothing was renamed.",
        ));
    }
    let requested = requested.trim();
    if !folder_name_ok(requested) {
        return Ok(rename_blocked("That name cannot be used."));
    }
    let Some(new_name) = with_the_same_ending(&row.name, requested) else {
        let ending = Path::new(&row.name)
            .extension()
            .map(|ending| ending.to_string_lossy().into_owned());
        return Ok(rename_blocked(&match ending {
            Some(ending) => format!("The ending stays .{ending}."),
            None => "This file has no ending, and none can be added.".to_owned(),
        }));
    };
    if new_name.eq_ignore_ascii_case(&row.name) {
        return Ok(rename_blocked("That is already its name."));
    }
    let directory = under(&row.root, &row.rel_path);
    let from = directory.join(&row.name);
    if occupied(&directory.join(&new_name)) {
        return Ok(rename_blocked(&format!(
            "A file named {new_name} is already there."
        )));
    }
    let mut requests = vec![MoveRequest {
        from: from.clone(),
        to_directory: directory.clone(),
        to_name: Some(new_name.clone()),
        size: row.size.max(0) as u64,
        modified_ns: row.modified_ns,
    }];
    let mut companions = 0u32;
    for extra in companion_files(&from) {
        let Some(extra_name) = companion_new_name(&row.name, &new_name, &extra) else {
            continue;
        };
        let destination = directory.join(&extra_name);
        if occupied(&destination) {
            return Ok(rename_blocked(&format!(
                "A file named {extra_name} is already there."
            )));
        }
        let Ok((size, modified_ns)) = changer::file_stamp(&extra) else {
            continue;
        };
        requests.push(MoveRequest {
            from: extra,
            to_directory: directory.clone(),
            to_name: Some(extra_name),
            size,
            modified_ns,
        });
        companions += 1;
    }
    Ok(RenamePlan {
        requests,
        old_name: row.name,
        new_name,
        companions,
        blocked: None,
    })
}

fn rename_blocked(reason: &str) -> RenamePlan {
    RenamePlan {
        requests: Vec::new(),
        old_name: String::new(),
        new_name: String::new(),
        companions: 0,
        blocked: Some(reason.to_owned()),
    }
}

/// The new name, keeping the original ending exactly. `None` when the
/// requested name would change that ending.
fn with_the_same_ending(old_name: &str, requested: &str) -> Option<String> {
    let old = Path::new(old_name);
    let requested = Path::new(requested);
    let old_ending = old.extension().map(|ending| ending.to_string_lossy());
    let new_ending = requested.extension().map(|ending| ending.to_string_lossy());
    let same = match (&old_ending, &new_ending) {
        (Some(old), Some(new)) => old.eq_ignore_ascii_case(new),
        (None, None) => true,
        _ => false,
    };
    if !same {
        return None;
    }
    let stem = requested
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    if stem.is_empty() || stem == "." || stem == ".." {
        return None;
    }
    Some(match &old_ending {
        Some(ending) => format!("{stem}.{ending}"),
        None => stem,
    })
}

pub(crate) fn companion_new_name(
    old_name: &str,
    new_name: &str,
    companion: &Path,
) -> Option<String> {
    let companion_name = companion.file_name()?.to_string_lossy();
    let old_stem = Path::new(old_name)
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_default();
    let new_stem = Path::new(new_name)
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_default();
    let old_file = format!("{old_name}.");
    let old_stem_dot = format!("{old_stem}.");
    if companion_name.len() > old_file.len()
        && companion_name[..old_file.len()].eq_ignore_ascii_case(&old_file)
    {
        return Some(format!(
            "{new_name}{}",
            &companion_name[old_file.len() - 1..]
        ));
    }
    if companion_name.len() > old_stem_dot.len()
        && companion_name[..old_stem_dot.len()].eq_ignore_ascii_case(&old_stem_dot)
    {
        return Some(format!(
            "{new_stem}{}",
            &companion_name[old_stem_dot.len() - 1..]
        ));
    }
    None
}

pub(crate) fn occupied(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

struct NewFolder {
    library_id: i64,
    rel: String,
    path: PathBuf,
}

struct Plan {
    requests: Vec<MoveRequest>,
    photos: u32,
    companions: u32,
    renamed_on_disk: u32,
    renamed_in_batch: u32,
    from_names: Vec<String>,
    dest_name: String,
    beside: Option<String>,
    blocked: Option<String>,
    create: Option<NewFolder>,
    remove_source_if_empty: Option<(i64, PathBuf)>,
}

#[derive(Clone)]
struct FileRow {
    name: String,
    size: i64,
    modified_ns: i64,
    rel_path: String,
    root: String,
    offline: bool,
    folder_name: String,
}

struct FolderRow {
    id: i64,
    rel_path: String,
    root: String,
    offline: bool,
    library_id: i64,
    name: String,
}

fn plan(index: &Index, ask: &Ask) -> Result<Plan> {
    let (rows, dest, create, remove_source_if_empty, beside) = match ask {
        Ask::Items { ids, dest_folder } => {
            let rows = load_items(index, ids)?;
            let Some(dest) = load_folder(index, *dest_folder)? else {
                return Ok(blocked("That folder is no longer in the library."));
            };
            (rows, dest, None, None, None)
        }
        Ask::NewFolder { ids, name } => {
            let rows = load_items(index, ids)?;
            if rows.is_empty() {
                return Ok(blocked("Those files are no longer in the library."));
            }
            let name = name.trim();
            if !folder_name_ok(name) {
                return Ok(blocked("That name cannot be used for a folder."));
            }
            let Some(home) = load_folder_of_first(index, ids)? else {
                return Ok(blocked("Those files are no longer in the library."));
            };
            let rel = child_rel(&home.rel_path, name);
            let path = under(&home.root, &rel);
            if path.exists() || folder_rel_exists(index, home.library_id, &rel)? {
                return Ok(blocked(&format!("A folder named {name} is already there.")));
            }
            let beside = if home.rel_path.is_empty() {
                None
            } else {
                Some(home.name.clone())
            };
            let dest = FolderRow {
                id: 0,
                rel_path: rel.clone(),
                root: home.root.clone(),
                offline: home.offline,
                library_id: home.library_id,
                name: name.to_owned(),
            };
            let create = NewFolder {
                library_id: home.library_id,
                rel,
                path,
            };
            (rows, dest, Some(create), None, beside)
        }
        Ask::Merge { source, dest } => {
            if source == dest {
                return Ok(blocked("A folder cannot be merged into itself."));
            }
            let Some(source_folder) = load_folder(index, *source)? else {
                return Ok(blocked("That folder is no longer in the library."));
            };
            let Some(dest) = load_folder(index, *dest)? else {
                return Ok(blocked("That folder is no longer in the library."));
            };
            let rows = load_folder_items(index, *source)?;
            (
                rows,
                dest,
                None,
                Some((
                    source_folder.id,
                    under(&source_folder.root, &source_folder.rel_path),
                )),
                None,
            )
        }
    };

    if rows.iter().any(|row| row.offline) || dest.offline {
        return Ok(blocked("This folder is offline, so nothing was moved."));
    }

    let dest_dir = match &create {
        Some(folder) => folder.path.clone(),
        None => under(&dest.root, &dest.rel_path),
    };
    if create.is_none() && !dest_dir.is_dir() {
        return Ok(blocked("The destination folder is not there."));
    }

    let mut requests = Vec::new();
    let mut names = Vec::new();
    let mut photos = 0u32;
    let mut companions = 0u32;
    let mut from_names = Vec::new();
    for row in &rows {
        let from = under(&row.root, &row.rel_path).join(&row.name);
        if from.parent() == Some(dest_dir.as_path()) {
            continue;
        }
        if !from_names.contains(&row.folder_name) {
            from_names.push(row.folder_name.clone());
        }
        requests.push(MoveRequest {
            from: from.clone(),
            to_directory: dest_dir.clone(),
            to_name: None,
            size: row.size.max(0) as u64,
            modified_ns: row.modified_ns,
        });
        names.push(row.name.clone());
        photos += 1;
        for extra in companion_files(&from) {
            let Ok((size, modified_ns)) = changer::file_stamp(&extra) else {
                continue;
            };
            let Some(name) = extra
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
            else {
                continue;
            };
            requests.push(MoveRequest {
                from: extra,
                to_directory: dest_dir.clone(),
                to_name: None,
                size,
                modified_ns,
            });
            names.push(name);
            companions += 1;
        }
    }

    if photos == 0 {
        return Ok(blocked(if rows.is_empty() {
            "There is nothing to move."
        } else {
            "These files are already in that folder."
        }));
    }

    let (renamed_on_disk, renamed_in_batch) = renamed_counts(&dest_dir, &names);
    Ok(Plan {
        requests,
        photos,
        companions,
        renamed_on_disk,
        renamed_in_batch,
        from_names,
        dest_name: dest.name,
        beside,
        blocked: None,
        create,
        remove_source_if_empty,
    })
}

fn preview_of(plan: &Plan) -> MovePreview {
    if let Some(reason) = &plan.blocked {
        return MovePreview {
            sentence: reason.clone(),
            count: 0,
            renamed: 0,
            blocked: Some(reason.clone()),
        };
    }
    let files = files_phrase(plan.photos, plan.companions);
    let from = match plan.from_names.as_slice() {
        [only] => format!(" from {only}"),
        many if many.len() > 1 => format!(" from {} folders", many.len()),
        _ => String::new(),
    };
    let into = match &plan.beside {
        Some(beside) => format!(
            " into a new folder named {}, next to {beside}",
            plan.dest_name
        ),
        None if plan.create.is_some() => format!(" into a new folder named {}", plan.dest_name),
        None => format!(" to {}", plan.dest_name),
    };
    let mut sentence = format!("Move {files}{from}{into}.");
    let renamed = plan.renamed_on_disk + plan.renamed_in_batch;
    if plan.renamed_on_disk > 0 {
        let noun = if plan.renamed_on_disk == 1 {
            "file has the same name as a file"
        } else {
            "files have the same name as files"
        };
        sentence.push_str(&format!(
            " {} {noun} in {} and will be renamed.",
            plan.renamed_on_disk, plan.dest_name
        ));
    }
    if plan.renamed_in_batch > 0 {
        sentence.push_str(&format!(
            " {} will be renamed so nothing is overwritten.",
            if plan.renamed_in_batch == 1 {
                "1 file".to_owned()
            } else {
                format!("{} files", plan.renamed_in_batch)
            }
        ));
    }
    if plan.remove_source_if_empty.is_some() {
        sentence.push_str(" Subfolders stay where they are.");
    }
    MovePreview {
        sentence,
        count: plan.photos + plan.companions,
        renamed,
        blocked: None,
    }
}

fn blocked(reason: &str) -> Plan {
    Plan {
        requests: Vec::new(),
        photos: 0,
        companions: 0,
        renamed_on_disk: 0,
        renamed_in_batch: 0,
        from_names: Vec::new(),
        dest_name: String::new(),
        beside: None,
        blocked: Some(reason.to_owned()),
        create: None,
        remove_source_if_empty: None,
    }
}

fn files_phrase(photos: u32, companions: u32) -> String {
    let files = if photos == 1 {
        "1 file".to_owned()
    } else {
        format!("{photos} files")
    };
    if companions == 0 {
        files
    } else if companions == 1 {
        format!("{files}, and 1 companion file")
    } else {
        format!("{files}, and {companions} companion files")
    }
}

fn renamed_counts(dest: &Path, names: &[String]) -> (u32, u32) {
    let mut reserved = HashSet::new();
    let mut on_disk = 0u32;
    let mut in_batch = 0u32;
    for name in names {
        let mut candidate = name.clone();
        let mut number = 2u32;
        let mut disk = false;
        let mut batch = false;
        loop {
            let taken_on_disk = fs::symlink_metadata(dest.join(&candidate)).is_ok();
            let taken_in_batch = reserved.contains(&candidate);
            if !taken_on_disk && !taken_in_batch {
                break;
            }
            if taken_on_disk {
                disk = true;
            }
            if taken_in_batch {
                batch = true;
            }
            candidate = spare_name(name, number);
            number += 1;
            if number > 10_000 {
                break;
            }
        }
        if disk {
            on_disk += 1;
        } else if batch {
            in_batch += 1;
        }
        reserved.insert(candidate);
    }
    (on_disk, in_batch)
}

fn spare_name(name: &str, number: u32) -> String {
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    match path.extension() {
        Some(extension) => format!("{stem} ({number}).{}", extension.to_string_lossy()),
        None => format!("{stem} ({number})"),
    }
}

pub(crate) fn companion_files(path: &Path) -> Vec<PathBuf> {
    let Some(directory) = path.parent() else {
        return Vec::new();
    };
    let Some(name) = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
    else {
        return Vec::new();
    };
    let Some(stem) = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    // `.xmp` and `.XMP` are one file on a disk that ignores letter case.
    let mut seen = HashSet::new();
    for extra in ["xmp", "XMP", "aae", "AAE"] {
        for candidate in [
            directory.join(format!("{stem}.{extra}")),
            directory.join(format!("{name}.{extra}")),
        ] {
            if candidate == path {
                continue;
            }
            let Some(key) = file_key(&candidate) else {
                continue;
            };
            if seen.insert(key) {
                found.push(candidate);
            }
        }
    }
    found
}

/// One key for two names of the same file. On Unix that is the file's own
/// identity, so a case-sensitive disk can hold both spellings. On Windows
/// the name, ignoring letter case, is the key.
fn file_key(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(format!("id:{}:{}", meta.dev(), meta.ino()))
    }
    // Windows reports no stable file identity without an unfinished
    // language feature. The name, ignoring letter case, is the same key
    // for `.xmp` and `.XMP` on the disks Windows uses.
    #[cfg(windows)]
    path.file_name()
        .map(|name| format!("name:{}", name.to_string_lossy().to_lowercase()))
}

pub(crate) fn folder_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.ends_with([' ', '.'])
        && !name.contains(['/', '\\', '\0'])
}

/// An empty source is removed. One that holds only `Thumbs.db` or
/// `.DS_Store` goes to the bin, when that drive has one. Anything else stays.
fn retire_merged_source(path: &Path) -> bool {
    if directory_empty(path) {
        return fs::remove_dir(path).is_ok();
    }
    if only_system_leftovers(path) && crate::library::drive_keeps_a_bin(path) {
        return crate::delete::to_bin(path);
    }
    false
}

fn only_system_leftovers(path: &Path) -> bool {
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    let mut any = false;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let leftover =
            name.eq_ignore_ascii_case("Thumbs.db") || name.eq_ignore_ascii_case(".DS_Store");
        let file = entry.file_type().is_ok_and(|kind| kind.is_file());
        if !leftover || !file {
            return false;
        }
        any = true;
    }
    any
}

fn directory_empty(path: &Path) -> bool {
    fs::read_dir(path)
        .ok()
        .is_some_and(|mut entries| entries.next().is_none())
}

fn child_rel(parent: &str, name: &str) -> String {
    let parent = parent_rel_of_new(parent);
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

/// The folder the new one is created beside. A library root has no parent
/// inside the library, so the new folder is created inside it.
fn parent_rel_of_new(rel_path: &str) -> &str {
    match rel_path.rfind('/') {
        Some(cut) => &rel_path[..cut],
        None => "",
    }
}

pub(crate) fn under(root: &str, rel: &str) -> PathBuf {
    let mut path = PathBuf::from(root);
    if !rel.is_empty() {
        for part in rel.split('/') {
            path.push(part);
        }
    }
    path
}

fn folder_name(root: &str, rel: &str) -> String {
    if rel.is_empty() {
        Path::new(root)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.to_owned())
    } else {
        rel.rsplit('/').next().unwrap_or(rel).to_owned()
    }
}

fn load_items(index: &Index, ids: &[i64]) -> Result<Vec<FileRow>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let list = ids
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT items.name, items.size, items.modified_ns, folders.rel_path,
                library_folders.path, library_folders.offline, items.id
         FROM items
         JOIN folders ON folders.id = items.folder_id
         JOIN library_folders ON library_folders.id = folders.library_folder_id
         WHERE items.id IN ({list})"
    );
    let mut rows = index.read(|connection| {
        let mut query = connection.prepare(&sql)?;
        let found = query
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(6)?,
                    FileRow {
                        name: row.get(0)?,
                        size: row.get(1)?,
                        modified_ns: row.get(2)?,
                        rel_path: row.get(3)?,
                        root: row.get(4)?,
                        offline: row.get::<_, i64>(5)? != 0,
                        folder_name: String::new(),
                    },
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(found)
    })?;
    for (_, row) in &mut rows {
        row.folder_name = folder_name(&row.root, &row.rel_path);
    }
    let by_id: std::collections::HashMap<i64, FileRow> = rows.into_iter().collect();
    Ok(ids.iter().filter_map(|id| by_id.get(id).cloned()).collect())
}

fn load_folder_items(index: &Index, folder_id: i64) -> Result<Vec<FileRow>> {
    index.read(move |connection| {
        let mut query = connection.prepare(
            "SELECT items.name, items.size, items.modified_ns, folders.rel_path,
                    library_folders.path, library_folders.offline
             FROM items
             JOIN folders ON folders.id = items.folder_id
             JOIN library_folders ON library_folders.id = folders.library_folder_id
             WHERE items.folder_id = ?1
             ORDER BY items.id",
        )?;
        let rows = query
            .query_map([folder_id], |row| {
                let rel_path: String = row.get(3)?;
                let root: String = row.get(4)?;
                Ok(FileRow {
                    name: row.get(0)?,
                    size: row.get(1)?,
                    modified_ns: row.get(2)?,
                    folder_name: folder_name(&root, &rel_path),
                    rel_path,
                    root,
                    offline: row.get::<_, i64>(5)? != 0,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

fn load_folder(index: &Index, folder_id: i64) -> Result<Option<FolderRow>> {
    index.read(move |connection| {
        connection
            .query_row(
                "SELECT folders.id, folders.rel_path, library_folders.path,
                        library_folders.offline, folders.library_folder_id
                 FROM folders
                 JOIN library_folders ON library_folders.id = folders.library_folder_id
                 WHERE folders.id = ?1",
                [folder_id],
                |row| {
                    let rel_path: String = row.get(1)?;
                    let root: String = row.get(2)?;
                    Ok(FolderRow {
                        id: row.get(0)?,
                        name: folder_name(&root, &rel_path),
                        rel_path,
                        root,
                        offline: row.get::<_, i64>(3)? != 0,
                        library_id: row.get(4)?,
                    })
                },
            )
            .optional()
    })
}

fn load_folder_of_first(index: &Index, ids: &[i64]) -> Result<Option<FolderRow>> {
    let Some(first) = ids.first() else {
        return Ok(None);
    };
    let folder_id: Option<i64> = index.read(move |connection| {
        connection
            .query_row(
                "SELECT folder_id FROM items WHERE id = ?1",
                [first],
                |row| row.get(0),
            )
            .optional()
    })?;
    match folder_id {
        Some(folder_id) => load_folder(index, folder_id),
        None => Ok(None),
    }
}

fn folder_rel_exists(index: &Index, library_id: i64, rel: &str) -> Result<bool> {
    let rel = rel.to_owned();
    index.read(move |connection| {
        connection
            .query_row(
                "SELECT 1 FROM folders WHERE library_folder_id = ?1 AND rel_path = ?2",
                params![library_id, rel],
                |_| Ok(()),
            )
            .optional()
            .map(|found| found.is_some())
    })
}

fn insert_folder(index: &Index, library_id: i64, rel: String) -> Result<i64> {
    index.write(move |transaction| {
        transaction.execute(
            "INSERT INTO folders (library_folder_id, rel_path, item_count) VALUES (?1, ?2, 0)",
            params![library_id, rel],
        )?;
        Ok(transaction.last_insert_rowid())
    })
}

fn recount(index: &Index) -> Result<()> {
    index.write(|transaction| {
        transaction.execute(
            "UPDATE folders SET item_count = (
                 SELECT count(*) FROM items WHERE items.folder_id = folders.id
             )",
            [],
        )?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_file(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = fs::File::create(path).unwrap();
        file.write_all(bytes).unwrap();
    }

    struct Library {
        root: PathBuf,
        index: Index,
        a: i64,
        b: i64,
        photo: i64,
    }

    fn sample() -> (tempfile::TempDir, Library) {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("Photos");
        write_file(&root.join("Lisbon").join("a.jpg"), b"photo-a");
        write_file(&root.join("Lisbon").join("a.jpg.xmp"), b"sidecar");
        write_file(&root.join("Lisbon").join("b.jpg"), b"photo-b");
        write_file(
            &root.join("Lisbon").join("inside").join("c.jpg"),
            b"photo-c",
        );
        write_file(&root.join("Skiing").join("a.jpg"), b"already");
        let index = Index::open(&scratch.path().join("index.db")).unwrap();
        let root_text = root.display().to_string();
        let (a_size, a_modified) = changer::file_stamp(&root.join("Lisbon").join("a.jpg")).unwrap();
        let (b_size, b_modified) = changer::file_stamp(&root.join("Lisbon").join("b.jpg")).unwrap();
        let (c_size, c_modified) =
            changer::file_stamp(&root.join("Lisbon").join("inside").join("c.jpg")).unwrap();
        let (ski_size, ski_modified) =
            changer::file_stamp(&root.join("Skiing").join("a.jpg")).unwrap();
        index
            .write(move |transaction| {
                transaction.execute(
                    "INSERT INTO library_folders (path, added_at_ms) VALUES (?1, 0)",
                    [root_text],
                )?;
                let library_id = transaction.last_insert_rowid();
                transaction.execute(
                    "INSERT INTO folders (library_folder_id, rel_path, item_count)
                     VALUES (?1, 'Lisbon', 2), (?1, 'Lisbon/inside', 1), (?1, 'Skiing', 1)",
                    [library_id],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns)
                     SELECT id, 'a.jpg', 0, ?1, ?2 FROM folders WHERE rel_path = 'Lisbon'",
                    params![a_size as i64, a_modified],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns)
                     SELECT id, 'b.jpg', 0, ?1, ?2 FROM folders WHERE rel_path = 'Lisbon'",
                    params![b_size as i64, b_modified],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns)
                     SELECT id, 'c.jpg', 0, ?1, ?2 FROM folders WHERE rel_path = 'Lisbon/inside'",
                    params![c_size as i64, c_modified],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns)
                     SELECT id, 'a.jpg', 0, ?1, ?2 FROM folders WHERE rel_path = 'Skiing'",
                    params![ski_size as i64, ski_modified],
                )?;
                Ok(())
            })
            .unwrap();
        let (a, b, photo): (i64, i64, i64) = index
            .read(|connection| {
                Ok((
                    connection.query_row(
                        "SELECT id FROM folders WHERE rel_path = 'Lisbon'",
                        [],
                        |row| row.get(0),
                    )?,
                    connection.query_row(
                        "SELECT id FROM folders WHERE rel_path = 'Skiing'",
                        [],
                        |row| row.get(0),
                    )?,
                    connection.query_row(
                        "SELECT id FROM items WHERE name = 'a.jpg' AND folder_id = (
                             SELECT id FROM folders WHERE rel_path = 'Lisbon'
                         )",
                        [],
                        |row| row.get(0),
                    )?,
                ))
            })
            .unwrap();
        (
            scratch,
            Library {
                root,
                index,
                a,
                b,
                photo,
            },
        )
    }

    #[test]
    fn a_move_renames_a_clash_keeps_the_item_and_takes_the_sidecar() {
        let (_scratch, library) = sample();
        let ask = Ask::Items {
            ids: vec![library.photo],
            dest_folder: library.b,
        };
        let shown = preview(&library.index, &ask).unwrap();
        assert!(shown.blocked.is_none(), "{}", shown.sentence);
        assert!(
            shown.sentence.contains("1 file, and 1 companion file"),
            "{}",
            shown.sentence
        );
        assert!(shown.sentence.contains("from Lisbon to Skiing"));
        assert!(shown.sentence.contains("will be renamed"));
        let done = commit(&library.index, &ask).unwrap();
        assert_eq!(done.moved, 2, "{}", done.sentence);
        assert_eq!(
            fs::read(library.root.join("Skiing").join("a (2).jpg")).unwrap(),
            b"photo-a"
        );
        assert_eq!(
            fs::read(library.root.join("Skiing").join("a.jpg.xmp")).unwrap(),
            b"sidecar"
        );
        assert!(!library.root.join("Lisbon").join("a.jpg").exists());
        let folder: String = library
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT folders.rel_path FROM items
                     JOIN folders ON folders.id = items.folder_id
                     WHERE items.id = ?1",
                    [library.photo],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(folder, "Skiing");
        let back = undo(&library.index).unwrap().unwrap();
        assert_eq!(back.moved, 2, "{}", back.sentence);
        assert_eq!(
            fs::read(library.root.join("Lisbon").join("a.jpg")).unwrap(),
            b"photo-a"
        );
        assert!(!library.root.join("Skiing").join("a (2).jpg").exists());
    }

    #[test]
    fn a_new_folder_is_made_beside_the_current_one_and_only_then_filled() {
        let (_scratch, library) = sample();
        let ids: Vec<i64> = library
            .index
            .read(|connection| {
                let mut query = connection
                    .prepare("SELECT id FROM items WHERE folder_id = ?1 ORDER BY name")?;
                let rows = query
                    .query_map([library.a], |row| row.get(0))?
                    .collect::<std::result::Result<Vec<i64>, _>>()?;
                Ok(rows)
            })
            .unwrap();
        let ask = Ask::NewFolder {
            ids,
            name: "Trip".into(),
        };
        let shown = preview(&library.index, &ask).unwrap();
        assert!(
            shown
                .sentence
                .contains("into a new folder named Trip, next to Lisbon"),
            "{}",
            shown.sentence
        );
        assert!(!library.root.join("Trip").exists());
        commit(&library.index, &ask).unwrap();
        assert_eq!(
            fs::read(library.root.join("Trip").join("b.jpg")).unwrap(),
            b"photo-b"
        );
        // The index follows the file at once, so the grid can drop it from
        // Lisbon without waiting for a later folder check.
        let places: Vec<(String, String)> = library
            .index
            .read(|connection| {
                let mut query = connection.prepare(
                    "SELECT items.name, folders.rel_path FROM items
                     JOIN folders ON folders.id = items.folder_id",
                )?;
                let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
                rows.collect()
            })
            .unwrap();
        assert!(places.contains(&("a.jpg".into(), "Trip".into())));
        assert!(places.contains(&("b.jpg".into(), "Trip".into())));
        assert!(places.contains(&("c.jpg".into(), "Lisbon/inside".into())));
        assert!(
            !places
                .iter()
                .any(|(name, folder)| folder == "Lisbon" && (name == "a.jpg" || name == "b.jpg"))
        );
        assert!(
            library
                .root
                .join("Lisbon")
                .join("inside")
                .join("c.jpg")
                .exists()
        );
    }

    #[test]
    fn a_merge_moves_only_the_files_directly_inside_and_removes_an_empty_source() {
        let (_scratch, library) = sample();
        // Leave Lisbon with only a.jpg so that after the merge the subfolder
        // remains and the source is not empty.
        let ask = Ask::Merge {
            source: library.a,
            dest: library.b,
        };
        let shown = preview(&library.index, &ask).unwrap();
        assert!(
            shown.sentence.contains("Subfolders stay"),
            "{}",
            shown.sentence
        );
        commit(&library.index, &ask).unwrap();
        assert!(
            library
                .root
                .join("Lisbon")
                .join("inside")
                .join("c.jpg")
                .exists()
        );
        assert!(library.root.join("Lisbon").exists());
        assert!(library.root.join("Skiing").join("b.jpg").exists());
    }

    #[test]
    fn a_merge_sends_a_folder_of_only_leftovers_to_the_bin() {
        let (scratch, library) = sample();
        write_file(&library.root.join("Skiing").join("Thumbs.db"), b"thumbs");
        let _guard = crate::delete::TRASH_LOCK.lock().unwrap();
        let home = scratch.path().join("trash-home");
        fs::create_dir_all(&home).unwrap();
        let previous = std::env::var_os("XDG_DATA_HOME");
        unsafe { std::env::set_var("XDG_DATA_HOME", &home) };
        commit(
            &library.index,
            &Ask::Merge {
                source: library.b,
                dest: library.a,
            },
        )
        .unwrap();
        match previous {
            Some(value) => unsafe { std::env::set_var("XDG_DATA_HOME", value) },
            None => unsafe { std::env::remove_var("XDG_DATA_HOME") },
        }
        assert!(!library.root.join("Skiing").exists());
        assert!(library.root.join("Lisbon").join("a.jpg").exists());
    }

    #[test]
    fn a_bad_folder_name_and_a_move_into_the_same_folder_do_nothing() {
        let (_scratch, library) = sample();
        let bad = preview(
            &library.index,
            &Ask::NewFolder {
                ids: vec![library.photo],
                name: "a/b".into(),
            },
        )
        .unwrap();
        assert!(bad.blocked.is_some());
        assert!(library.root.join("Lisbon").join("a.jpg").exists());
        let same = preview(
            &library.index,
            &Ask::Items {
                ids: vec![library.photo],
                dest_folder: library.a,
            },
        )
        .unwrap();
        assert_eq!(
            same.blocked.as_deref(),
            Some("These files are already in that folder.")
        );
    }

    #[test]
    fn a_rename_keeps_the_ending_and_takes_the_sidecar() {
        let (_scratch, library) = sample();
        let blocked = preview_rename(&library.index, library.photo, "trip.png").unwrap();
        assert_eq!(blocked.blocked.as_deref(), Some("The ending stays .jpg."));
        assert!(library.root.join("Lisbon").join("a.jpg").exists());
        let taken = preview_rename(&library.index, library.photo, "b.jpg").unwrap();
        assert_eq!(
            taken.blocked.as_deref(),
            Some("A file named b.jpg is already there.")
        );
        let shown = preview_rename(&library.index, library.photo, "trip.jpg").unwrap();
        assert!(shown.blocked.is_none(), "{}", shown.sentence);
        assert!(shown.sentence.contains("Rename a.jpg to trip.jpg."));
        assert!(shown.sentence.contains("1 companion file"));
        let done = commit_rename(&library.index, library.photo, "trip.jpg").unwrap();
        assert!(done.moved >= 2, "{}", done.sentence);
        assert_eq!(
            fs::read(library.root.join("Lisbon").join("trip.jpg")).unwrap(),
            b"photo-a"
        );
        assert_eq!(
            fs::read(library.root.join("Lisbon").join("trip.jpg.xmp")).unwrap(),
            b"sidecar"
        );
        assert!(!library.root.join("Lisbon").join("a.jpg").exists());
        let name: String = library
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT name FROM items WHERE id = ?1",
                    [library.photo],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(name, "trip.jpg");
        let back = undo(&library.index).unwrap().unwrap();
        assert!(back.moved >= 2, "{}", back.sentence);
        assert_eq!(
            fs::read(library.root.join("Lisbon").join("a.jpg")).unwrap(),
            b"photo-a"
        );
        assert!(!library.root.join("Lisbon").join("trip.jpg").exists());
    }
}
