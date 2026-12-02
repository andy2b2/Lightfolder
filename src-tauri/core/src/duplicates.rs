//! Finds files whose contents are exactly the same.
//!
//! A file whose size no other file shares is skipped without being opened.
//! The rest are compared by a hash of a piece from the start and the end,
//! then by a hash of the whole file. Those hashes are saved with the size
//! and modified time they were taken from, so a later search reads only
//! files that are new or changed.
//!
//! Hidden files, hidden folders, and offline folders are skipped. An
//! online-only file is never opened.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::Result;
use crate::disk::{Disk, Opened};
use crate::index::Index;
use crate::moves;

/// Bytes read from each end of a large file. A file of twice this size, or
/// smaller, is hashed in full at the first step.
const SAMPLE: u64 = 65_536;

/// One file in a set of identical copies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateFile {
    pub id: u32,
    pub name: String,
    pub folder: String,
    pub date_ms: Option<i64>,
    pub starred: bool,
}

/// Identical copies. `keep_id` is the one marked keep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateSet {
    pub keep_id: u32,
    pub files: Vec<DuplicateFile>,
}

/// What a search found. Nothing has been removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateReport {
    pub sets: Vec<DuplicateSet>,
    pub looked_at: u32,
    pub skipped: u32,
    pub cancelled: bool,
    pub sentence: String,
}

struct Row {
    id: i64,
    name: String,
    size: i64,
    modified_ns: i64,
    date_ms: Option<i64>,
    starred: bool,
    folder: String,
    sort_key: String,
    path: PathBuf,
    sample: Option<[u8; 32]>,
    whole: Option<[u8; 32]>,
}

struct Stored {
    id: i64,
    size: i64,
    modified_ns: i64,
    sample: [u8; 32],
    whole: Option<[u8; 32]>,
}

/// Searches `folder_id`, or the whole library when it is `None`.
/// `on_progress` is told how far the search has got, as (done, total, name).
pub fn find(
    index: &Index,
    folder_id: Option<i64>,
    disk: &dyn Disk,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u32, u32, &str),
) -> Result<DuplicateReport> {
    let whole_library = folder_id.is_none();
    let mut rows = shared_sizes(index, folder_id)?;
    let total = rows.len() as u32;
    let mut skipped = 0u32;
    let mut pending = Vec::new();

    for (place, row) in rows.iter_mut().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            save(index, &mut pending)?;
            return Ok(stopped());
        }
        on_progress(place as u32, total, &row.name);
        if row.sample.is_some() {
            continue;
        }
        match read_sample(disk, row) {
            Sample::Ready { sample, whole } => {
                row.sample = Some(sample);
                row.whole = whole;
                pending.push(stored(row));
                if pending.len() >= 100 {
                    save(index, &mut pending)?;
                }
            }
            Sample::Skip => {
                skipped += 1;
                row.sample = None;
            }
        }
    }
    save(index, &mut pending)?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(stopped());
    }

    let mut groups: HashMap<(i64, [u8; 32]), Vec<usize>> = HashMap::new();
    for (place, row) in rows.iter().enumerate() {
        if let Some(sample) = row.sample {
            groups.entry((row.size, sample)).or_default().push(place);
        }
    }
    let mut need_whole = Vec::new();
    for places in groups.values() {
        if places.len() < 2 {
            continue;
        }
        for &place in places {
            if rows[place].whole.is_none() {
                need_whole.push(place);
            }
        }
    }

    let second = total + need_whole.len() as u32;
    for (place, index_in_rows) in need_whole.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            save(index, &mut pending)?;
            return Ok(stopped());
        }
        let row = &mut rows[*index_in_rows];
        on_progress(total + place as u32, second, &row.name);
        match read_whole(disk, row) {
            Some(whole) => {
                row.whole = Some(whole);
                pending.push(stored(row));
            }
            None => {
                skipped += 1;
                row.sample = None;
                row.whole = None;
            }
        }
    }
    save(index, &mut pending)?;

    let sets = group_sets(&rows);
    let sentence = if sets.is_empty() {
        let where_ = if whole_library {
            "the library"
        } else {
            "this folder"
        };
        format!("No duplicates in {where_}.")
    } else if sets.len() == 1 {
        "Found 1 set of identical files.".to_owned()
    } else {
        format!("Found {} sets of identical files.", sets.len())
    };
    Ok(DuplicateReport {
        sets,
        looked_at: total,
        skipped,
        cancelled: false,
        sentence,
    })
}

/// The ticked copies, or a sentence when a tick would remove every copy in
/// a set. Nothing is removed here.
pub fn copies_to_remove(
    sets: &[Vec<u32>],
    ticked: &[u32],
) -> std::result::Result<Vec<u32>, String> {
    if ticked.is_empty() {
        return Err("Tick the copies to remove.".to_owned());
    }
    let chosen: std::collections::HashSet<u32> = ticked.iter().copied().collect();
    for set in sets {
        if !set.is_empty() && set.iter().all(|id| chosen.contains(id)) {
            return Err("One copy in each set has to stay.".to_owned());
        }
    }
    let known: std::collections::HashSet<u32> = sets.iter().flatten().copied().collect();
    Ok(ticked
        .iter()
        .copied()
        .filter(|id| known.contains(id))
        .collect())
}

fn stopped() -> DuplicateReport {
    DuplicateReport {
        sets: Vec::new(),
        looked_at: 0,
        skipped: 0,
        cancelled: true,
        sentence: "Stopped. Nothing was listed.".to_owned(),
    }
}

fn stored(row: &Row) -> Stored {
    Stored {
        id: row.id,
        size: row.size,
        modified_ns: row.modified_ns,
        sample: row.sample.unwrap_or([0; 32]),
        whole: row.whole,
    }
}

fn save(index: &Index, rows: &mut Vec<Stored>) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let batch = std::mem::take(rows);
    index.write(move |transaction| {
        for row in batch {
            let whole = row.whole.map(|bytes| bytes.to_vec());
            transaction.execute(
                "INSERT INTO fingerprints (item_id, size, modified_ns, sample, whole)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (item_id) DO UPDATE SET
                    size = excluded.size,
                    modified_ns = excluded.modified_ns,
                    sample = excluded.sample,
                    whole = excluded.whole",
                rusqlite::params![
                    row.id,
                    row.size,
                    row.modified_ns,
                    row.sample.to_vec(),
                    whole
                ],
            )?;
        }
        Ok(())
    })
}

fn shared_sizes(index: &Index, folder_id: Option<i64>) -> Result<Vec<Row>> {
    index.read(move |connection| {
        let mut query = connection.prepare(
            "WITH shared AS (
                SELECT items.size AS size
                FROM items
                JOIN folders ON folders.id = items.folder_id
                JOIN library_folders ON library_folders.id = folders.library_folder_id
                WHERE items.hidden = 0 AND folders.hidden = 0 AND library_folders.offline = 0
                  AND (?1 IS NULL OR items.folder_id = ?1)
                GROUP BY items.size
                HAVING COUNT(*) > 1
            )
            SELECT items.id, items.name, items.size, items.modified_ns, items.date_ms,
                   items.starred, folders.rel_path, library_folders.path,
                   fingerprints.sample, fingerprints.whole,
                   fingerprints.size, fingerprints.modified_ns
            FROM items
            JOIN folders ON folders.id = items.folder_id
            JOIN library_folders ON library_folders.id = folders.library_folder_id
            JOIN shared ON shared.size = items.size
            LEFT JOIN fingerprints ON fingerprints.item_id = items.id
            WHERE items.hidden = 0 AND folders.hidden = 0 AND library_folders.offline = 0
              AND (?1 IS NULL OR items.folder_id = ?1)",
        )?;
        let rows = query
            .query_map(rusqlite::params![folder_id], |row| {
                let name: String = row.get(1)?;
                let rel: String = row.get(6)?;
                let library: String = row.get(7)?;
                let dir = moves::under(&library, &rel);
                let sort_key = format!("{}\0{name}", dir.display());
                let folder = if rel.is_empty() {
                    dir.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| library)
                } else {
                    rel
                };
                let size: i64 = row.get(2)?;
                let modified_ns: i64 = row.get(3)?;
                let stored_size: Option<i64> = row.get(10)?;
                let stored_modified: Option<i64> = row.get(11)?;
                let fresh = stored_size == Some(size) && stored_modified == Some(modified_ns);
                Ok(Row {
                    id: row.get(0)?,
                    name,
                    size,
                    modified_ns,
                    date_ms: row.get(4)?,
                    starred: row.get::<_, i64>(5)? != 0,
                    folder,
                    sort_key,
                    path: {
                        let mut path = dir;
                        path.push(&row.get::<_, String>(1)?);
                        path
                    },
                    sample: if fresh { hash_blob(row.get(8)?) } else { None },
                    whole: if fresh { hash_blob(row.get(9)?) } else { None },
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

fn hash_blob(bytes: Option<Vec<u8>>) -> Option<[u8; 32]> {
    let bytes = bytes?;
    let array: [u8; 32] = bytes.try_into().ok()?;
    Some(array)
}

enum Sample {
    Ready {
        sample: [u8; 32],
        whole: Option<[u8; 32]>,
    },
    Skip,
}

fn read_sample(disk: &dyn Disk, row: &Row) -> Sample {
    if row.size < 0 {
        return Sample::Skip;
    }
    let opened = match disk.open(&row.path) {
        Ok(Opened::File(file)) => file,
        _ => return Sample::Skip,
    };
    match hash_sample(opened, row.size as u64) {
        Ok((sample, whole)) => Sample::Ready { sample, whole },
        Err(_) => Sample::Skip,
    }
}

fn read_whole(disk: &dyn Disk, row: &Row) -> Option<[u8; 32]> {
    if row.size < 0 {
        return None;
    }
    let mut file = match disk.open(&row.path) {
        Ok(Opened::File(file)) => file,
        _ => return None,
    };
    if file.metadata().ok()?.len() != row.size as u64 {
        return None;
    }
    hash_stream(&mut file).ok()
}

/// Hashes the sample, and the whole file when it is small enough that the
/// sample already covered it. A file whose length is not the recorded size
/// is refused.
fn hash_sample(mut file: File, size: u64) -> std::io::Result<([u8; 32], Option<[u8; 32]>)> {
    if file.metadata()?.len() != size {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the file's size changed",
        ));
    }
    if size <= SAMPLE * 2 {
        let whole = hash_stream(&mut file)?;
        return Ok((whole, Some(whole)));
    }
    let mut head = vec![0u8; SAMPLE as usize];
    file.read_exact(&mut head)?;
    file.seek(SeekFrom::End(-(SAMPLE as i64)))?;
    let mut tail = vec![0u8; SAMPLE as usize];
    file.read_exact(&mut tail)?;
    let mut hasher = Sha256::new();
    hasher.update(&head);
    hasher.update(&tail);
    Ok((hasher.finalize().into(), None))
}

fn hash_stream(file: &mut File) -> std::io::Result<[u8; 32]> {
    file.rewind()?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65_536];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().into())
}

fn group_sets(rows: &[Row]) -> Vec<DuplicateSet> {
    let mut groups: HashMap<(i64, [u8; 32]), Vec<&Row>> = HashMap::new();
    for row in rows {
        if let (Some(_sample), Some(whole)) = (row.sample, row.whole) {
            groups.entry((row.size, whole)).or_default().push(row);
        }
    }
    let mut sets: Vec<DuplicateSet> = groups
        .into_values()
        .filter(|group| group.len() >= 2)
        .map(|mut group| {
            group.sort_by_key(|row| row.sort_key.clone());
            let keep = group.iter().find(|row| row.starred).unwrap_or(&group[0]);
            let keep_id = keep.id as u32;
            DuplicateSet {
                keep_id,
                files: group
                    .into_iter()
                    .filter_map(|row| {
                        u32::try_from(row.id).ok().map(|id| DuplicateFile {
                            id,
                            name: row.name.clone(),
                            folder: row.folder.clone(),
                            date_ms: row.date_ms,
                            starred: row.starred,
                        })
                    })
                    .collect(),
            }
        })
        .collect();
    sets.sort_by_key(|set| set.keep_id);
    sets
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::Opened;
    use rusqlite::params;
    use std::io;
    use std::path::Path;
    use std::sync::Mutex;

    struct CountingDisk {
        cloud: Vec<String>,
        opened: Mutex<Vec<String>>,
    }

    impl CountingDisk {
        fn new(cloud: &[&str]) -> Self {
            Self {
                cloud: cloud.iter().map(|name| (*name).to_owned()).collect(),
                opened: Mutex::new(Vec::new()),
            }
        }

        fn opened(&self) -> Vec<String> {
            self.opened.lock().unwrap().clone()
        }
    }

    impl Disk for CountingDisk {
        fn open(&self, path: &Path) -> io::Result<Opened> {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if self.cloud.iter().any(|cloud| cloud == &name) {
                return Ok(Opened::CloudOnly);
            }
            self.opened.lock().unwrap().push(name);
            crate::disk::RealDisk.open(path)
        }

        fn is_cloud_only(&self, path: &Path) -> io::Result<bool> {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            Ok(self.cloud.iter().any(|cloud| cloud == &name))
        }
    }

    fn write(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    struct Library {
        _scratch: tempfile::TempDir,
        index: Index,
        folder_id: i64,
    }

    fn build(files: &[(&str, &str, &[u8], bool)]) -> Library {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("Photos");
        let index = Index::open(&scratch.path().join("index.db")).unwrap();
        let root_text = root.display().to_string();
        index
            .write(move |transaction| {
                transaction.execute(
                    "INSERT INTO library_folders (path, added_at_ms) VALUES (?1, 0)",
                    [root_text],
                )?;
                Ok(())
            })
            .unwrap();
        for (rel, name, bytes, starred) in files {
            let path = root.join(rel).join(name);
            write(&path, bytes);
            let (size, modified) = crate::changer::file_stamp(&path).unwrap();
            let rel = (*rel).to_owned();
            let name = (*name).to_owned();
            let starred = i64::from(*starred);
            index
                .write(move |transaction| {
                    let library_id: i64 =
                        transaction
                            .query_row("SELECT id FROM library_folders", [], |row| row.get(0))?;
                    transaction.execute(
                        "INSERT INTO folders (library_folder_id, rel_path, item_count)
                         VALUES (?1, ?2, 1)
                         ON CONFLICT (library_folder_id, rel_path) DO NOTHING",
                        params![library_id, rel],
                    )?;
                    transaction.execute(
                        "INSERT INTO items (folder_id, name, kind, size, modified_ns, starred)
                         SELECT id, ?2, 0, ?3, ?4, ?5 FROM folders WHERE rel_path = ?1",
                        params![rel, name, size as i64, modified, starred],
                    )?;
                    Ok(())
                })
                .unwrap();
        }
        let folder_id: i64 = index
            .read(|connection| {
                connection.query_row(
                    "SELECT id FROM folders WHERE rel_path = 'Lisbon'",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        Library {
            _scratch: scratch,
            index,
            folder_id,
        }
    }

    fn search(index: &Index, folder: Option<i64>, disk: &dyn Disk) -> DuplicateReport {
        find(index, folder, disk, &AtomicBool::new(false), |_, _, _| {}).unwrap()
    }

    #[test]
    fn identical_files_are_one_set_and_the_starred_copy_is_kept() {
        let library = build(&[
            ("Lisbon", "a.jpg", b"same-photo", false),
            ("Skiing", "b.jpg", b"same-photo", true),
            ("Lisbon", "c.jpg", b"different", false),
        ]);
        let disk = CountingDisk::new(&[]);
        let found = search(&library.index, None, &disk);
        assert_eq!(found.sets.len(), 1, "{}", found.sentence);
        let starred = found.sets[0]
            .files
            .iter()
            .find(|file| file.starred)
            .unwrap();
        assert_eq!(found.sets[0].keep_id, starred.id);
        assert_eq!(found.sets[0].files.len(), 2);

        let opened_once = disk.opened().len();
        let again = search(&library.index, None, &disk);
        assert_eq!(again.sets.len(), 1);
        assert_eq!(
            disk.opened().len(),
            opened_once,
            "a second search read the files again: {:?}",
            disk.opened()
        );
    }

    #[test]
    fn the_same_size_with_different_contents_is_not_a_duplicate() {
        let mut left = vec![7u8; 200_000];
        let mut right = left.clone();
        left[100_000] = 1;
        right[100_000] = 2;
        let library = build(&[
            ("Lisbon", "left.jpg", &left, false),
            ("Lisbon", "right.jpg", &right, false),
        ]);
        let found = search(&library.index, None, &CountingDisk::new(&[]));
        assert!(found.sets.is_empty(), "{}", found.sentence);
    }

    #[test]
    fn an_online_only_file_is_not_opened() {
        let library = build(&[
            ("Lisbon", "local.jpg", b"same-photo", false),
            ("Lisbon", "online.jpg", b"same-photo", false),
        ]);
        let disk = CountingDisk::new(&["online.jpg"]);
        let found = search(&library.index, None, &disk);
        assert!(found.sets.is_empty(), "{}", found.sentence);
        assert!(!disk.opened().iter().any(|name| name == "online.jpg"));
    }

    #[test]
    fn a_hidden_file_is_skipped_and_a_folder_search_stays_in_that_folder() {
        let library = build(&[
            ("Lisbon", "a.jpg", b"same-photo", false),
            ("Skiing", "b.jpg", b"same-photo", false),
        ]);
        library
            .index
            .write(|transaction| {
                transaction.execute("UPDATE items SET hidden = 1 WHERE name = 'b.jpg'", [])?;
                Ok(())
            })
            .unwrap();
        let hidden = search(&library.index, None, &CountingDisk::new(&[]));
        assert!(hidden.sets.is_empty(), "{}", hidden.sentence);

        library
            .index
            .write(|transaction| {
                transaction.execute("UPDATE items SET hidden = 0 WHERE name = 'b.jpg'", [])?;
                Ok(())
            })
            .unwrap();
        let one_folder = search(
            &library.index,
            Some(library.folder_id),
            &CountingDisk::new(&[]),
        );
        assert!(one_folder.sets.is_empty(), "{}", one_folder.sentence);
    }

    #[test]
    fn ticking_every_copy_is_refused() {
        let refused = copies_to_remove(&[vec![1, 2]], &[1, 2]);
        assert!(refused.is_err());
        let kept = copies_to_remove(&[vec![1, 2], vec![3, 4]], &[2, 4]).unwrap();
        assert_eq!(kept, vec![2, 4]);
    }

    #[test]
    fn cancel_lists_nothing() {
        let library = build(&[
            ("Lisbon", "a.jpg", b"same-photo", false),
            ("Lisbon", "b.jpg", b"same-photo", false),
        ]);
        let found = find(
            &library.index,
            None,
            &CountingDisk::new(&[]),
            &AtomicBool::new(true),
            |_, _, _| {},
        )
        .unwrap();
        assert!(found.cancelled);
        assert!(found.sets.is_empty());
    }
}
