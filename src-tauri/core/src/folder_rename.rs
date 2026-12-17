//! Renaming one folder in place.
//!
//! The folder keeps its parent. Only its name changes, in one rename of that
//! folder. The index is then updated in one go, so a photo keeps its number
//! and therefore its star, its hidden mark, and its thumbnail. Nothing is
//! listed again and no thumbnail is made again. If the index cannot be
//! updated, the folder is given its old name back.

use std::collections::HashSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use rusqlite::OptionalExtension;
use rusqlite::params;
use serde::Serialize;

use crate::Result;
use crate::disk::Disk;
use crate::index::Index;

/// Which names the computer rejects. Tests use all three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NameRules {
    Windows,
    Mac,
    Other,
}

pub(crate) fn rules_here() -> NameRules {
    if cfg!(windows) {
        NameRules::Windows
    } else if cfg!(target_os = "macos") {
        NameRules::Mac
    } else {
        NameRules::Other
    }
}

/// What the window asked to rename. A folder number is a folder the library
/// lists. A library folder plus the path below it is a folder that only
/// holds other folders, and so has no number of its own.
pub(crate) struct FolderAsk {
    pub folder_id: Option<i64>,
    pub library_folder_id: Option<i64>,
    pub rel_path: Option<String>,
}

/// What the dialog shows before anything is renamed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderRenamePreview {
    pub sentence: String,
    pub name: String,
    pub path: String,
    pub blocked: Option<String>,
}

/// What a confirmed rename did. `renamed` is false when nothing changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderRenameDone {
    pub sentence: String,
    pub renamed: bool,
    pub library_folder_id: Option<i64>,
    pub old_rel: String,
    pub new_rel: String,
}

/// How the disk is asked, so a test can act out a cloud-only or removable folder.
pub(crate) struct Checks<'a> {
    pub disk: &'a dyn Disk,
    pub removable: &'a dyn Fn(&Path) -> bool,
    pub rules: NameRules,
    pub scanning: bool,
}

pub(crate) struct Plan {
    pub library_folder_id: i64,
    folder_row_id: Option<i64>,
    pub rel: String,
    pub new_rel: String,
    old_name: String,
    new_name: String,
    pub old_abs: PathBuf,
    pub new_abs: PathBuf,
    root_stored: String,
    root: bool,
    pub blocked: Option<String>,
}

/// The sentence for the dialog. Nothing is renamed.
pub(crate) fn preview(
    index: &Index,
    ask: &FolderAsk,
    requested: &str,
    checks: &Checks<'_>,
) -> Result<FolderRenamePreview> {
    let plan = plan(index, ask, requested, checks)?;
    Ok(preview_of(&plan))
}

/// Renames the folder `plan` describes. `before_write` runs after the folder
/// has its new name and before the index is updated, so a test can make that
/// update fail.
pub(crate) fn commit_planned(
    index: &Index,
    plan: &Plan,
    checks: &Checks<'_>,
    before_write: impl FnOnce(&Index),
) -> FolderRenameDone {
    if let Some(reason) = &plan.blocked {
        return not_renamed(reason.clone());
    }
    if let Some(reason) = recheck(plan, checks) {
        return not_renamed(reason);
    }
    if let Err(error) = fs::rename(&plan.old_abs, &plan.new_abs) {
        let name = if error.kind() == ErrorKind::AlreadyExists {
            &plan.new_name
        } else {
            &plan.old_name
        };
        return not_renamed(rename_failure(name, &error));
    }
    before_write(index);
    match write_index(index, plan) {
        Ok(()) => renamed(plan),
        Err(_) => {
            let back = fs::rename(&plan.new_abs, &plan.old_abs);
            not_renamed(rollback_sentence(&plan.old_name, back.is_ok()))
        }
    }
}

pub(crate) fn plan(
    index: &Index,
    ask: &FolderAsk,
    requested: &str,
    checks: &Checks<'_>,
) -> Result<Plan> {
    let Some(located) = locate(index, ask)? else {
        return Ok(blocked("That folder is no longer in the library.", None));
    };
    if located.offline {
        return Ok(blocked(
            "This folder is offline, so nothing was renamed.",
            Some(&located),
        ));
    }
    if checks.scanning {
        return Ok(blocked(
            &format!(
                "\"{}\" is being scanned, so it was not renamed.",
                located.name
            ),
            Some(&located),
        ));
    }
    let raw = requested;
    let requested = raw.trim();
    if requested.is_empty() {
        return Ok(blocked("The name is empty.", Some(&located)));
    }
    // Windows will not keep a leading or trailing space, or a trailing dot.
    // Refusing it here leaves the typed name unchanged instead of quietly
    // dropping those characters.
    if checks.rules == NameRules::Windows && (raw != requested || raw.ends_with('.')) {
        return Ok(blocked("That name cannot be used.", Some(&located)));
    }
    if let Some(reason) = name_problem(requested, checks.rules) {
        return Ok(blocked(reason, Some(&located)));
    }
    if requested == located.name {
        return Ok(blocked("That is already its name.", Some(&located)));
    }
    let Some(new_abs) = located
        .old_abs
        .parent()
        .map(|parent| parent.join(requested))
    else {
        return Ok(blocked(
            &format!("\"{}\" cannot be renamed.", located.name),
            Some(&located),
        ));
    };
    if new_abs == located.old_abs {
        return Ok(blocked("That is already its name.", Some(&located)));
    }
    let new_rel = if located.root {
        String::new()
    } else {
        renamed_rel(&located.rel, requested)
    };
    let mut draft = Plan {
        library_folder_id: located.library_folder_id,
        folder_row_id: located.folder_row_id,
        rel: located.rel.clone(),
        new_rel,
        old_name: located.name.clone(),
        new_name: requested.to_owned(),
        old_abs: located.old_abs.clone(),
        new_abs,
        root_stored: located.root_stored.clone(),
        root: located.root,
        blocked: None,
    };
    if let Some(reason) = disk_problem(&draft, checks)? {
        draft.blocked = Some(reason);
    } else if let Some(reason) = index_conflict(index, &draft)? {
        draft.blocked = Some(reason);
    }
    Ok(draft)
}

fn preview_of(plan: &Plan) -> FolderRenamePreview {
    let name = plan.old_name.clone();
    let path = path_text(&plan.root_stored, &plan.old_abs);
    if let Some(reason) = &plan.blocked {
        return FolderRenamePreview {
            sentence: reason.clone(),
            name,
            path,
            blocked: Some(reason.clone()),
        };
    }
    FolderRenamePreview {
        sentence: format!("Rename \"{}\" to \"{}\".", plan.old_name, plan.new_name),
        name,
        path,
        blocked: None,
    }
}

fn renamed(plan: &Plan) -> FolderRenameDone {
    FolderRenameDone {
        sentence: format!("Renamed \"{}\" to \"{}\".", plan.old_name, plan.new_name),
        renamed: true,
        library_folder_id: Some(plan.library_folder_id),
        old_rel: plan.rel.clone(),
        new_rel: plan.new_rel.clone(),
    }
}

fn not_renamed(sentence: impl Into<String>) -> FolderRenameDone {
    FolderRenameDone {
        sentence: sentence.into(),
        renamed: false,
        library_folder_id: None,
        old_rel: String::new(),
        new_rel: String::new(),
    }
}

fn blocked(reason: &str, located: Option<&Located>) -> Plan {
    Plan {
        library_folder_id: located.map(|item| item.library_folder_id).unwrap_or(0),
        folder_row_id: located.and_then(|item| item.folder_row_id),
        rel: located.map(|item| item.rel.clone()).unwrap_or_default(),
        new_rel: String::new(),
        old_name: located.map(|item| item.name.clone()).unwrap_or_default(),
        new_name: String::new(),
        old_abs: located.map(|item| item.old_abs.clone()).unwrap_or_default(),
        new_abs: PathBuf::new(),
        root_stored: located
            .map(|item| item.root_stored.clone())
            .unwrap_or_default(),
        root: located.is_some_and(|item| item.root),
        blocked: Some(reason.to_owned()),
    }
}

/// Asked again at the moment of the rename. A name that appeared since the
/// dialog opened is left as it is.
fn recheck(plan: &Plan, checks: &Checks<'_>) -> Option<String> {
    disk_problem(plan, checks).ok().flatten()
}

fn disk_problem(plan: &Plan, checks: &Checks<'_>) -> Result<Option<String>> {
    let name = &plan.old_name;
    let meta = match fs::symlink_metadata(&plan.old_abs) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(Some(format!(
                "\"{name}\" is no longer there, so nothing was renamed."
            )));
        }
        Err(_) => {
            return Ok(Some(format!(
                "\"{name}\" could not be renamed. Nothing was changed."
            )));
        }
    };
    if meta.file_type().is_symlink() {
        return Ok(Some(format!(
            "\"{name}\" is a link, not the folder itself, so it was not renamed."
        )));
    }
    if !meta.is_dir() {
        return Ok(Some(format!(
            "\"{name}\" is not a folder, so it was not renamed."
        )));
    }
    // Attributes only. The folder is not opened, so nothing is downloaded.
    match checks.disk.is_cloud_only(&plan.old_abs) {
        Ok(true) => {
            return Ok(Some(format!(
                "\"{name}\" is online only, so it was not renamed and nothing was downloaded."
            )));
        }
        Ok(false) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(Some(format!(
                "\"{name}\" is no longer there, so nothing was renamed."
            )));
        }
        Err(_) => {
            return Ok(Some(format!(
                "\"{name}\" could not be renamed. Nothing was changed."
            )));
        }
    }
    if (checks.removable)(&plan.old_abs) {
        return Ok(Some(format!(
            "\"{name}\" is on a removable drive, so it was not renamed."
        )));
    }
    if let Some(reason) = dest_taken(&plan.new_abs, &plan.old_abs, &plan.new_name) {
        return Ok(Some(reason));
    }
    Ok(None)
}

fn dest_taken(new_abs: &Path, old_abs: &Path, new_name: &str) -> Option<String> {
    let meta = match fs::symlink_metadata(new_abs) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => return None,
        Err(_) => {
            return Some(format!(
                "\"{new_name}\" could not be renamed. Nothing was changed."
            ));
        }
    };
    if same_entry(old_abs, new_abs) {
        return None;
    }
    Some(if meta.file_type().is_symlink() {
        format!("Something named \"{new_name}\" is already there.")
    } else if meta.is_dir() {
        format!("A folder named \"{new_name}\" is already there.")
    } else {
        format!("A file named \"{new_name}\" is already there.")
    })
}

fn index_conflict(index: &Index, plan: &Plan) -> Result<Option<String>> {
    let library_id = plan.library_folder_id;
    let new_rel = plan.new_rel.clone();
    let old_rel = plan.rel.clone();
    let new_abs = plan.new_abs.clone();
    let old_abs = plan.old_abs.clone();
    let new_name = plan.new_name.clone();
    index.read(move |connection| {
        let mut rels =
            connection.prepare("SELECT rel_path FROM folders WHERE library_folder_id = ?1")?;
        let rows = rels.query_map([library_id], |row| row.get::<_, String>(0))?;
        for rel in rows {
            let rel = rel?;
            if rel == old_rel || (!old_rel.is_empty() && rel.starts_with(&format!("{old_rel}/"))) {
                continue;
            }
            let taken =
                rel == new_rel || (!new_rel.is_empty() && rel.starts_with(&format!("{new_rel}/")));
            if taken {
                return Ok(Some(format!(
                    "A folder named \"{new_name}\" is already there."
                )));
            }
        }
        drop(rels);
        let mut paths = connection.prepare("SELECT path FROM library_folders")?;
        let rows = paths.query_map([], |row| row.get::<_, String>(0))?;
        for path in rows {
            let path = path?;
            let stored = Path::new(&path);
            // This folder, and any library folder inside it, move with the rename.
            if stored.starts_with(&old_abs) {
                continue;
            }
            if stored.starts_with(&new_abs) {
                return Ok(Some(format!(
                    "A folder named \"{new_name}\" is already there."
                )));
            }
        }
        Ok(None)
    })
}

fn write_index(index: &Index, plan: &Plan) -> Result<()> {
    let library_id = plan.library_folder_id;
    let folder_row_id = plan.folder_row_id;
    let old_rel = plan.rel.clone();
    let new_rel = plan.new_rel.clone();
    let old_abs = plan.old_abs.clone();
    let new_abs = plan.new_abs.clone();
    let root = plan.root;
    index.write(move |transaction| {
        let mut paths = transaction.prepare("SELECT id, path FROM library_folders")?;
        let stored: Vec<(i64, String)> = paths
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        drop(paths);
        for (id, path) in stored {
            let Some(updated) = moved_library_path(&path, &old_abs, &new_abs) else {
                continue;
            };
            if updated == path {
                continue;
            }
            transaction.execute(
                "UPDATE library_folders SET path = ?1 WHERE id = ?2",
                params![updated, id],
            )?;
        }
        if root {
            let path: String = transaction.query_row(
                "SELECT path FROM library_folders WHERE id = ?1",
                [library_id],
                |row| row.get(0),
            )?;
            if Path::new(&path) != new_abs {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            return Ok(());
        }

        let mut rels =
            transaction.prepare("SELECT id, rel_path FROM folders WHERE library_folder_id = ?1")?;
        let rows: Vec<(i64, String)> = rels
            .query_map([library_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        drop(rels);
        let mut changes: Vec<(i64, String)> = Vec::new();
        for (id, rel) in &rows {
            if let Some(updated) = rewrite_prefix(rel, &old_rel, &new_rel) {
                changes.push((*id, updated));
            }
        }
        if let Some(row_id) = folder_row_id
            && !changes.iter().any(|(id, _)| *id == row_id)
        {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        changes.sort_by_key(|left| std::cmp::Reverse(left.1.len()));
        for (id, rel) in &changes {
            transaction.execute(
                "UPDATE folders SET rel_path = ?1 WHERE id = ?2",
                params![rel, id],
            )?;
        }
        if let Some(row_id) = folder_row_id {
            let rel: String = transaction.query_row(
                "SELECT rel_path FROM folders WHERE id = ?1",
                [row_id],
                |row| row.get(0),
            )?;
            if rel != new_rel {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
        }

        let mut excluded = transaction
            .prepare("SELECT rel_path FROM folder_exclusions WHERE library_folder_id = ?1")?;
        let current: Vec<String> = excluded
            .query_map([library_id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        drop(excluded);
        let next: Vec<String> = current
            .iter()
            .map(|rel| rewrite_prefix(rel, &old_rel, &new_rel).unwrap_or_else(|| rel.clone()))
            .collect();
        let unique: HashSet<&str> = next.iter().map(String::as_str).collect();
        if unique.len() != next.len() {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        transaction.execute(
            "DELETE FROM folder_exclusions WHERE library_folder_id = ?1",
            [library_id],
        )?;
        for rel in &next {
            transaction.execute(
                "INSERT INTO folder_exclusions (library_folder_id, rel_path) VALUES (?1, ?2)",
                params![library_id, rel],
            )?;
        }
        Ok(())
    })
}

struct Located {
    library_folder_id: i64,
    folder_row_id: Option<i64>,
    rel: String,
    root_stored: String,
    old_abs: PathBuf,
    name: String,
    offline: bool,
    root: bool,
}

fn locate(index: &Index, ask: &FolderAsk) -> Result<Option<Located>> {
    if let Some(folder_id) = ask.folder_id {
        return index.read(move |connection| {
            connection
                .query_row(
                    "SELECT folders.rel_path, folders.library_folder_id, library_folders.path,
                            library_folders.offline
                     FROM folders
                     JOIN library_folders ON library_folders.id = folders.library_folder_id
                     WHERE folders.id = ?1",
                    [folder_id],
                    |row| {
                        let rel: String = row.get(0)?;
                        let library_folder_id: i64 = row.get(1)?;
                        let root_stored: String = row.get(2)?;
                        let offline: i64 = row.get(3)?;
                        Ok(located_from(
                            library_folder_id,
                            Some(folder_id),
                            rel,
                            root_stored,
                            offline != 0,
                        ))
                    },
                )
                .optional()
        });
    }
    let Some(library_folder_id) = ask.library_folder_id else {
        return Ok(None);
    };
    let Some(rel) = ask.rel_path.clone() else {
        return Ok(None);
    };
    if rel
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
        && !rel.is_empty()
    {
        return Ok(None);
    }
    index.read(move |connection| {
        let found: Option<(String, i64)> = connection
            .query_row(
                "SELECT path, offline FROM library_folders WHERE id = ?1",
                [library_folder_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((root_stored, offline)) = found else {
            return Ok(None);
        };
        let folder_row_id: Option<i64> = connection
            .query_row(
                "SELECT id FROM folders WHERE library_folder_id = ?1 AND rel_path = ?2",
                params![library_folder_id, rel],
                |row| row.get(0),
            )
            .optional()?;
        Ok(Some(located_from(
            library_folder_id,
            folder_row_id,
            rel,
            root_stored,
            offline != 0,
        )))
    })
}

fn located_from(
    library_folder_id: i64,
    folder_row_id: Option<i64>,
    rel: String,
    root_stored: String,
    offline: bool,
) -> Located {
    let old_abs = absolute(&root_stored, &rel);
    let name = old_abs
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| root_stored.clone());
    Located {
        library_folder_id,
        folder_row_id,
        root: rel.is_empty(),
        rel,
        root_stored,
        old_abs,
        name,
        offline,
    }
}

fn absolute(root: &str, rel: &str) -> PathBuf {
    let mut path = PathBuf::from(root);
    for part in rel.split('/').filter(|part| !part.is_empty()) {
        path.push(part);
    }
    path
}

fn renamed_rel(rel: &str, new_name: &str) -> String {
    match rel.rfind('/') {
        Some(index) => format!("{}/{new_name}", &rel[..index]),
        None => new_name.to_owned(),
    }
}

pub(crate) fn rewrite_prefix(path: &str, old: &str, new: &str) -> Option<String> {
    if old.is_empty() {
        return None;
    }
    if path == old {
        return Some(new.to_owned());
    }
    let prefix = format!("{old}/");
    path.strip_prefix(&prefix)
        .map(|rest| format!("{new}/{rest}"))
}

fn moved_library_path(stored: &str, old_abs: &Path, new_abs: &Path) -> Option<String> {
    let path = Path::new(stored);
    if path == old_abs {
        return Some(path_text(stored, new_abs));
    }
    let rest = path.strip_prefix(old_abs).ok()?;
    if rest.as_os_str().is_empty() {
        return Some(path_text(stored, new_abs));
    }
    Some(path_text(stored, &new_abs.join(rest)))
}

fn path_text(style_from: &str, path: &Path) -> String {
    let text = path.to_string_lossy();
    if style_from.contains('\\') && !style_from.contains('/') {
        text.replace('/', "\\")
    } else {
        text.replace('\\', "/")
    }
}

fn same_entry(left: &Path, right: &Path) -> bool {
    #[cfg(unix)]
    {
        let (Ok(left_meta), Ok(right_meta)) =
            (fs::symlink_metadata(left), fs::symlink_metadata(right))
        else {
            return false;
        };
        use std::os::unix::fs::MetadataExt;
        left_meta.dev() == right_meta.dev() && left_meta.ino() == right_meta.ino()
    }
    #[cfg(windows)]
    {
        // A case-only change is the same folder on a Windows disk. Comparing
        // the names avoids opening the folder, which could download one that
        // is online only. A genuinely different folder is still refused when
        // the rename itself fails.
        let (Some(left_name), Some(right_name)) = (left.file_name(), right.file_name()) else {
            return false;
        };
        left.parent() == right.parent() && left_name.eq_ignore_ascii_case(right_name)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (left, right);
        false
    }
}

/// Why `name` cannot be a folder's name, or nothing when it can.
pub(crate) fn name_problem(name: &str, rules: NameRules) -> Option<&'static str> {
    if name.is_empty() {
        return Some("The name is empty.");
    }
    if name == "." || name == ".." || name.starts_with('.') {
        return Some("That name cannot be used.");
    }
    if name.len() > 255 || name.chars().count() > 255 {
        return Some("That name cannot be used.");
    }
    if name.chars().any(|letter| letter.is_control()) {
        return Some("That name cannot be used.");
    }
    match rules {
        NameRules::Windows => {
            if name.ends_with([' ', '.'])
                || name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
                || windows_reserved(name)
            {
                return Some("That name cannot be used.");
            }
        }
        NameRules::Mac | NameRules::Other => {
            if name.contains(['/', '\\']) {
                return Some("That name cannot be used.");
            }
        }
    }
    None
}

fn windows_reserved(name: &str) -> bool {
    let stem = name.split(['.', ' ']).next().unwrap_or(name);
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && matches!(upper.as_bytes()[3], b'1'..=b'9'))
}

pub(crate) fn rename_failure(name: &str, error: &io::Error) -> String {
    if error.kind() == ErrorKind::NotFound {
        return format!("\"{name}\" is no longer there, so nothing was renamed.");
    }
    if error.kind() == ErrorKind::AlreadyExists {
        return format!("A folder named \"{name}\" is already there.");
    }
    let busy =
        error.kind() == ErrorKind::ResourceBusy || matches!(error.raw_os_error(), Some(32 | 33));
    if busy {
        return format!("\"{name}\" is in use, so it was not renamed. Nothing was changed.");
    }
    if error.kind() == ErrorKind::PermissionDenied {
        return format!(
            "\"{name}\" could not be renamed. Permission was denied. Nothing was changed."
        );
    }
    format!("\"{name}\" could not be renamed. Nothing was changed.")
}

fn rollback_sentence(name: &str, restored: bool) -> String {
    if restored {
        format!("\"{name}\" could not be renamed. Nothing was changed.")
    } else {
        format!("\"{name}\" was renamed on disk, but the list was not updated.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::{Disk, Opened};
    use std::io::Write;
    struct PlainDisk;

    impl Disk for PlainDisk {
        fn open(&self, _path: &Path) -> io::Result<Opened> {
            panic!("a rename must not open a file");
        }

        fn is_cloud_only(&self, _path: &Path) -> io::Result<bool> {
            Ok(false)
        }
    }

    struct CloudDisk;

    impl Disk for CloudDisk {
        fn open(&self, _path: &Path) -> io::Result<Opened> {
            panic!("a cloud-only folder must not be opened");
        }

        fn is_cloud_only(&self, _path: &Path) -> io::Result<bool> {
            Ok(true)
        }
    }

    struct Sample {
        scratch: tempfile::TempDir,
        index: Index,
        root: PathBuf,
        family: PathBuf,
        photo: PathBuf,
        family_id: i64,
        photo_id: i64,
        nested_id: i64,
        library_id: i64,
    }

    fn write_file(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = fs::File::create(path).unwrap();
        file.write_all(bytes).unwrap();
    }

    fn sample() -> Sample {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("Photos");
        let family = root.join("Family");
        let photo = family.join("a.jpg");
        write_file(&photo, b"photo-a");
        write_file(&family.join("nested").join("b.jpg"), b"photo-b");
        write_file(&family.join(".lightfolder.ini"), b"star=a.jpg\n");
        write_file(&root.join("Other").join("d.jpg"), b"photo-d");
        write_file(&root.join("Trips").join("Lisbon").join("c.jpg"), b"photo-c");
        let index = Index::open(&scratch.path().join("index.db")).unwrap();
        let root_text = root.display().to_string();
        index
            .write(move |transaction| {
                transaction.execute(
                    "INSERT INTO library_folders (path, added_at_ms, watch) VALUES (?1, 0, 1)",
                    [root_text],
                )?;
                let library_id = transaction.last_insert_rowid();
                transaction.execute(
                    "INSERT INTO folders (library_folder_id, rel_path, item_count, file_id, hidden)
                     VALUES (?1, '', 0, 1, 0),
                            (?1, 'Family', 1, 11, 1),
                            (?1, 'Family/nested', 1, 12, 0),
                            (?1, 'Other', 1, 13, 0),
                            (?1, 'Trips', 0, 14, 0),
                            (?1, 'Trips/Lisbon', 1, 15, 0)",
                    [library_id],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns, file_id, starred, hidden)
                     SELECT id, 'a.jpg', 0, 7, 5, 21, 1, 1 FROM folders WHERE rel_path = 'Family'",
                    [],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns, file_id, starred)
                     SELECT id, 'b.jpg', 0, 7, 6, 22, 0 FROM folders WHERE rel_path = 'Family/nested'",
                    [],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns, file_id)
                     SELECT id, 'd.jpg', 0, 7, 7, 23 FROM folders WHERE rel_path = 'Other'",
                    [],
                )?;
                transaction.execute(
                    "INSERT INTO folder_exclusions (library_folder_id, rel_path)
                     VALUES (?1, 'Family/skip'), (?1, 'Other/keep')",
                    [library_id],
                )?;
                Ok(())
            })
            .unwrap();
        let (library_id, family_id, photo_id, nested_id) = index
            .read(|connection| {
                let library_id: i64 =
                    connection.query_row("SELECT id FROM library_folders", [], |row| row.get(0))?;
                let family_id: i64 = connection.query_row(
                    "SELECT id FROM folders WHERE rel_path = 'Family'",
                    [],
                    |row| row.get(0),
                )?;
                let photo_id: i64 = connection.query_row(
                    "SELECT id FROM items WHERE name = 'a.jpg'",
                    [],
                    |row| row.get(0),
                )?;
                let nested_id: i64 = connection.query_row(
                    "SELECT id FROM items WHERE name = 'b.jpg'",
                    [],
                    |row| row.get(0),
                )?;
                Ok((library_id, family_id, photo_id, nested_id))
            })
            .unwrap();
        Sample {
            scratch,
            index,
            root,
            family,
            photo,
            family_id,
            photo_id,
            nested_id,
            library_id,
        }
    }

    fn checks<'a>(disk: &'a dyn Disk, removable: &'a dyn Fn(&Path) -> bool) -> Checks<'a> {
        Checks {
            disk,
            removable,
            rules: NameRules::Other,
            scanning: false,
        }
    }

    fn ask_family(sample: &Sample) -> FolderAsk {
        FolderAsk {
            folder_id: Some(sample.family_id),
            library_folder_id: None,
            rel_path: None,
        }
    }

    fn commit_name(
        sample: &Sample,
        name: &str,
        disk: &dyn Disk,
        removable: &dyn Fn(&Path) -> bool,
    ) -> FolderRenameDone {
        let plan = plan(
            &sample.index,
            &ask_family(sample),
            name,
            &checks(disk, removable),
        )
        .unwrap();
        commit_planned(&sample.index, &plan, &checks(disk, removable), |_| {})
    }

    fn rels(index: &Index) -> Vec<(String, i64, i64)> {
        index
            .read(|connection| {
                let mut query = connection
                    .prepare("SELECT rel_path, id, file_id FROM folders ORDER BY rel_path")?;
                let rows = query
                    .query_map([], |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get::<_, Option<i64>>(2)?.unwrap_or(0),
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .unwrap()
    }

    #[test]
    fn a_folder_rename_keeps_photos_stars_and_paths_under_it() {
        let sample = sample();
        let shown = preview(
            &sample.index,
            &ask_family(&sample),
            "Kin",
            &checks(&PlainDisk, &|_| false),
        )
        .unwrap();
        assert_eq!(shown.blocked, None, "{}", shown.sentence);
        assert_eq!(shown.sentence, "Rename \"Family\" to \"Kin\".");
        assert!(shown.path.ends_with("Family"), "{}", shown.path);

        let done = commit_name(&sample, "Kin", &PlainDisk, &|_| false);
        assert!(done.renamed, "{}", done.sentence);
        assert_eq!(done.old_rel, "Family");
        assert_eq!(done.new_rel, "Kin");
        assert!(!sample.family.exists());
        assert_eq!(
            fs::read(sample.root.join("Kin").join("a.jpg")).unwrap(),
            b"photo-a"
        );
        assert_eq!(
            fs::read(sample.root.join("Kin").join(".lightfolder.ini")).unwrap(),
            b"star=a.jpg\n"
        );
        assert_eq!(
            fs::read(sample.root.join("Other").join("d.jpg")).unwrap(),
            b"photo-d"
        );
        assert!(
            sample
                .root
                .join("Trips")
                .join("Lisbon")
                .join("c.jpg")
                .is_file()
        );

        let photo: (i64, i64, i64, i64) = sample
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT id, starred, hidden, file_id FROM items WHERE name = 'a.jpg'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
            })
            .unwrap();
        assert_eq!(photo, (sample.photo_id, 1, 1, 21));
        let nested: i64 = sample
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT items.id FROM items
                     JOIN folders ON folders.id = items.folder_id
                     WHERE items.name = 'b.jpg'",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(nested, sample.nested_id);
        let hidden: i64 = sample
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT hidden FROM folders WHERE rel_path = 'Kin'",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(hidden, 1);
        let paths: Vec<String> = rels(&sample.index)
            .into_iter()
            .map(|(path, _, _)| path)
            .collect();
        assert_eq!(
            paths,
            vec!["", "Kin", "Kin/nested", "Other", "Trips", "Trips/Lisbon",]
        );
        let file_ids: Vec<i64> = rels(&sample.index)
            .into_iter()
            .map(|(_, _, id)| id)
            .collect();
        assert_eq!(file_ids, vec![1, 11, 12, 13, 14, 15]);
        let excluded: Vec<String> = sample
            .index
            .read(|connection| {
                let mut query = connection
                    .prepare("SELECT rel_path FROM folder_exclusions ORDER BY rel_path")?;
                let rows = query
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?;
                Ok(rows)
            })
            .unwrap();
        assert_eq!(excluded, vec!["Kin/skip", "Other/keep"]);
        let root: String = sample
            .index
            .read(|connection| {
                connection.query_row("SELECT path FROM library_folders", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(root, sample.root.display().to_string());
        let watch: i64 = sample
            .index
            .read(|connection| {
                connection.query_row("SELECT watch FROM library_folders", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(watch, 1);
        assert!(!sample.photo.exists());
    }

    #[test]
    fn renaming_the_added_folder_keeps_the_paths_inside_it() {
        let sample = sample();
        let nested = sample.family.clone();
        let nested_text = nested.display().to_string();
        sample
            .index
            .write(move |transaction| {
                transaction.execute(
                    "INSERT INTO library_folders (path, added_at_ms, watch) VALUES (?1, 0, 1)",
                    [nested_text],
                )?;
                let id = transaction.last_insert_rowid();
                transaction.execute(
                    "INSERT INTO folders (library_folder_id, rel_path, item_count) VALUES (?1, '', 1)",
                    [id],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns, starred)
                     SELECT id, 'a.jpg', 0, 7, 5, 1 FROM folders
                     WHERE library_folder_id = ?1 AND rel_path = ''",
                    [id],
                )?;
                Ok(())
            })
            .unwrap();
        let root_id: i64 = sample
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT id FROM folders WHERE library_folder_id = ?1 AND rel_path = ''",
                    [sample.library_id],
                    |row| row.get(0),
                )
            })
            .unwrap();
        let plan = plan(
            &sample.index,
            &FolderAsk {
                folder_id: Some(root_id),
                library_folder_id: None,
                rel_path: None,
            },
            "Pictures",
            &checks(&PlainDisk, &|_| false),
        )
        .unwrap();
        let done = commit_planned(
            &sample.index,
            &plan,
            &checks(&PlainDisk, &|_| false),
            |_| {},
        );
        assert!(done.renamed, "{}", done.sentence);
        assert_eq!(done.old_rel, "");
        assert_eq!(done.new_rel, "");
        let pictures = sample.scratch.path().join("Pictures");
        assert!(pictures.join("Family").join("a.jpg").is_file());
        assert!(!sample.root.exists());
        let paths: Vec<String> = sample
            .index
            .read(|connection| {
                let mut query =
                    connection.prepare("SELECT path FROM library_folders ORDER BY path")?;
                let rows = query
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?;
                Ok(rows)
            })
            .unwrap();
        assert!(
            paths.iter().any(|path| path.ends_with("Pictures")),
            "{paths:?}"
        );
        assert!(
            paths.iter().any(|path| path.ends_with("Pictures/Family") || path.ends_with("Pictures\\Family")),
            "{paths:?}"
        );
        let inside: Vec<String> = sample
            .index
            .read(|connection| {
                let mut query = connection.prepare(
                    "SELECT rel_path FROM folders WHERE library_folder_id = ?1 ORDER BY rel_path",
                )?;
                let rows = query
                    .query_map([sample.library_id], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?;
                Ok(rows)
            })
            .unwrap();
        assert!(inside.contains(&"Family".to_owned()), "{inside:?}");
        assert!(inside.contains(&"Family/nested".to_owned()), "{inside:?}");
    }

    #[test]
    fn a_branch_folder_renames_the_folders_inside_it() {
        let sample = sample();
        let plan = plan(
            &sample.index,
            &FolderAsk {
                folder_id: None,
                library_folder_id: Some(sample.library_id),
                rel_path: Some("Trips".to_owned()),
            },
            "Journeys",
            &checks(&PlainDisk, &|_| false),
        )
        .unwrap();
        let done = commit_planned(
            &sample.index,
            &plan,
            &checks(&PlainDisk, &|_| false),
            |_| {},
        );
        assert!(done.renamed, "{}", done.sentence);
        assert!(
            sample
                .root
                .join("Journeys")
                .join("Lisbon")
                .join("c.jpg")
                .is_file()
        );
        assert!(!sample.root.join("Trips").exists());
        let paths: Vec<String> = rels(&sample.index)
            .into_iter()
            .map(|(path, _, _)| path)
            .collect();
        assert!(paths.contains(&"Journeys".to_owned()), "{paths:?}");
        assert!(paths.contains(&"Journeys/Lisbon".to_owned()), "{paths:?}");
        assert!(!paths.iter().any(|path| path.starts_with("Trips")));
    }

    #[test]
    fn an_empty_illegal_or_taken_name_changes_nothing() {
        let sample = sample();
        let disk = PlainDisk;
        let removable = |_: &Path| false;
        for (name, rules, piece) in [
            ("", NameRules::Other, "empty"),
            ("Kin/More", NameRules::Other, "cannot be used"),
            ("Kin\\More", NameRules::Windows, "cannot be used"),
            ("CON", NameRules::Windows, "cannot be used"),
            ("COM1.jpg", NameRules::Windows, "cannot be used"),
            ("Kin.", NameRules::Windows, "cannot be used"),
            ("Kin ", NameRules::Windows, "cannot be used"),
            ("Kin?", NameRules::Windows, "cannot be used"),
            (".hidden", NameRules::Mac, "cannot be used"),
            ("Family", NameRules::Other, "already its name"),
        ] {
            let mut look = checks(&disk, &removable);
            look.rules = rules;
            let shown = preview(&sample.index, &ask_family(&sample), name, &look).unwrap();
            assert!(shown.blocked.is_some(), "{name}");
            assert!(
                shown.sentence.contains(piece),
                "{} -> {}",
                name,
                shown.sentence
            );
            assert!(sample.family.is_dir(), "{name}");
        }
        write_file(&sample.root.join("Kin").join("taken.txt"), b"taken");
        let shown = preview(
            &sample.index,
            &ask_family(&sample),
            "Kin",
            &checks(&disk, &removable),
        )
        .unwrap();
        assert_eq!(
            shown.blocked.as_deref(),
            Some("A folder named \"Kin\" is already there.")
        );
        assert!(sample.family.join("a.jpg").is_file());
        let _ = fs::remove_dir_all(sample.root.join("Kin"));
        write_file(&sample.root.join("note.txt"), b"file");
        let shown = preview(
            &sample.index,
            &ask_family(&sample),
            "note.txt",
            &checks(&disk, &removable),
        )
        .unwrap();
        assert_eq!(
            shown.blocked.as_deref(),
            Some("A file named \"note.txt\" is already there.")
        );
        assert_eq!(fs::read(sample.root.join("note.txt")).unwrap(), b"file");
    }

    #[test]
    fn a_mac_name_may_hold_a_character_windows_refuses() {
        assert_eq!(name_problem("Q3: report", NameRules::Mac), None);
        assert_eq!(
            name_problem("Q3: report", NameRules::Windows),
            Some("That name cannot be used.")
        );
        assert_eq!(name_problem("Holiday", NameRules::Windows), None);
        assert_eq!(
            name_problem("LPT9", NameRules::Windows),
            Some("That name cannot be used.")
        );
        assert_eq!(name_problem("COM0", NameRules::Windows), None);
        assert_eq!(
            name_problem("Holiday/2024", NameRules::Mac),
            Some("That name cannot be used.")
        );
    }

    #[test]
    fn an_online_only_or_removable_folder_is_left_where_it_is() {
        let sample = sample();
        let shown = preview(
            &sample.index,
            &ask_family(&sample),
            "Kin",
            &checks(&CloudDisk, &|_| false),
        )
        .unwrap();
        assert!(shown.sentence.contains("online only"), "{}", shown.sentence);
        assert!(
            shown.sentence.contains("nothing was downloaded"),
            "{}",
            shown.sentence
        );
        assert!(sample.family.is_dir());
        let shown = preview(
            &sample.index,
            &ask_family(&sample),
            "Kin",
            &checks(&PlainDisk, &|_| true),
        )
        .unwrap();
        assert!(shown.sentence.contains("removable"), "{}", shown.sentence);
        let done = commit_name(&sample, "Kin", &PlainDisk, &|_| true);
        assert!(!done.renamed, "{}", done.sentence);
        assert!(sample.family.join("a.jpg").is_file());
    }

    #[test]
    fn an_offline_or_missing_folder_is_not_renamed() {
        let sample = sample();
        sample
            .index
            .write(|transaction| {
                transaction.execute("UPDATE library_folders SET offline = 1", [])?;
                Ok(())
            })
            .unwrap();
        let shown = preview(
            &sample.index,
            &ask_family(&sample),
            "Kin",
            &checks(&PlainDisk, &|_| false),
        )
        .unwrap();
        assert!(shown.sentence.contains("offline"), "{}", shown.sentence);
        assert!(sample.family.is_dir());
    }

    #[test]
    fn a_failed_index_update_puts_the_folder_name_back() {
        let sample = sample();
        let plan = plan(
            &sample.index,
            &ask_family(&sample),
            "Kin",
            &checks(&PlainDisk, &|_| false),
        )
        .unwrap();
        let library_id = sample.library_id;
        let done = commit_planned(
            &sample.index,
            &plan,
            &checks(&PlainDisk, &|_| false),
            |index| {
                index
                .write(move |transaction| {
                    transaction.execute(
                        "INSERT INTO folders (library_folder_id, rel_path, item_count) VALUES (?1, 'Kin', 0)",
                        [library_id],
                    )?;
                    Ok(())
                })
                .unwrap();
            },
        );
        assert!(!done.renamed, "{}", done.sentence);
        assert!(
            done.sentence.contains("Nothing was changed"),
            "{}",
            done.sentence
        );
        assert!(sample.family.join("a.jpg").is_file());
        assert!(!sample.root.join("Kin").exists());
        assert!(sample.family.is_dir());
        let still: String = sample
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT rel_path FROM folders WHERE id = ?1",
                    [sample.family_id],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(still, "Family");
    }

    #[test]
    fn permission_denied_and_a_folder_in_use_are_short_refusals() {
        let denied = io::Error::from(ErrorKind::PermissionDenied);
        assert_eq!(
            rename_failure("Family", &denied),
            "\"Family\" could not be renamed. Permission was denied. Nothing was changed."
        );
        let busy = io::Error::from_raw_os_error(32);
        assert!(rename_failure("Family", &busy).contains("in use"));
        assert!(rename_failure("Family", &busy).contains("Nothing was changed"));
        let locked = io::Error::from_raw_os_error(33);
        assert!(rename_failure("Family", &locked).contains("in use"));
    }

    #[test]
    fn a_folder_the_computer_will_not_rename_is_left_unchanged() {
        let sample = sample();
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&sample.root).unwrap().permissions();
            let mode = perms.mode();
            perms.set_mode(0o555);
            fs::set_permissions(&sample.root, perms).unwrap();
            mode
        };
        let done = commit_name(&sample, "Kin", &PlainDisk, &|_| false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut restore = fs::metadata(&sample.root).unwrap().permissions();
            restore.set_mode(mode);
            fs::set_permissions(&sample.root, restore).unwrap();
        }
        if done.renamed {
            // This user may rename inside a directory marked read-only.
            assert!(sample.root.join("Kin").join("a.jpg").is_file());
            return;
        }
        assert!(
            done.sentence.contains("Permission was denied")
                || done.sentence.contains("could not be renamed"),
            "{}",
            done.sentence
        );
        assert!(sample.family.join("a.jpg").is_file());
        let _ = mode;
    }
}
