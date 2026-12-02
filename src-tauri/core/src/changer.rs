//! Moving files without losing one. The window does not use this yet.
//!
//! The whole move is written into the index before the first file changes.
//! On the same disk the file is given its new name and only then loses the
//! old one, and the system refuses the new name when it is already taken.
//! Across disks the file is copied, read back, and only then is the
//! original removed. An unfinished move can be finished or put back.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::OptionalExtension;
use rusqlite::params;

use crate::Result;
use crate::index::Index;

const CHUNK: usize = 1024 * 1024;

/// What to do with a move that was still running when the app stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    /// Carry on with the files that were not finished.
    Finish,
    /// Put back every file this move had already changed.
    Undo,
}

/// One file the caller asked to move, and where it should go.
#[derive(Debug, Clone)]
pub struct MoveRequest {
    pub from: PathBuf,
    pub to_directory: PathBuf,
    /// A new file name in `to_directory`. When unset, the file keeps its name.
    pub to_name: Option<String>,
    /// The size and modified time the index has. A file that no longer
    /// matches is left where it is.
    pub size: u64,
    pub modified_ns: i64,
}

/// What a move did. A skipped file was not changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveReport {
    pub operation_id: i64,
    pub moved: Vec<(PathBuf, PathBuf)>,
    pub skipped: Vec<(PathBuf, String)>,
}

/// Moves the files. `force_copy` copies even on the same disk, which is how
/// the cross-disk checks are tested on one drive.
pub fn move_files(index: &Index, files: &[MoveRequest], force_copy: bool) -> Result<MoveReport> {
    let id = plan(index, files)?;
    run(index, id, files.len(), force_copy)?;
    finish_operation(index, id)?;
    report(index, id)
}

/// Writes the plan and then stops after `steps` files have moved, as if the
/// app had been killed. The operation stays running.
pub fn crash_after(
    index: &Index,
    files: &[MoveRequest],
    steps: usize,
    force_copy: bool,
) -> Result<i64> {
    let id = plan(index, files)?;
    run(index, id, steps, force_copy)?;
    Ok(id)
}

/// Gives the first file its new name and stops before the old name is
/// removed, as if the app had been killed between the two.
pub fn crash_after_link(index: &Index, file: &MoveRequest) -> Result<i64> {
    let id = plan(index, std::slice::from_ref(file))?;
    let Some(step) = next_planned(index, id)? else {
        return Ok(id);
    };
    let Planned {
        id: step_id,
        from,
        to,
        size,
        modified_ns: modified,
    } = step;
    if still_matches(&from, size, modified) {
        let to = spare_path(&to)?;
        fs::hard_link(&from, &to)?;
        let from_text = from.display().to_string();
        let to_text = to.display().to_string();
        index.write(move |transaction| {
            transaction.execute(
                "UPDATE operation_steps SET state = 'linked', from_path = ?1, to_path = ?2 WHERE id = ?3",
                params![from_text, to_text, step_id],
            )?;
            Ok(())
        })?;
    }
    Ok(id)
}

/// Finishes or undoes the move that was running. There is at most one.
pub fn recover(index: &Index, choice: Recovery) -> Result<Option<MoveReport>> {
    let running: Option<i64> = index.read(|connection| {
        connection
            .query_row(
                "SELECT id FROM operations WHERE state = 'running' ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()
    })?;
    let Some(id) = running else {
        return Ok(None);
    };
    settle_open(index, id, choice)?;
    match choice {
        Recovery::Finish => {
            run(index, id, usize::MAX, false)?;
            finish_operation(index, id)?;
        }
        Recovery::Undo => {
            undo_done_steps(index, id)?;
            set_operation_state(index, id, "undone")?;
        }
    }
    Ok(Some(report(index, id)?))
}

/// Puts back the latest finished move. A file that changed since, or whose
/// old name is now taken, is left and listed.
pub fn undo_last(index: &Index) -> Result<Option<MoveReport>> {
    let found: Option<(i64, String)> = index.read(|connection| {
        connection
            .query_row(
                "SELECT id, kind FROM operations
                 WHERE state = 'done' AND kind IN ('move', 'rotate')
                 ORDER BY id DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
    })?;
    let Some((id, kind)) = found else {
        return Ok(None);
    };
    if kind == "rotate" {
        return Ok(Some(crate::rotate::undo(index, id)?));
    }
    undo_done_steps(index, id)?;
    set_operation_state(index, id, "undone")?;
    Ok(Some(report(index, id)?))
}

/// Copies, compares, and only then removes the original. A copy that does
/// not match is deleted and the original is left untouched.
pub fn commit_copy(source: &Path, temporary: &Path, destination: &Path) -> io::Result<()> {
    if !same_bytes(source, temporary)? {
        let _ = fs::remove_file(temporary);
        return Err(io::Error::other("the copy did not match the original"));
    }
    if name_taken(destination) {
        let _ = fs::remove_file(temporary);
        return Err(io::Error::other(
            "the destination was taken while the copy was written",
        ));
    }
    fs::rename(temporary, destination)?;
    fs::remove_file(source)?;
    Ok(())
}

/// The size and modified time a move records, so a later check can see that
/// the file is still the one that was listed.
pub fn file_stamp(path: &Path) -> io::Result<(u64, i64)> {
    let meta = fs::metadata(path)?;
    Ok((meta.len(), modified_of(&meta)))
}

fn plan(index: &Index, files: &[MoveRequest]) -> Result<i64> {
    let created_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    let rows: Vec<(String, String, i64, i64)> = files
        .iter()
        .map(|file| {
            let name = match &file.to_name {
                Some(name) => name.clone().into(),
                None => file
                    .from
                    .file_name()
                    .map(|name| name.to_os_string())
                    .unwrap_or_default(),
            };
            (
                file.from.display().to_string(),
                file.to_directory.join(name).display().to_string(),
                file.size as i64,
                file.modified_ns,
            )
        })
        .collect();
    index.write(move |transaction| {
        transaction.execute(
            "INSERT INTO operations (kind, state, created_ms) VALUES ('move', 'running', ?1)",
            [created_ms],
        )?;
        let id = transaction.last_insert_rowid();
        let mut insert = transaction.prepare(
            "INSERT INTO operation_steps
             (operation_id, position, state, from_path, to_path, size, modified_ns)
             VALUES (?1, ?2, 'planned', ?3, ?4, ?5, ?6)",
        )?;
        for (position, (from, to, size, modified)) in rows.into_iter().enumerate() {
            insert.execute(params![id, position as i64, from, to, size, modified])?;
        }
        Ok(id)
    })
}

fn run(index: &Index, operation_id: i64, limit: usize, force_copy: bool) -> Result<()> {
    for _ in 0..limit {
        let Some(step) = next_planned(index, operation_id)? else {
            return Ok(());
        };
        let Planned {
            id: step_id,
            from,
            to,
            size,
            modified_ns: modified,
        } = step;
        if !fs::symlink_metadata(&from).is_ok_and(|meta| meta.is_file()) {
            note(
                index,
                step_id,
                "skipped",
                "This is not an ordinary file, so it was left.",
            )?;
            continue;
        }
        if !still_matches(&from, size, modified) {
            note(
                index,
                step_id,
                "skipped",
                "The file has changed since it was listed.",
            )?;
            continue;
        }
        let Some(directory) = to.parent() else {
            note(
                index,
                step_id,
                "skipped",
                "The destination is not inside a folder.",
            )?;
            continue;
        };
        if !directory_writable(directory) {
            note(
                index,
                step_id,
                "skipped",
                "The destination folder cannot be written.",
            )?;
            continue;
        }
        let to = spare_path(&to)?;
        remember_destination(index, step_id, &to)?;
        let copy = force_copy || !same_device(from.parent().unwrap_or(Path::new(".")), directory);
        if copy && free_bytes(directory).is_some_and(|free| free < size) {
            note(
                index,
                step_id,
                "skipped",
                "The destination does not have room for this file.",
            )?;
            continue;
        }
        if copy {
            if let Err(error) = copy_across(index, step_id, &from, &to) {
                note(index, step_id, "failed", &error.to_string())?;
                continue;
            }
        } else if let Err(error) = link_then_drop(index, step_id, &from, &to) {
            note(index, step_id, "failed", &error.to_string())?;
            continue;
        }
        let _ = retarget_item(index, &from, &to);
    }
    Ok(())
}

fn link_then_drop(index: &Index, step_id: i64, from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)?;
    let from_text = from.display().to_string();
    let to_text = to.display().to_string();
    index
        .write(move |transaction| {
            transaction.execute(
                "UPDATE operation_steps SET state = 'linked', from_path = ?1, to_path = ?2 WHERE id = ?3",
                params![from_text, to_text, step_id],
            )?;
            Ok(())
        })
        .map_err(|error| io::Error::other(error.to_string()))?;
    fs::remove_file(from)?;
    mark_done(index, step_id).map_err(|error| io::Error::other(error.to_string()))
}

fn copy_across(index: &Index, step_id: i64, from: &Path, to: &Path) -> io::Result<()> {
    let temporary = unfinished_path(to);
    let temporary_text = temporary.display().to_string();
    index
        .write(move |transaction| {
            transaction.execute(
                "UPDATE operation_steps SET state = 'copying', temp_path = ?1 WHERE id = ?2",
                params![temporary_text, step_id],
            )?;
            Ok(())
        })
        .map_err(|error| io::Error::other(error.to_string()))?;
    write_copy(from, &temporary)?;
    commit_copy(from, &temporary, to)?;
    mark_done(index, step_id).map_err(|error| io::Error::other(error.to_string()))
}

fn write_copy(from: &Path, temporary: &Path) -> io::Result<()> {
    let mut source = File::open(from)?;
    let mut copy = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary)?;
    let mut buffer = vec![0; CHUNK];
    loop {
        let read = source.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        copy.write_all(&buffer[..read])?;
    }
    copy.sync_all()?;
    Ok(())
}

fn unfinished_path(destination: &Path) -> PathBuf {
    let name = destination
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let directory = destination.parent().unwrap_or(Path::new("."));
    directory.join(format!("{name}.lightfolder-unfinished"))
}

fn settle_open(index: &Index, operation_id: i64, choice: Recovery) -> Result<()> {
    let open: Option<(i64, String, String, String)> = index.read(|connection| {
        connection
            .query_row(
                "SELECT id, state, from_path, to_path FROM operation_steps
                 WHERE operation_id = ?1 AND state IN ('linked', 'copying')
                 ORDER BY position LIMIT 1",
                [operation_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
    })?;
    let Some((step_id, state, from, to)) = open else {
        return Ok(());
    };
    let from = PathBuf::from(from);
    let to = PathBuf::from(to);
    if state == "linked" && still_linked(&from, &to) {
        match choice {
            Recovery::Finish => {
                let _ = fs::remove_file(&from);
                mark_done(index, step_id)?;
            }
            Recovery::Undo => {
                let _ = fs::remove_file(&to);
                note(index, step_id, "undone", "")?;
            }
        }
        return Ok(());
    }
    if state == "linked" && !from.exists() && to.exists() {
        return mark_done(index, step_id);
    }
    if state == "linked" && from.exists() && !to.exists() {
        return note(
            index,
            step_id,
            if choice == Recovery::Finish {
                "planned"
            } else {
                "undone"
            },
            "",
        );
    }
    let _ = fs::remove_file(unfinished_path(&to));
    if choice == Recovery::Finish {
        note(index, step_id, "planned", "")
    } else {
        note(index, step_id, "undone", "")
    }
}

fn undo_done_steps(index: &Index, operation_id: i64) -> Result<()> {
    let done: Vec<(i64, String, String, i64, i64)> = index.read(|connection| {
        let mut find = connection.prepare(
            "SELECT id, from_path, to_path, size, modified_ns FROM operation_steps
             WHERE operation_id = ?1 AND state = 'done' ORDER BY position DESC",
        )?;
        let rows = find.query_map([operation_id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?;
        rows.collect()
    })?;
    for (step_id, from, to, size, modified) in done {
        let from = PathBuf::from(from);
        let to = PathBuf::from(to);
        if name_taken(&from) {
            note(
                index,
                step_id,
                "skipped",
                "The old name is taken, so this file was left.",
            )?;
            continue;
        }
        if !still_matches(&to, size as u64, modified) {
            note(
                index,
                step_id,
                "skipped",
                "The file changed after it was moved, so it was left.",
            )?;
            continue;
        }
        if let Err(error) = put_back(&to, &from) {
            note(index, step_id, "skipped", &error.to_string())?;
            continue;
        }
        note(index, step_id, "undone", "")?;
        let _ = retarget_item(index, &to, &from);
    }
    Ok(())
}

fn put_back(from_now: &Path, original: &Path) -> io::Result<()> {
    fs::hard_link(from_now, original)?;
    fs::remove_file(from_now)
}

struct Planned {
    id: i64,
    from: PathBuf,
    to: PathBuf,
    size: u64,
    modified_ns: i64,
}

fn next_planned(index: &Index, operation_id: i64) -> Result<Option<Planned>> {
    index.read(|connection| {
        connection
            .query_row(
                "SELECT id, from_path, to_path, size, modified_ns FROM operation_steps
                 WHERE operation_id = ?1 AND state = 'planned' ORDER BY position LIMIT 1",
                [operation_id],
                |row| {
                    Ok(Planned {
                        id: row.get(0)?,
                        from: PathBuf::from(row.get::<_, String>(1)?),
                        to: PathBuf::from(row.get::<_, String>(2)?),
                        size: row.get::<_, i64>(3)? as u64,
                        modified_ns: row.get(4)?,
                    })
                },
            )
            .optional()
    })
}

fn still_matches(path: &Path, size: u64, modified_ns: i64) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    meta.len() == size && modified_of(&meta) == modified_ns
}

fn modified_of(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos() as i64)
        .unwrap_or(0)
}

fn name_taken(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn spare_path(wanted: &Path) -> io::Result<PathBuf> {
    if !name_taken(wanted) {
        return Ok(wanted.to_path_buf());
    }
    let directory = wanted.parent().unwrap_or(Path::new("."));
    let stem = wanted
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let extension = wanted
        .extension()
        .map(|extension| extension.to_string_lossy().into_owned());
    for number in 2..10_000 {
        let name = match &extension {
            Some(extension) => format!("{stem} ({number}).{extension}"),
            None => format!("{stem} ({number})"),
        };
        let candidate = directory.join(name);
        if !name_taken(&candidate) {
            return Ok(candidate);
        }
    }
    Err(io::Error::other("no free name for this file"))
}

fn same_bytes(left: &Path, right: &Path) -> io::Result<bool> {
    let mut left = File::open(left)?;
    let mut right = File::open(right)?;
    let mut a = vec![0; CHUNK];
    let mut b = vec![0; CHUNK];
    loop {
        let read_left = left.read(&mut a)?;
        let read_right = right.read(&mut b)?;
        if read_left != read_right || a[..read_left] != b[..read_right] {
            return Ok(false);
        }
        if read_left == 0 {
            return Ok(true);
        }
    }
}

fn still_linked(from: &Path, to: &Path) -> bool {
    if !from.exists() || !to.exists() {
        return false;
    }
    #[cfg(unix)]
    {
        same_inode(from, to)
    }
    #[cfg(windows)]
    {
        fs::metadata(from).ok().map(|meta| meta.len())
            == fs::metadata(to).ok().map(|meta| meta.len())
    }
}

#[cfg(unix)]
fn same_inode(left: &Path, right: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(left) = fs::symlink_metadata(left) else {
        return false;
    };
    let Ok(right) = fs::symlink_metadata(right) else {
        return false;
    };
    left.dev() == right.dev() && left.ino() == right.ino()
}

fn same_device(left: &Path, right: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(left) = fs::metadata(left) else {
            return false;
        };
        let Ok(right) = fs::metadata(right) else {
            return false;
        };
        left.dev() == right.dev()
    }
    #[cfg(windows)]
    {
        left.components().next().is_some() && left.components().next() == right.components().next()
    }
}

fn directory_writable(directory: &Path) -> bool {
    let probe = directory.join(".lightfolder-write-probe");
    match OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(probe);
            true
        }
        Err(_) => false,
    }
}

fn free_bytes(directory: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        let text = directory.to_string_lossy();
        let c_path = std::ffi::CString::new(text.as_bytes()).ok()?;
        let mut stat = unsafe { std::mem::zeroed::<libc::statvfs>() };
        if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let wide: Vec<u16> = directory
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free = 0u64;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 { None } else { Some(free) }
    }
}

fn mark_done(index: &Index, step_id: i64) -> Result<()> {
    index.write(move |transaction| {
        transaction.execute(
            "UPDATE operation_steps SET state = 'done' WHERE id = ?1",
            [step_id],
        )?;
        Ok(())
    })
}

fn remember_destination(index: &Index, step_id: i64, to: &Path) -> Result<()> {
    let to = to.display().to_string();
    index.write(move |transaction| {
        transaction.execute(
            "UPDATE operation_steps SET to_path = ?1 WHERE id = ?2",
            params![to, step_id],
        )?;
        Ok(())
    })
}

fn note(index: &Index, step_id: i64, state: &str, message: &str) -> Result<()> {
    let state = state.to_owned();
    let message = message.to_owned();
    index.write(move |transaction| {
        transaction.execute(
            "UPDATE operation_steps SET state = ?1, note = ?2 WHERE id = ?3",
            params![state, message, step_id],
        )?;
        Ok(())
    })
}

fn finish_operation(index: &Index, operation_id: i64) -> Result<()> {
    let failed: bool = index.read(|connection| {
        let count: i64 = connection.query_row(
            "SELECT COUNT(*) FROM operation_steps WHERE operation_id = ?1 AND state = 'failed'",
            [operation_id],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    })?;
    set_operation_state(index, operation_id, if failed { "failed" } else { "done" })
}

fn set_operation_state(index: &Index, operation_id: i64, state: &str) -> Result<()> {
    let state = state.to_owned();
    index.write(move |transaction| {
        transaction.execute(
            "UPDATE operations SET state = ?1 WHERE id = ?2",
            params![state, operation_id],
        )?;
        Ok(())
    })
}

fn report(index: &Index, operation_id: i64) -> Result<MoveReport> {
    index.read(|connection| {
        let mut find = connection.prepare(
            "SELECT state, from_path, to_path, note FROM operation_steps WHERE operation_id = ?1 ORDER BY position",
        )?;
        let rows = find.query_map([operation_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?;
        let mut moved = Vec::new();
        let mut skipped = Vec::new();
        for row in rows {
            let (state, from, to, note) = row?;
            if state == "done" || state == "undone" {
                moved.push((PathBuf::from(from), PathBuf::from(to)));
            } else if state == "skipped" || state == "failed" {
                skipped.push((PathBuf::from(from), note.unwrap_or_default()));
            }
        }
        Ok(MoveReport { operation_id, moved, skipped })
    })
}

/// If both paths are inside the library, the item keeps its number and
/// follows the file. A file the index does not know is left alone.
fn retarget_item(index: &Index, from: &Path, to: &Path) -> Result<()> {
    let from = slashed(from);
    let to = slashed(to);
    index.write(move |transaction| {
        let folders: Vec<(i64, String, String)> = {
            let mut find = transaction.prepare(
                "SELECT folders.id, folders.rel_path, library_folders.path
                 FROM folders JOIN library_folders ON library_folders.id = folders.library_folder_id",
            )?;
            let rows = find.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let Some((folder_id, name)) = place_of(&folders, &from) else {
            return Ok(());
        };
        let found: Option<i64> = transaction
            .query_row(
                "SELECT id FROM items WHERE folder_id = ?1 AND name = ?2",
                params![folder_id, name],
                |row| row.get(0),
            )
            .optional()?;
        if found.is_none() {
            return Ok(());
        }
        let Some((dest_folder, dest_name)) = place_of(&folders, &to) else {
            return Ok(());
        };
        transaction.execute(
            "UPDATE items SET folder_id = ?1, name = ?2 WHERE folder_id = ?3 AND name = ?4",
            params![dest_folder, dest_name, folder_id, name],
        )?;
        Ok(())
    })
}

fn place_of(folders: &[(i64, String, String)], path: &str) -> Option<(i64, String)> {
    let mut best: Option<(usize, i64, String)> = None;
    for (folder_id, rel_path, root) in folders {
        let folder = if rel_path.is_empty() {
            slashed(Path::new(root))
        } else {
            format!("{}/{rel_path}", slashed(Path::new(root)))
        };
        let prefix = if folder.ends_with('/') {
            folder
        } else {
            format!("{folder}/")
        };
        if let Some(name) = path.strip_prefix(&prefix)
            && !name.contains('/')
            && best.as_ref().is_none_or(|best| prefix.len() > best.0)
        {
            best = Some((prefix.len(), *folder_id, name.to_owned()));
        }
    }
    best.map(|(_, folder_id, name)| (folder_id, name))
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn request(path: &Path, to_directory: &Path) -> MoveRequest {
        let (size, modified_ns) = file_stamp(path).unwrap();
        MoveRequest {
            from: path.to_path_buf(),
            to_directory: to_directory.to_path_buf(),
            to_name: None,
            size,
            modified_ns,
        }
    }

    fn open_index(folder: &Path) -> (PathBuf, Index) {
        let path = folder.join("index.db");
        let index = Index::open(&path).unwrap();
        (path, index)
    }

    #[test]
    fn an_existing_name_is_kept_and_the_new_file_is_numbered() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("from");
        let dest = scratch.path().join("to");
        write_file(&source.join("photo.jpg"), b"the original");
        write_file(&dest.join("photo.jpg"), b"already here");
        let (_path, index) = open_index(scratch.path());
        let report =
            move_files(&index, &[request(&source.join("photo.jpg"), &dest)], false).unwrap();
        assert_eq!(report.skipped, Vec::new());
        assert_eq!(fs::read(dest.join("photo.jpg")).unwrap(), b"already here");
        assert_eq!(
            fs::read(dest.join("photo (2).jpg")).unwrap(),
            b"the original"
        );
        assert!(!source.join("photo.jpg").exists());
    }

    #[test]
    fn a_copy_that_does_not_match_leaves_the_original() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("photo.jpg");
        let temporary = scratch.path().join("photo.jpg.lightfolder-unfinished");
        let destination = scratch.path().join("elsewhere").join("photo.jpg");
        write_file(&source, b"the original bytes");
        write_file(&temporary, b"a short copy");
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        let error = commit_copy(&source, &temporary, &destination).unwrap_err();
        assert!(error.to_string().contains("did not match"));
        assert_eq!(fs::read(&source).unwrap(), b"the original bytes");
        assert!(!temporary.exists());
        assert!(!destination.exists());
    }

    #[test]
    fn a_checked_copy_removes_the_original_only_after_it_matches() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("from");
        let dest = scratch.path().join("to");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&dest).unwrap();
        write_file(&source.join("photo.jpg"), b"the original bytes");
        let (_path, index) = open_index(scratch.path());
        let report =
            move_files(&index, &[request(&source.join("photo.jpg"), &dest)], true).unwrap();
        assert!(report.skipped.is_empty(), "{report:?}");
        assert_eq!(
            fs::read(dest.join("photo.jpg")).unwrap(),
            b"the original bytes"
        );
        assert!(!source.join("photo.jpg").exists());
        assert!(!dest.join("photo.jpg.lightfolder-unfinished").exists());
    }

    #[test]
    fn a_crash_between_files_can_be_finished_or_put_back() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("from");
        let dest = scratch.path().join("to");
        fs::create_dir_all(&dest).unwrap();
        write_file(&source.join("one.jpg"), b"one");
        write_file(&source.join("two.jpg"), b"two");
        let (index_path, index) = open_index(scratch.path());
        crash_after(
            &index,
            &[
                request(&source.join("one.jpg"), &dest),
                request(&source.join("two.jpg"), &dest),
            ],
            1,
            false,
        )
        .unwrap();
        drop(index);
        let index = Index::open(&index_path).unwrap();
        recover(&index, Recovery::Finish).unwrap();
        assert_eq!(fs::read(dest.join("one.jpg")).unwrap(), b"one");
        assert_eq!(fs::read(dest.join("two.jpg")).unwrap(), b"two");
        assert!(!source.join("one.jpg").exists());
        assert!(!source.join("two.jpg").exists());

        let source = scratch.path().join("back");
        let dest = scratch.path().join("away");
        fs::create_dir_all(&dest).unwrap();
        write_file(&source.join("one.jpg"), b"one");
        write_file(&source.join("two.jpg"), b"two");
        crash_after(
            &index,
            &[
                request(&source.join("one.jpg"), &dest),
                request(&source.join("two.jpg"), &dest),
            ],
            1,
            false,
        )
        .unwrap();
        drop(index);
        let index = Index::open(&index_path).unwrap();
        recover(&index, Recovery::Undo).unwrap();
        assert_eq!(fs::read(source.join("one.jpg")).unwrap(), b"one");
        assert_eq!(fs::read(source.join("two.jpg")).unwrap(), b"two");
        assert!(!dest.join("one.jpg").exists());
        assert!(!dest.join("two.jpg").exists());
    }

    #[test]
    fn a_crash_after_the_new_name_is_given_can_be_finished_or_put_back() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("from");
        let dest = scratch.path().join("to");
        fs::create_dir_all(&dest).unwrap();
        write_file(&source.join("photo.jpg"), b"photo");
        let (index_path, index) = open_index(scratch.path());
        let file = request(&source.join("photo.jpg"), &dest);
        crash_after_link(&index, &file).unwrap();
        assert!(source.join("photo.jpg").exists());
        assert_eq!(fs::read(dest.join("photo.jpg")).unwrap(), b"photo");
        drop(index);
        let index = Index::open(&index_path).unwrap();
        recover(&index, Recovery::Finish).unwrap();
        assert!(!source.join("photo.jpg").exists());
        assert_eq!(fs::read(dest.join("photo.jpg")).unwrap(), b"photo");

        write_file(&source.join("photo.jpg"), b"photo");
        let _ = fs::remove_file(dest.join("photo.jpg"));
        let file = request(&source.join("photo.jpg"), &dest);
        crash_after_link(&index, &file).unwrap();
        drop(index);
        let index = Index::open(&index_path).unwrap();
        recover(&index, Recovery::Undo).unwrap();
        assert_eq!(fs::read(source.join("photo.jpg")).unwrap(), b"photo");
        assert!(!dest.join("photo.jpg").exists());
    }

    #[test]
    fn undo_leaves_a_file_that_changed_after_the_move() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("from");
        let dest = scratch.path().join("to");
        fs::create_dir_all(&dest).unwrap();
        write_file(&source.join("photo.jpg"), b"photo");
        let (_path, index) = open_index(scratch.path());
        move_files(&index, &[request(&source.join("photo.jpg"), &dest)], false).unwrap();
        fs::write(dest.join("photo.jpg"), b"photo plus a change").unwrap();
        let report = undo_last(&index).unwrap().unwrap();
        assert!(report.skipped[0].1.contains("changed"));
        assert_eq!(
            fs::read(dest.join("photo.jpg")).unwrap(),
            b"photo plus a change"
        );
        assert!(!source.join("photo.jpg").exists());
    }

    #[test]
    fn the_item_keeps_its_number_when_its_file_moves() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("library");
        let source = root.join("a");
        let dest = root.join("b");
        write_file(&source.join("photo.jpg"), b"photo");
        fs::create_dir_all(&dest).unwrap();
        let (_path, index) = open_index(scratch.path());
        let root_text = root.display().to_string();
        index
            .write(move |transaction| {
                transaction.execute(
                    "INSERT INTO library_folders (path, added_at_ms) VALUES (?1, 0)",
                    [root_text],
                )?;
                let library_id = transaction.last_insert_rowid();
                transaction.execute(
                    "INSERT INTO folders (library_folder_id, rel_path, item_count) VALUES (?1, 'a', 1), (?1, 'b', 0)",
                    [library_id],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns)
                     SELECT id, 'photo.jpg', 0, 5, 0 FROM folders WHERE rel_path = 'a'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        move_files(&index, &[request(&source.join("photo.jpg"), &dest)], false).unwrap();
        let (id, folder): (i64, String) = index
            .read(|connection| {
                connection.query_row(
                    "SELECT items.id, folders.rel_path FROM items JOIN folders ON folders.id = items.folder_id",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
            })
            .unwrap();
        assert_eq!(id, 1);
        assert_eq!(folder, "b");
        assert_eq!(fs::read(dest.join("photo.jpg")).unwrap(), b"photo");
    }
}
