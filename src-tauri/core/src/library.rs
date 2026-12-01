//! The library: the folders the user added, and the scans that fill the
//! index from them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rusqlite::params;
use serde::Serialize;

use crate::index::Index;
use crate::scanner::{self, ScannedFolder};
use crate::{Error, Result};

/// Scan results are saved in batches of about this many files.
const BATCH_FILES: usize = 2_000;
/// While scanning, the window is told about new results at most this often.
const NOTIFY_INTERVAL: Duration = Duration::from_millis(250);

/// Called, from any thread, whenever what `Library::snapshot` returns has
/// changed.
pub type ChangeListener = Arc<dyn Fn() + Send + Sync>;

pub struct Library {
    pub(crate) index: Index,
    on_change: ChangeListener,
    /// The scan of each library folder that is running or has finished since
    /// the app started.
    scans: Mutex<HashMap<i64, Arc<Scan>>>,
    scan_finished: Condvar,
}

struct Scan {
    cancel: AtomicBool,
    files_found: AtomicU64,
    outcome: Mutex<ScanOutcome>,
    /// Set once the scan has ended and the change listener has been told.
    announced: AtomicBool,
}

#[derive(Clone)]
enum ScanOutcome {
    Running,
    Done,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddOutcome {
    /// The folder was added and its scan has started.
    Added { library_folder_id: i64 },
    /// The folder is already a library folder, or sits inside one.
    AlreadyInLibrary { library_folder_id: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySnapshot {
    pub library_folders: Vec<LibraryFolderSnapshot>,
    pub total_items: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFolderSnapshot {
    pub id: i64,
    pub path: String,
    /// The last part of the path, for display.
    pub name: String,
    pub item_count: u64,
    pub scan: ScanSnapshot,
    /// The folders at or below this one that have photos or videos directly
    /// inside, in path order.
    pub folders: Vec<FolderSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderSnapshot {
    pub id: i64,
    pub rel_path: String,
    pub item_count: u64,
    /// The date the folder is listed under in the "By date" list, as
    /// wall-clock milliseconds: the date of its newest photo or video.
    /// Dates in the future, from a camera whose clock was set wrong, are
    /// passed over (see `FolderDate`).
    pub date_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "state"
)]
pub enum ScanSnapshot {
    Scanning {
        files_found: u64,
    },
    Done,
    /// The folder could not be listed at all.
    Failed {
        message: String,
    },
}

impl Library {
    /// Opens the index at `index_path` and carries on with any first scan
    /// that was cut short the last time the app ran.
    pub fn open(index_path: &Path, on_change: ChangeListener) -> Result<Arc<Library>> {
        let library = Arc::new(Library {
            index: Index::open(index_path)?,
            on_change,
            scans: Mutex::new(HashMap::new()),
            scan_finished: Condvar::new(),
        });

        let unfinished: Vec<(i64, String)> = library.index.read(|connection| {
            connection
                .prepare("SELECT id, path FROM library_folders WHERE last_full_check_ms IS NULL")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })?;
        let mut scans = library.scans.lock().unwrap();
        for (id, path) in unfinished {
            library.start_scan(&mut scans, id, PathBuf::from(path));
        }
        drop(scans);

        Ok(library)
    }

    /// The random name the index was given when it was created.
    pub(crate) fn index_id(&self) -> Result<String> {
        self.index.read(|connection| {
            connection.query_row(
                "SELECT value FROM about WHERE key = 'index_id'",
                [],
                |row| row.get(0),
            )
        })
    }

    /// Adds a folder to the library and starts scanning it in the background.
    pub fn add_folder(self: &Arc<Self>, folder: &Path) -> Result<AddOutcome> {
        // The real, full path, so the same folder reached two ways is
        // recognised as one.
        let folder = dunce::canonicalize(folder)?;
        if !folder.is_dir() {
            return Err(Error::NotAFolder(folder.display().to_string()));
        }
        let Some(path) = folder.to_str().map(str::to_owned) else {
            return Err(Error::UnsupportedPath(folder.display().to_string()));
        };

        // Held throughout, so two adds cannot overlap.
        let mut scans = self.scans.lock().unwrap();

        let existing: Vec<(i64, String)> = self.index.read(|connection| {
            connection
                .prepare("SELECT id, path FROM library_folders")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })?;
        if let Some((id, _)) = existing
            .iter()
            .find(|(_, existing)| folder.starts_with(existing))
        {
            return Ok(AddOutcome::AlreadyInLibrary {
                library_folder_id: *id,
            });
        }
        // Library folders inside the new one would be indexed twice, so the
        // new folder takes their place.
        let swallowed: Vec<i64> = existing
            .iter()
            .filter(|(_, existing)| Path::new(existing).starts_with(&folder))
            .map(|(id, _)| *id)
            .collect();
        for id in &swallowed {
            if let Some(scan) = scans.remove(id) {
                scan.cancel.store(true, Ordering::Relaxed);
            }
        }

        let added_at_ms = now_ms();
        let insert_path = path.clone();
        let id = self.index.write(move |transaction| {
            for id in swallowed {
                transaction.execute("DELETE FROM library_folders WHERE id = ?1", [id])?;
            }
            transaction.execute(
                "INSERT INTO library_folders (path, added_at_ms) VALUES (?1, ?2)",
                params![insert_path, added_at_ms],
            )?;
            Ok(transaction.last_insert_rowid())
        })?;

        self.start_scan(&mut scans, id, folder);
        drop(scans);
        (self.on_change)();
        Ok(AddOutcome::Added {
            library_folder_id: id,
        })
    }

    /// Forgets a library folder and everything indexed from it. Nothing on
    /// disk is touched.
    pub fn remove_folder(&self, library_folder_id: i64) -> Result<()> {
        let mut scans = self.scans.lock().unwrap();
        if let Some(scan) = scans.remove(&library_folder_id) {
            scan.cancel.store(true, Ordering::Relaxed);
        }
        let removed = self.index.write(move |transaction| {
            transaction.execute(
                "DELETE FROM library_folders WHERE id = ?1",
                [library_folder_id],
            )
        })?;
        drop(scans);
        self.scan_finished.notify_all();
        if removed == 0 {
            return Err(Error::UnknownLibraryFolder(library_folder_id));
        }
        (self.on_change)();
        Ok(())
    }

    /// Everything the window shows about the library right now.
    pub fn snapshot(&self) -> Result<LibrarySnapshot> {
        type FolderRow = (i64, i64, String, i64);
        type Rows = (Vec<(i64, String)>, Vec<FolderRow>, HashMap<i64, FolderDate>);
        let latest_believed = latest_believable_date();
        let (library_rows, folder_rows, dates): Rows = self.index.read(|connection| {
            let library_rows = connection
                .prepare("SELECT id, path FROM library_folders ORDER BY path COLLATE NOCASE")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let folder_rows = connection
                .prepare(
                    "SELECT library_folder_id, id, rel_path, item_count FROM folders
                         WHERE item_count > 0 ORDER BY rel_path COLLATE NOCASE",
                )?
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            // Every item's date, folder by folder. Two numbers per
            // item, so this stays quick for a large library.
            let mut dates: HashMap<i64, FolderDate> = HashMap::new();
            let mut find = connection.prepare(&format!(
                "SELECT folder_id, {} FROM items",
                crate::views::item_date_sql()
            ))?;
            let mut rows = find.query([])?;
            while let Some(row) = rows.next()? {
                dates
                    .entry(row.get(0)?)
                    .or_default()
                    .add(row.get(1)?, latest_believed);
            }
            Ok((library_rows, folder_rows, dates))
        })?;

        let mut folders_by_library: HashMap<i64, Vec<FolderSnapshot>> = HashMap::new();
        for (library_folder_id, id, rel_path, item_count) in folder_rows {
            folders_by_library
                .entry(library_folder_id)
                .or_default()
                .push(FolderSnapshot {
                    id,
                    rel_path,
                    item_count: item_count.max(0) as u64,
                    date_ms: dates.get(&id).and_then(FolderDate::date),
                });
        }

        let scans = self.scans.lock().unwrap();
        let library_folders: Vec<_> = library_rows
            .into_iter()
            .map(|(id, path)| {
                let folders = folders_by_library.remove(&id).unwrap_or_default();
                let scan = match scans.get(&id) {
                    None => ScanSnapshot::Done,
                    Some(scan) => match scan.outcome.lock().unwrap().clone() {
                        ScanOutcome::Running => ScanSnapshot::Scanning {
                            files_found: scan.files_found.load(Ordering::Relaxed),
                        },
                        ScanOutcome::Done => ScanSnapshot::Done,
                        ScanOutcome::Failed(message) => ScanSnapshot::Failed { message },
                    },
                };
                LibraryFolderSnapshot {
                    id,
                    name: display_name(&path),
                    path,
                    item_count: folders.iter().map(|folder| folder.item_count).sum(),
                    scan,
                    folders,
                }
            })
            .collect();

        Ok(LibrarySnapshot {
            total_items: library_folders.iter().map(|folder| folder.item_count).sum(),
            library_folders,
        })
    }

    /// Waits until no scan is running and the change listener has heard
    /// about the last one ending. For tests and speed measurements.
    pub fn wait_for_scans(&self) {
        let scans = self.scans.lock().unwrap();
        let _scans = self
            .scan_finished
            .wait_while(scans, |scans| {
                scans
                    .values()
                    .any(|scan| !scan.announced.load(Ordering::Relaxed))
            })
            .unwrap();
    }

    /// Lists a library folder again, as the catch-up check of a later
    /// milestone will.
    #[cfg(test)]
    pub(crate) fn rescan_for_tests(self: &Arc<Self>, library_folder_id: i64) {
        let path: String = self
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT path FROM library_folders WHERE id = ?1",
                    [library_folder_id],
                    |row| row.get(0),
                )
            })
            .unwrap();
        let mut scans = self.scans.lock().unwrap();
        self.start_scan(&mut scans, library_folder_id, PathBuf::from(path));
    }

    fn start_scan(
        self: &Arc<Self>,
        scans: &mut HashMap<i64, Arc<Scan>>,
        library_folder_id: i64,
        root: PathBuf,
    ) {
        let scan = Arc::new(Scan {
            cancel: AtomicBool::new(false),
            files_found: AtomicU64::new(0),
            outcome: Mutex::new(ScanOutcome::Running),
            announced: AtomicBool::new(false),
        });
        scans.insert(library_folder_id, scan.clone());

        let library = self.clone();
        let spawned = thread::Builder::new().name("scan".into()).spawn(move || {
            let outcome = library.run_scan(library_folder_id, &root, &scan);
            // A cancelled scan belongs to a folder that is being removed.
            if !scan.cancel.load(Ordering::Relaxed) {
                *scan.outcome.lock().unwrap() = match outcome {
                    Ok(()) => ScanOutcome::Done,
                    Err(error) => ScanOutcome::Failed(error.to_string()),
                };
            }
            (library.on_change)();
            scan.announced.store(true, Ordering::Relaxed);
            // Taking the lock first means a waiter is either not yet
            // checking, or already waiting to be woken.
            drop(library.scans.lock().unwrap());
            library.scan_finished.notify_all();
        });
        if let Err(error) = spawned {
            let scan = &scans[&library_folder_id];
            *scan.outcome.lock().unwrap() = ScanOutcome::Failed(error.to_string());
            scan.announced.store(true, Ordering::Relaxed);
        }
    }

    fn run_scan(&self, library_folder_id: i64, root: &Path, scan: &Scan) -> Result<()> {
        let mut batch: Vec<ScannedFolder> = Vec::new();
        let mut batch_files = 0;
        let mut last_notified = Instant::now();
        let mut failure: Option<Error> = None;

        let summary = scanner::scan(root, &scan.cancel, |folder| {
            if failure.is_some() {
                return;
            }
            batch_files += folder.files.len();
            batch.push(folder);
            if batch_files < BATCH_FILES {
                return;
            }
            let saved = batch_files as u64;
            batch_files = 0;
            match self.save_batch(library_folder_id, std::mem::take(&mut batch)) {
                Ok(()) => {
                    scan.files_found.fetch_add(saved, Ordering::Relaxed);
                    if last_notified.elapsed() >= NOTIFY_INTERVAL {
                        last_notified = Instant::now();
                        (self.on_change)();
                    }
                }
                Err(error) => {
                    failure = Some(error);
                    scan.cancel.store(true, Ordering::Relaxed);
                }
            }
        })?;

        if let Some(error) = failure {
            return Err(error);
        }
        if summary.cancelled {
            return Ok(());
        }
        self.save_batch(library_folder_id, batch)?;
        scan.files_found
            .fetch_add(batch_files as u64, Ordering::Relaxed);

        let finished_at_ms = now_ms();
        self.index.write(move |transaction| {
            transaction.execute(
                "UPDATE library_folders SET last_full_check_ms = ?1 WHERE id = ?2",
                params![finished_at_ms, library_folder_id],
            )
        })?;
        Ok(())
    }

    /// Records the listings of several folders in one all-or-nothing step.
    fn save_batch(&self, library_folder_id: i64, batch: Vec<ScannedFolder>) -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        self.index.write(move |transaction| {
            let mut save_folder = transaction.prepare_cached(
                "INSERT INTO folders (library_folder_id, rel_path, item_count)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT (library_folder_id, rel_path)
                 DO UPDATE SET item_count = excluded.item_count
                 RETURNING id",
            )?;
            let mut save_item = transaction.prepare_cached(
                "INSERT INTO items (folder_id, name, kind, size, modified_ns, file_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (folder_id, name)
                 DO UPDATE SET kind = excluded.kind, size = excluded.size,
                     modified_ns = excluded.modified_ns, file_id = excluded.file_id,
                     -- A file that has changed has its details read again, and
                     -- is no longer known to last as long as it did.
                     meta_state = CASE
                         WHEN size = excluded.size AND modified_ns = excluded.modified_ns
                         THEN meta_state ELSE 0 END,
                     duration_ms = CASE
                         WHEN size = excluded.size AND modified_ns = excluded.modified_ns
                         THEN duration_ms END",
            )?;
            for folder in &batch {
                // Fails, undoing the whole batch, if the library folder was
                // removed while this scan was running.
                let folder_id: i64 = save_folder.query_row(
                    params![
                        library_folder_id,
                        folder.rel_path,
                        folder.files.len() as i64
                    ],
                    |row| row.get(0),
                )?;
                for file in &folder.files {
                    save_item.execute(params![
                        folder_id,
                        file.name,
                        file.kind.as_index_value(),
                        file.size as i64,
                        file.modified_ns,
                        file.file_id.map(|id| id as i64),
                    ])?;
                }
            }
            Ok(())
        })
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// How far past this computer's clock a photo's date may be and still be
/// believed. A photo's date is the time on the camera's own clock, which
/// on a trip can be most of a day ahead of the clock here.
const CLOCKS_DIFFER_BY_AT_MOST_MS: i64 = 24 * 60 * 60 * 1000;

/// The latest date a photo or video can honestly carry, as wall-clock
/// milliseconds on this computer's clock.
fn latest_believable_date() -> i64 {
    let offset_ms = i64::from(chrono::Local::now().offset().local_minus_utc()) * 1000;
    now_ms() + offset_ms + CLOCKS_DIFFER_BY_AT_MOST_MS
}

/// Works out the date a folder is listed under: that of its newest photo
/// or video. A date in the future is a camera clock set wrong, so the
/// newest date that is not in the future is used. A folder holding only
/// future dates goes by the earliest of them, the least wrong.
#[derive(Debug, Default, Clone, Copy)]
struct FolderDate {
    newest_believed: Option<i64>,
    earliest_in_the_future: Option<i64>,
}

impl FolderDate {
    fn add(&mut self, date_ms: i64, latest_believed: i64) {
        if date_ms <= latest_believed {
            self.newest_believed = Some(self.newest_believed.map_or(date_ms, |d| d.max(date_ms)));
        } else {
            self.earliest_in_the_future = Some(
                self.earliest_in_the_future
                    .map_or(date_ms, |d| d.min(date_ms)),
            );
        }
    }

    fn date(&self) -> Option<i64> {
        self.newest_believed.or(self.earliest_in_the_future)
    }
}

fn display_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .map_or_else(|| path.to_owned(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::AtomicUsize;

    struct Fixture {
        _home: tempfile::TempDir,
        index_path: PathBuf,
        photos: PathBuf,
        changes: Arc<AtomicUsize>,
    }

    impl Fixture {
        /// A library folder with 5 photos and 1 video in 3 folders.
        fn new() -> Fixture {
            let home = tempfile::tempdir().unwrap();
            let photos = dunce::canonicalize(home.path()).unwrap().join("Photos");
            for path in [
                "top.jpg",
                "2019/Lisbon/a.jpg",
                "2019/Lisbon/b.jpg",
                "2019/Lisbon/c.mov",
                "2019/Lisbon/notes.txt",
                "2018/Skiing/d.png",
                "2018/Skiing/e.heic",
            ] {
                let path = photos.join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, b"contents").unwrap();
            }
            Fixture {
                index_path: home.path().join("index.db"),
                _home: home,
                photos,
                changes: Arc::new(AtomicUsize::new(0)),
            }
        }

        fn open(&self) -> Arc<Library> {
            let changes = self.changes.clone();
            Library::open(
                &self.index_path,
                Arc::new(move || {
                    changes.fetch_add(1, Ordering::Relaxed);
                }),
            )
            .unwrap()
        }

        fn files_on_disk(&self) -> usize {
            fn count(folder: &Path) -> usize {
                fs::read_dir(folder)
                    .unwrap()
                    .map(|entry| entry.unwrap().path())
                    .map(|path| if path.is_dir() { count(&path) } else { 1 })
                    .sum()
            }
            count(&self.photos)
        }
    }

    fn added(outcome: AddOutcome) -> i64 {
        match outcome {
            AddOutcome::Added { library_folder_id } => library_folder_id,
            other => panic!("expected the folder to be added, got {other:?}"),
        }
    }

    fn folder_counts(folder: &LibraryFolderSnapshot) -> Vec<(&str, u64)> {
        folder
            .folders
            .iter()
            .map(|folder| (folder.rel_path.as_str(), folder.item_count))
            .collect()
    }

    #[test]
    fn adding_a_folder_scans_it_and_reports_folders_with_counts() {
        let fixture = Fixture::new();
        let library = fixture.open();

        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();

        let snapshot = library.snapshot().unwrap();
        assert_eq!(snapshot.total_items, 6);
        assert_eq!(snapshot.library_folders.len(), 1);
        let folder = &snapshot.library_folders[0];
        assert_eq!(folder.id, id);
        assert_eq!(folder.path, fixture.photos.to_str().unwrap());
        assert_eq!(folder.name, "Photos");
        assert_eq!(folder.item_count, 6);
        assert_eq!(folder.scan, ScanSnapshot::Done);
        assert_eq!(
            folder_counts(folder),
            [("", 1), ("2018/Skiing", 2), ("2019/Lisbon", 3)]
        );
        assert!(fixture.changes.load(Ordering::Relaxed) >= 2);
    }

    #[test]
    fn the_index_records_each_file() {
        let fixture = Fixture::new();
        let library = fixture.open();
        library.add_folder(&fixture.photos).unwrap();
        library.wait_for_scans();

        let rows: Vec<(String, String, i64, i64, bool)> = library
            .index
            .read(|connection| {
                connection
                    .prepare(
                        "SELECT rel_path, name, kind, size, file_id IS NOT NULL AND modified_ns > 0
                         FROM items JOIN folders ON folders.id = folder_id
                         ORDER BY rel_path, name",
                    )?
                    .query_map([], |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                        ))
                    })?
                    .collect()
            })
            .unwrap();

        let expected = [
            ("", "top.jpg", 0),
            ("2018/Skiing", "d.png", 0),
            ("2018/Skiing", "e.heic", 0),
            ("2019/Lisbon", "a.jpg", 0),
            ("2019/Lisbon", "b.jpg", 0),
            ("2019/Lisbon", "c.mov", 1),
        ]
        .map(|(folder, name, kind)| (folder.to_string(), name.to_string(), kind, 8, true));
        assert_eq!(rows, expected);
    }

    #[test]
    fn the_library_is_still_there_after_restarting() {
        let fixture = Fixture::new();
        let library = fixture.open();
        library.add_folder(&fixture.photos).unwrap();
        library.wait_for_scans();
        let before = library.snapshot().unwrap();
        drop(library);

        let library = fixture.open();

        assert_eq!(library.snapshot().unwrap(), before);
    }

    #[test]
    fn adding_a_folder_already_covered_changes_nothing() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        let before = library.snapshot().unwrap();

        let same = library.add_folder(&fixture.photos).unwrap();
        let inside = library.add_folder(&fixture.photos.join("2019")).unwrap();
        // The same folder, reached by a roundabout path.
        let roundabout = library
            .add_folder(&fixture.photos.join("2019").join("..").join("2018"))
            .unwrap();

        let already = AddOutcome::AlreadyInLibrary {
            library_folder_id: id,
        };
        assert_eq!(
            [same, inside, roundabout],
            [already.clone(), already.clone(), already]
        );
        assert_eq!(library.snapshot().unwrap(), before);
    }

    #[test]
    fn adding_a_parent_folder_takes_the_place_of_folders_inside_it() {
        let fixture = Fixture::new();
        let library = fixture.open();
        library
            .add_folder(&fixture.photos.join("2019").join("Lisbon"))
            .unwrap();
        library.add_folder(&fixture.photos.join("2018")).unwrap();
        library.wait_for_scans();
        assert_eq!(library.snapshot().unwrap().total_items, 5);

        library.add_folder(&fixture.photos).unwrap();
        library.wait_for_scans();

        let snapshot = library.snapshot().unwrap();
        assert_eq!(snapshot.library_folders.len(), 1);
        assert_eq!(snapshot.library_folders[0].name, "Photos");
        assert_eq!(snapshot.total_items, 6);
    }

    #[test]
    fn sibling_folders_with_similar_names_are_separate() {
        let fixture = Fixture::new();
        fs::create_dir_all(fixture.photos.join("2019 extra")).unwrap();
        fs::write(fixture.photos.join("2019 extra").join("x.jpg"), b"x").unwrap();
        let library = fixture.open();

        added(library.add_folder(&fixture.photos.join("2019")).unwrap());
        added(
            library
                .add_folder(&fixture.photos.join("2019 extra"))
                .unwrap(),
        );
        library.wait_for_scans();

        assert_eq!(library.snapshot().unwrap().total_items, 4);
    }

    #[test]
    fn removing_a_folder_forgets_it_and_leaves_the_disk_alone() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        let on_disk = fixture.files_on_disk();

        library.remove_folder(id).unwrap();

        let snapshot = library.snapshot().unwrap();
        assert!(snapshot.library_folders.is_empty());
        assert_eq!(snapshot.total_items, 0);
        let rows: i64 = library
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT (SELECT count(*) FROM folders) + (SELECT count(*) FROM items)",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(rows, 0);
        assert_eq!(fixture.files_on_disk(), on_disk);
        assert!(matches!(
            library.remove_folder(id),
            Err(Error::UnknownLibraryFolder(_))
        ));
    }

    #[test]
    fn removing_a_folder_while_it_is_being_scanned_leaves_nothing_behind() {
        let fixture = Fixture::new();
        for folder in 0..300 {
            let folder = fixture.photos.join(format!("more/{folder}"));
            fs::create_dir_all(&folder).unwrap();
            for file in 0..20 {
                fs::write(folder.join(format!("{file}.jpg")), b"").unwrap();
            }
        }
        let library = fixture.open();

        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.remove_folder(id).unwrap();
        library.wait_for_scans();
        // Lets a batch that was already on its way reach the writer.
        let rows: i64 = library
            .index
            .write(|transaction| {
                transaction.query_row(
                    "SELECT (SELECT count(*) FROM library_folders)
                        + (SELECT count(*) FROM folders) + (SELECT count(*) FROM items)",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();

        assert_eq!(rows, 0);
        assert!(library.snapshot().unwrap().library_folders.is_empty());
    }

    #[test]
    fn a_scan_cut_short_is_finished_at_the_next_start_without_duplicates() {
        let fixture = Fixture::new();
        let library = fixture.open();
        library.add_folder(&fixture.photos).unwrap();
        library.wait_for_scans();
        let complete = library.snapshot().unwrap();
        // Put the index back to how a half-finished scan leaves it.
        library
            .index
            .write(|transaction| {
                transaction.execute("UPDATE library_folders SET last_full_check_ms = NULL", [])?;
                transaction.execute("DELETE FROM folders WHERE rel_path = '2018/Skiing'", [])
            })
            .unwrap();
        drop(library);

        let library = fixture.open();
        library.wait_for_scans();

        let snapshot = library.snapshot().unwrap();
        assert_eq!(snapshot.total_items, 6);
        assert_eq!(
            folder_counts(&snapshot.library_folders[0]),
            folder_counts(&complete.library_folders[0])
        );
        let items: i64 = library
            .index
            .read(|connection| {
                connection.query_row("SELECT count(*) FROM items", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(items, 6);
    }

    #[test]
    fn a_folder_that_cannot_be_listed_keeps_its_entries_and_says_so() {
        let fixture = Fixture::new();
        let library = fixture.open();
        library.add_folder(&fixture.photos).unwrap();
        library.wait_for_scans();
        library
            .index
            .write(|transaction| {
                transaction.execute("UPDATE library_folders SET last_full_check_ms = NULL", [])
            })
            .unwrap();
        drop(library);
        // As if the drive holding the folder had been unplugged.
        let unplugged = fixture.photos.with_file_name("Photos (unplugged)");
        fs::rename(&fixture.photos, &unplugged).unwrap();

        let library = fixture.open();
        library.wait_for_scans();

        let snapshot = library.snapshot().unwrap();
        assert_eq!(snapshot.total_items, 6);
        assert!(matches!(
            snapshot.library_folders[0].scan,
            ScanSnapshot::Failed { .. }
        ));
    }

    #[test]
    fn only_folders_can_be_added() {
        let fixture = Fixture::new();
        let library = fixture.open();

        assert!(matches!(
            library.add_folder(&fixture.photos.join("top.jpg")),
            Err(Error::NotAFolder(_))
        ));
        assert!(matches!(
            library.add_folder(&fixture.photos.join("not there")),
            Err(Error::Io(_))
        ));
        assert!(library.snapshot().unwrap().library_folders.is_empty());
    }

    #[test]
    fn a_folder_goes_by_its_newest_date_that_is_not_in_the_future() {
        let dated = |dates: &[i64]| {
            let mut folder = FolderDate::default();
            for date in dates {
                folder.add(*date, 1_000);
            }
            folder.date()
        };
        assert_eq!(dated(&[]), None);
        assert_eq!(dated(&[7]), Some(7));
        assert_eq!(dated(&[30, 10, 20]), Some(30));
        // Today itself is not the future.
        assert_eq!(dated(&[900, 1_000]), Some(1_000));
        // A camera whose clock was set years ahead.
        assert_eq!(dated(&[104, 9_999, 101, 5_000, 103]), Some(104));
        // Nothing but future dates: the least wrong of them.
        assert_eq!(dated(&[9_999, 5_000]), Some(5_000));
    }

    #[test]
    fn a_date_a_few_hours_ahead_of_this_computers_clock_is_believed() {
        let offset_ms = i64::from(chrono::Local::now().offset().local_minus_utc()) * 1000;
        let now = now_ms() + offset_ms;
        let limit = latest_believable_date();
        // A camera on a trip, set to a clock most of a day ahead.
        assert!(now + 14 * 60 * 60 * 1000 <= limit);
        assert!(now + 3 * 24 * 60 * 60 * 1000 > limit);
    }

    #[test]
    fn the_window_is_sent_the_snapshot_in_the_agreed_shape() {
        let snapshot = LibrarySnapshot {
            total_items: 3,
            library_folders: vec![LibraryFolderSnapshot {
                id: 1,
                path: "/home/me/Photos".into(),
                name: "Photos".into(),
                item_count: 3,
                scan: ScanSnapshot::Scanning { files_found: 2 },
                folders: vec![FolderSnapshot {
                    id: 7,
                    rel_path: "2019/Lisbon".into(),
                    item_count: 3,
                    date_ms: Some(1_552_399_509_000),
                }],
            }],
        };

        let json = serde_json::to_value(snapshot).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "totalItems": 3,
                "libraryFolders": [{
                    "id": 1,
                    "path": "/home/me/Photos",
                    "name": "Photos",
                    "itemCount": 3,
                    "scan": { "state": "scanning", "filesFound": 2 },
                    "folders": [{
                        "id": 7,
                        "relPath": "2019/Lisbon",
                        "itemCount": 3,
                        "dateMs": 1_552_399_509_000i64,
                    }],
                }],
            })
        );
        assert_eq!(
            serde_json::to_value(ScanSnapshot::Failed {
                message: "gone".into()
            })
            .unwrap(),
            serde_json::json!({ "state": "failed", "message": "gone" })
        );
        assert_eq!(
            serde_json::to_value(ScanSnapshot::Done).unwrap(),
            serde_json::json!({ "state": "done" })
        );
    }
}
