//! The library: the folders the user added, and the scans that fill the
//! index from them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[path = "watch.rs"]
mod watch;

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::index::Index;
use crate::pace::Pace;
use crate::scanner::{self, ListedFolder, ScannedFolder};
use crate::{Error, Result};

/// Scan results are saved in batches of about this many files.
const BATCH_FILES: usize = 2_000;
/// While scanning, the window is told about new results at most this often.
const NOTIFY_INTERVAL: Duration = Duration::from_millis(250);

/// Called, from any thread, whenever what `Library::snapshot` returns has
/// changed.
pub type ChangeListener = Arc<dyn Fn() + Send + Sync>;

/// One batch of photos or videos a check found that the index did not
/// already have. The window shows one toast for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewPhotos {
    /// The newest file in the batch, by the time it was last modified.
    pub id: u32,
    pub name: String,
    /// The folder's own name when every file is in that one folder, or
    /// "Recents" when the batch spans more than one folder.
    pub label: String,
    /// The same for every file when `label` is a folder. Empty for Recents,
    /// so a later batch can be told apart.
    pub folder_key: String,
    /// The folder the newest file is in.
    pub folder_id: i64,
    /// How many new files this check found, including the newest.
    pub count: u32,
}

/// Called, from any thread, when a check finds new photos or videos.
pub type NewPhotosListener = Arc<dyn Fn(NewPhotos) + Send + Sync>;

struct ArrivalSink {
    listener: Option<NewPhotosListener>,
    /// Kept until the window is listening. A check can finish as the app opens.
    queued: Vec<NewPhotos>,
}

pub struct Library {
    pub(crate) index: Index,
    on_change: ChangeListener,
    /// The scan of each library folder that is running or has finished since
    /// the app started.
    scans: Mutex<HashMap<i64, Arc<Scan>>>,
    scan_finished: Condvar,
    /// Folders inside an added folder that the scan does not enter, by the
    /// added folder's id. Kept beside the index so a running scan can see a
    /// change without a query for every folder it lists.
    exclusions: Mutex<HashMap<i64, Vec<String>>>,
    /// Bumped whenever those folders change, so a scan that started before
    /// the change does not finish by deleting what was just included.
    inclusion_epoch: AtomicU64,
    /// Tells the live-watching thread which folders to follow.
    watch_tx: Mutex<Option<Sender<watch::Command>>>,
    /// How many times a notice was followed by a check of just the folders
    /// it named. The full scan at the start does not count.
    partial_checks: AtomicU64,
    /// New photos for the toast at the bottom of the window.
    arrivals: Mutex<ArrivalSink>,
    /// How hard scans, thumbnails, and reading details may work.
    pace: Arc<Pace>,
}

/// What a live check found.
pub(super) enum Checked {
    /// A full scan of this folder is already running.
    Busy,
    /// The named folders were checked. `again` still had a file being written.
    Done { again: Vec<String> },
}

impl Drop for Library {
    fn drop(&mut self) {
        if let Some(sender) = self.watch_tx.lock().unwrap().take() {
            let _ = sender.send(watch::Command::Shutdown);
        }
    }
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
    /// Watched folders are checked again every time Lightfolder starts.
    /// A folder set to scan once is checked only when it is added or when
    /// asked.
    pub watch: bool,
    /// The folder could not be listed. Nothing was removed.
    pub offline: bool,
    /// "live" while the app is open, or "timed" (every 15 minutes) on a
    /// network share. The window uses this only when the folder is watched.
    pub pace: String,
    /// A star or a hide could not be written into the folder, so it lives
    /// in the index only.
    pub marks_in_index_only: bool,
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
    /// The folder is hidden, and so is everything inside it.
    pub hidden: bool,
    /// The date the folder is listed under in the "By date" list, as
    /// wall-clock milliseconds: the date of its newest photo or video.
    /// Dates in the future, from a camera whose clock was set wrong, are
    /// passed over (see `FolderDate`).
    pub date_ms: Option<i64>,
    /// The newest modified time of a file in this folder, in nanoseconds,
    /// as the index already has it. Nothing is opened to find it. The
    /// window remembers this, with the count, and bolds the folder when
    /// either has changed since the folder was last opened. 0 when the
    /// folder has no files.
    pub modified_ns: i64,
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

/// A file on a disk in this computer can go to the Recycle Bin or Trash.
/// A network share usually has neither, and deleting there would be permanent.
pub(crate) fn drive_keeps_a_bin(path: &Path) -> bool {
    !watch::is_network(path)
}

fn rename_ask(
    folder_id: Option<i64>,
    library_folder_id: Option<i64>,
    rel_path: Option<&str>,
) -> crate::folder_rename::FolderAsk {
    crate::folder_rename::FolderAsk {
        folder_id,
        library_folder_id,
        rel_path: rel_path.map(str::to_owned),
    }
}

fn rename_checks(disk: &dyn crate::disk::Disk, scanning: bool) -> crate::folder_rename::Checks<'_> {
    crate::folder_rename::Checks {
        disk,
        removable: &watch::is_removable,
        rules: crate::folder_rename::rules_here(),
        scanning,
    }
}

fn rename_stopped(sentence: &str) -> crate::folder_rename::FolderRenameDone {
    crate::folder_rename::FolderRenameDone {
        sentence: sentence.to_owned(),
        renamed: false,
        library_folder_id: None,
        old_rel: String::new(),
        new_rel: String::new(),
    }
}

fn folder_ask(
    folder_id: Option<i64>,
    library_folder_id: Option<i64>,
    rel_path: Option<&str>,
) -> crate::delete::FolderAsk {
    crate::delete::FolderAsk {
        folder_id,
        library_folder_id,
        rel_path: rel_path.map(str::to_owned),
    }
}

impl Library {
    /// Opens the index at `index_path` and carries on with any first scan
    /// that was cut short the last time the app ran.
    pub fn open(index_path: &Path, on_change: ChangeListener) -> Result<Arc<Library>> {
        let (watch_tx, watch_rx) = mpsc::channel();
        let index = Index::open(index_path)?;
        let exclusions = load_exclusions(&index)?;
        let library = Arc::new(Library {
            index,
            on_change,
            scans: Mutex::new(HashMap::new()),
            scan_finished: Condvar::new(),
            exclusions: Mutex::new(exclusions),
            inclusion_epoch: AtomicU64::new(0),
            watch_tx: Mutex::new(Some(watch_tx.clone())),
            partial_checks: AtomicU64::new(0),
            arrivals: Mutex::new(ArrivalSink {
                listener: None,
                queued: Vec::new(),
            }),
            pace: Pace::gentle(),
        });

        // Before any scan starts, so a folder continued from last time
        // already uses the allowance the window left.
        if let Ok(saved) = library.settings() {
            library.pace.apply_saved(&saved);
        }

        // A folder that never finished its first scan is always continued.
        // A watched folder is checked again at every start. Scan once is left
        // until asked. A folder that cannot be listed is marked offline by
        // the check, and nothing is removed from it.
        let unfinished: Vec<(i64, String)> = library.index.read(|connection| {
            connection
                .prepare(
                    "SELECT id, path FROM library_folders
                     WHERE last_full_check_ms IS NULL OR watch = 1",
                )?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })?;
        let watched: Vec<(i64, String)> = library.index.read(|connection| {
            connection
                .prepare("SELECT id, path FROM library_folders WHERE watch = 1")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })?;
        let mut scans = library.scans.lock().unwrap();
        for (id, path) in unfinished {
            library.start_scan(&mut scans, id, PathBuf::from(path));
        }
        drop(scans);

        // Watching starts before the catch-up check, so a change made while
        // that check runs is not missed. Notices wait until the check ends.
        watch::spawn(Arc::downgrade(&library), watch_rx);
        for (id, path) in watched {
            library.arm_watch(id, PathBuf::from(path));
        }

        Ok(library)
    }

    /// The allowance scans, thumbnails, and reading details share.
    pub fn pace(&self) -> Arc<Pace> {
        Arc::clone(&self.pace)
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
        let forgotten = swallowed.clone();
        for id in &swallowed {
            if let Some(scan) = scans.remove(id) {
                scan.cancel.store(true, Ordering::Relaxed);
            }
            self.exclusions.lock().unwrap().remove(id);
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

        self.start_scan(&mut scans, id, folder.clone());
        drop(scans);
        for id in forgotten {
            self.disarm_watch(id);
        }
        self.arm_watch(id, folder);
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
        self.disarm_watch(library_folder_id);
        if removed == 0 {
            return Err(Error::UnknownLibraryFolder(library_folder_id));
        }
        self.exclusions.lock().unwrap().remove(&library_folder_id);
        (self.on_change)();
        Ok(())
    }

    /// Everything the window shows about the library right now.
    pub fn snapshot(&self) -> Result<LibrarySnapshot> {
        type FolderRow = (i64, i64, String, i64, i64);
        type LibraryRow = (i64, String, i64, i64);
        type Rows = (
            Vec<LibraryRow>,
            Vec<FolderRow>,
            HashMap<i64, FolderDate>,
            HashMap<i64, i64>,
            HashSet<i64>,
        );
        let latest_believed = latest_believable_date();
        let (library_rows, folder_rows, dates, newest_modified, unwritten): Rows =
            self.index.read(|connection| {
                let library_rows = connection
                    .prepare(
                        "SELECT id, path, watch, offline FROM library_folders
                     ORDER BY path COLLATE NOCASE",
                    )?
                    .query_map([], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                let folder_rows = connection
                    .prepare(
                        "SELECT library_folder_id, id, rel_path, item_count, hidden FROM folders
                         WHERE item_count > 0 ORDER BY rel_path COLLATE NOCASE",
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
                    .collect::<rusqlite::Result<_>>()?;
                // Every item's date, and the newest modified time in its
                // folder. Three numbers per item, so this stays quick for a
                // large library. The modified time is already in the index;
                // the file is not opened.
                let mut dates: HashMap<i64, FolderDate> = HashMap::new();
                let mut newest_modified: HashMap<i64, i64> = HashMap::new();
                let mut find = connection.prepare(&format!(
                    "SELECT folder_id, {}, modified_ns FROM items",
                    crate::views::item_date_sql()
                ))?;
                let mut rows = find.query([])?;
                while let Some(row) = rows.next()? {
                    let folder_id: i64 = row.get(0)?;
                    dates
                        .entry(folder_id)
                        .or_default()
                        .add(row.get(1)?, latest_believed);
                    let modified_ns: i64 = row.get(2)?;
                    newest_modified
                        .entry(folder_id)
                        .and_modify(|newest| *newest = (*newest).max(modified_ns))
                        .or_insert(modified_ns);
                }
                let mut unwritten = HashSet::new();
                let mut find = connection.prepare(
                    "SELECT DISTINCT library_folder_id FROM folders WHERE marks_unwritten = 1",
                )?;
                let mut rows = find.query([])?;
                while let Some(row) = rows.next()? {
                    unwritten.insert(row.get::<_, i64>(0)?);
                }
                Ok((library_rows, folder_rows, dates, newest_modified, unwritten))
            })?;

        let mut folders_by_library: HashMap<i64, Vec<FolderSnapshot>> = HashMap::new();
        for (library_folder_id, id, rel_path, item_count, hidden) in folder_rows {
            folders_by_library
                .entry(library_folder_id)
                .or_default()
                .push(FolderSnapshot {
                    id,
                    rel_path,
                    item_count: item_count.max(0) as u64,
                    hidden: hidden != 0,
                    date_ms: dates.get(&id).and_then(FolderDate::date),
                    modified_ns: newest_modified.get(&id).copied().unwrap_or(0),
                });
        }

        let scans = self.scans.lock().unwrap();
        let library_folders: Vec<_> = library_rows
            .into_iter()
            .map(|(id, path, watch, offline)| {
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
                    path: path.clone(),
                    item_count: folders.iter().map(|folder| folder.item_count).sum(),
                    watch: watch != 0,
                    offline: offline != 0,
                    pace: watch::pace_for(Path::new(&path)).to_owned(),
                    marks_in_index_only: unwritten.contains(&id),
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

    /// Lists a library folder again, as the catch-up check does.
    #[cfg(test)]
    pub(crate) fn rescan_for_tests(self: &Arc<Self>, library_folder_id: i64) {
        self.rescan(library_folder_id).unwrap();
    }

    /// Scan once or watch always. Watched folders are checked at every start.
    pub fn set_watch(&self, library_folder_id: i64, watch: bool) -> Result<()> {
        let changed = self.index.write(move |transaction| {
            transaction.execute(
                "UPDATE library_folders SET watch = ?1 WHERE id = ?2",
                params![i64::from(watch), library_folder_id],
            )
        })?;
        if changed == 0 {
            return Err(Error::UnknownLibraryFolder(library_folder_id));
        }
        if watch {
            if let Ok(path) = self.folder_path(library_folder_id) {
                self.arm_watch(library_folder_id, PathBuf::from(path));
            }
        } else {
            self.disarm_watch(library_folder_id);
        }
        (self.on_change)();
        Ok(())
    }

    /// Stops watching a folder, and waits until that has happened. A file
    /// removed afterwards stays in the index until a scan is asked for.
    /// The wait gives up after a few seconds so a stuck watcher cannot hold
    /// the caller.
    fn disarm_watch(&self, id: i64) {
        let (ack, done) = mpsc::channel();
        let sent = self
            .watch_tx
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|sender| sender.send(watch::Command::Unwatch { id, ack }).is_ok());
        if sent {
            let _ = done.recv_timeout(Duration::from_secs(5));
        }
    }

    /// Asks for the folder to be watched, and waits until that has happened.
    /// A file saved in the moment after a folder is added is then noticed.
    /// The wait gives up after a few seconds so a stuck watcher cannot hold
    /// the window.
    fn arm_watch(&self, id: i64, path: PathBuf) {
        let (ack, done) = mpsc::channel();
        let sent = self
            .watch_tx
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|sender| sender.send(watch::Command::Watch { id, path, ack }).is_ok());
        if sent {
            let _ = done.recv_timeout(Duration::from_secs(5));
        }
    }

    /// Stops the watcher treating a rename as a removal and an addition.
    /// Waits until the watcher has paused. A missing watcher has nothing
    /// to pause, which is fine.
    fn hold_watch(&self, id: i64, old: &Path, new: &Path) -> bool {
        let (ack, done) = mpsc::channel();
        let old_path = old.to_path_buf();
        let new_path = new.to_path_buf();
        let sent = self
            .watch_tx
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|sender| {
                sender
                    .send(watch::Command::Hold {
                        id,
                        old_path,
                        new_path,
                        ack,
                    })
                    .is_ok()
            });
        if !sent {
            return true;
        }
        done.recv_timeout(Duration::from_secs(5)).is_ok()
    }

    /// Lets the watcher look again, at the added folder's path as it is now.
    fn release_watch(&self, id: i64) {
        let Ok(path) = self.folder_path(id) else {
            self.disarm_watch(id);
            return;
        };
        let (ack, done) = mpsc::channel();
        let sent = self
            .watch_tx
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|sender| {
                sender
                    .send(watch::Command::Release {
                        id,
                        path: PathBuf::from(path),
                        ack,
                    })
                    .is_ok()
            });
        if sent {
            let _ = done.recv_timeout(Duration::from_secs(5));
        }
    }

    /// The window calls this once, as it opens. Anything a check already
    /// found is handed over then, so a photo added while the app was closed
    /// is not missed.
    pub fn set_new_photos_listener(&self, listener: NewPhotosListener) {
        let queued = {
            let mut sink = self.arrivals.lock().unwrap();
            sink.listener = Some(Arc::clone(&listener));
            std::mem::take(&mut sink.queued)
        };
        for found in queued {
            listener(found);
        }
    }

    fn announce_new(&self, found: NewPhotos) {
        let mut sink = self.arrivals.lock().unwrap();
        if let Some(listener) = sink.listener.clone() {
            drop(sink);
            listener(found);
        } else if sink.queued.len() < 8 {
            sink.queued.push(found);
        }
    }

    /// Whether this folder has finished a full check before. The first one,
    /// when the folder is added, is the library being filled in, not new
    /// photos arriving.
    fn had_full_check(&self, library_folder_id: i64) -> bool {
        self.index
            .read(|connection| {
                connection.query_row(
                    "SELECT last_full_check_ms IS NOT NULL FROM library_folders WHERE id = ?1",
                    [library_folder_id],
                    |row| row.get(0),
                )
            })
            .unwrap_or(false)
    }

    /// The highest item number in this folder, before a check writes.
    /// A file the check inserts is above it. A rename keeps its old number.
    fn max_item_id(&self, library_folder_id: i64) -> i64 {
        self.index
            .read(|connection| {
                connection.query_row(
                    "SELECT COALESCE(MAX(items.id), 0)
                     FROM items
                     JOIN folders ON folders.id = items.folder_id
                     WHERE folders.library_folder_id = ?1",
                    [library_folder_id],
                    |row| row.get(0),
                )
            })
            .unwrap_or(0)
    }

    /// Files this check inserted that are still there after renames and
    /// moves have been joined back to their old rows. Nothing is opened.
    fn note_new(&self, library_folder_id: i64, before_id: i64, scope: Option<&HashSet<String>>) {
        if let Ok(Some(found)) = self.collect_new(library_folder_id, before_id, scope) {
            self.announce_new(found);
        }
    }

    fn collect_new(
        &self,
        library_folder_id: i64,
        before_id: i64,
        scope: Option<&HashSet<String>>,
    ) -> Result<Option<NewPhotos>> {
        self.index.read(|connection| {
            let root: String = connection.query_row(
                "SELECT path FROM library_folders WHERE id = ?1",
                [library_folder_id],
                |row| row.get(0),
            )?;
            let root_name = display_name(&root);
            let mut query = connection.prepare(
                "SELECT items.id, items.name, items.modified_ns, folders.rel_path, folders.id
                 FROM items
                 JOIN folders ON folders.id = items.folder_id
                 WHERE folders.library_folder_id = ?1 AND items.id > ?2",
            )?;
            let mut rows = query.query(params![library_folder_id, before_id])?;
            let mut count = 0u32;
            let mut mixed = false;
            let mut only_rel: Option<String> = None;
            let mut latest: Option<(i64, String, i64, String, i64)> = None;
            while let Some(row) = rows.next()? {
                let rel_path: String = row.get(3)?;
                if scope.is_some_and(|scope| !scope.contains(&rel_path)) {
                    continue;
                }
                count = count.saturating_add(1);
                match &only_rel {
                    Some(only) if only != &rel_path => mixed = true,
                    None => only_rel = Some(rel_path.clone()),
                    _ => {}
                }
                let id: i64 = row.get(0)?;
                let modified_ns: i64 = row.get(2)?;
                let take = latest.as_ref().is_none_or(|(_, _, newest, _, newest_id)| {
                    modified_ns > *newest || (modified_ns == *newest && id > *newest_id)
                });
                if take {
                    latest = Some((id, row.get(1)?, modified_ns, rel_path, row.get(4)?));
                }
            }
            let Some((id, name, _, rel_path, folder_id)) = latest else {
                return Ok(None);
            };
            let Some(id) = u32::try_from(id).ok() else {
                return Ok(None);
            };
            let (label, folder_key) = if mixed {
                ("Recents".to_owned(), String::new())
            } else if rel_path.is_empty() {
                (root_name, format!("{library_folder_id}/"))
            } else {
                (
                    display_name(&rel_path),
                    format!("{library_folder_id}/{rel_path}"),
                )
            };
            Ok(Some(NewPhotos {
                id,
                name,
                label,
                folder_key,
                folder_id,
                count,
            }))
        })
    }

    fn folder_path(&self, library_folder_id: i64) -> Result<String> {
        match self.index.read(|connection| {
            connection.query_row(
                "SELECT path FROM library_folders WHERE id = ?1",
                [library_folder_id],
                |row| row.get(0),
            )
        }) {
            Ok(path) => Ok(path),
            Err(Error::Index(rusqlite::Error::QueryReturnedNoRows)) => {
                Err(Error::UnknownLibraryFolder(library_folder_id))
            }
            Err(error) => Err(error),
        }
    }

    fn scan_is_running(&self, library_folder_id: i64) -> bool {
        self.scans
            .lock()
            .unwrap()
            .get(&library_folder_id)
            .is_some_and(|scan| matches!(*scan.outcome.lock().unwrap(), ScanOutcome::Running))
    }

    /// Starts a full check when one is not already running.
    /// A running check is left to finish; the caller tries again.
    pub(super) fn rescan_when_idle(self: &Arc<Self>, library_folder_id: i64) -> bool {
        if self.scan_is_running(library_folder_id) {
            return false;
        }
        self.rescan(library_folder_id).is_ok()
    }

    /// The watched folder is not on disk. Nothing is removed.
    pub(super) fn mark_root_offline(&self, library_folder_id: i64) {
        if self.mark_offline(library_folder_id).is_ok() {
            (self.on_change)();
        }
    }

    /// Lists the named folders, and only those, and brings the index into line.
    /// A file still being written is named in `again` so it is checked once more.
    pub(super) fn check_changed(
        self: &Arc<Self>,
        library_folder_id: i64,
        paths: &[String],
    ) -> Checked {
        if self.scan_is_running(library_folder_id) {
            return Checked::Busy;
        }
        let watched: Option<(String, i64)> = self
            .index
            .read(|connection| {
                connection
                    .query_row(
                        "SELECT path, watch FROM library_folders WHERE id = ?1",
                        [library_folder_id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
            })
            .ok()
            .flatten();
        let Some((root, watch)) = watched else {
            return Checked::Done { again: Vec::new() };
        };
        if watch == 0 {
            return Checked::Done { again: Vec::new() };
        }
        let root = PathBuf::from(root);
        if !root.is_dir() {
            self.mark_root_offline(library_folder_id);
            return Checked::Done { again: Vec::new() };
        }
        let _ = self.index.write(move |transaction| {
            transaction.execute(
                "UPDATE library_folders SET offline = 0 WHERE id = ?1",
                [library_folder_id],
            )?;
            Ok(())
        });

        let known = self.known_rel_paths(library_folder_id);
        let exclusions = self.exclusions_for(library_folder_id);
        let mut scope: HashSet<String> = paths.iter().cloned().collect();
        let mut queue: Vec<String> = paths.to_vec();
        let mut listed: Vec<ListedFolder> = Vec::new();
        let mut failed: Vec<String> = Vec::new();
        let mut seen: Vec<SeenFolder> = Vec::new();
        let mut batch: Vec<ScannedFolder> = Vec::new();
        let mut again: Vec<String> = Vec::new();
        let now_ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos() as i64);

        while let Some(rel) = queue.pop() {
            if exclusion_covers(&rel, &exclusions) {
                continue;
            }
            let abs = scanner::absolute(&root, &rel);
            if !abs.exists() {
                continue;
            }
            match crate::listing::list_folder(&abs) {
                Ok(listing) => {
                    listed.push(ListedFolder {
                        rel_path: rel.clone(),
                        file_id: None,
                    });
                    for file in &listing.files {
                        if file.modified_ns <= now_ns && now_ns - file.modified_ns < 2_000_000_000 {
                            again.push(rel.clone());
                        }
                    }
                    if !listing.files.is_empty() {
                        batch.push(ScannedFolder {
                            rel_path: rel.clone(),
                            file_id: None,
                            files: listing.files.clone(),
                        });
                    }
                    seen.push(SeenFolder {
                        rel_path: rel.clone(),
                        files: listing
                            .files
                            .iter()
                            .map(|file| SeenFile {
                                name: file.name.clone(),
                                size: file.size as i64,
                                modified_ns: file.modified_ns,
                                file_id: file.file_id.map(|id| id as i64),
                            })
                            .collect(),
                    });
                    for child in listing.subfolders {
                        let child_rel = if rel.is_empty() {
                            child.name
                        } else {
                            format!("{rel}/{}", child.name)
                        };
                        if exclusion_covers(&child_rel, &exclusions) {
                            continue;
                        }
                        listed.push(ListedFolder {
                            rel_path: child_rel.clone(),
                            file_id: child.file_id,
                        });
                        if !known.contains(&child_rel) && scope.insert(child_rel.clone()) {
                            queue.push(child_rel);
                        }
                    }
                }
                Err(_) => failed.push(rel),
            }
        }

        // Taken before anything is written, so a rename — which keeps its
        // old number — is not reported as a new photo.
        let report_new = self.had_full_check(library_folder_id);
        let before_id = self.max_item_id(library_folder_id);
        if self.save_batch(library_folder_id, batch).is_err() {
            return Checked::Done { again: Vec::new() };
        }
        let listed_for_write = listed.clone();
        let failed_for_write = failed.clone();
        let seen_for_write = seen.clone();
        let scope_for_write = scope.clone();
        if self
            .index
            .write(move |transaction| {
                apply_reconcile(
                    transaction,
                    library_folder_id,
                    &listed_for_write,
                    &failed_for_write,
                    &seen_for_write,
                    Some(&scope_for_write),
                )
            })
            .is_err()
        {
            return Checked::Done { again: Vec::new() };
        }
        if report_new {
            self.note_new(library_folder_id, before_id, Some(&scope));
        }
        again.sort();
        again.dedup();
        self.partial_checks.fetch_add(1, Ordering::Relaxed);
        (self.on_change)();
        Checked::Done { again }
    }

    fn known_rel_paths(&self, library_folder_id: i64) -> HashSet<String> {
        self.index
            .read(|connection| {
                let mut query = connection
                    .prepare("SELECT rel_path FROM folders WHERE library_folder_id = ?1")?;
                let rows = query
                    .query_map([library_folder_id], |row| row.get(0))?
                    .collect::<rusqlite::Result<HashSet<_>>>()?;
                Ok(rows)
            })
            .unwrap_or_default()
    }

    /// Stars or unstars the given items. The photo or video is not changed.
    /// The folder's `.lightfolder.ini` is rewritten so the mark survives.
    pub fn set_starred(&self, ids: &[u32], starred: bool) -> Result<()> {
        self.set_item_mark("starred", ids, starred)
    }

    /// Hides or shows the given items. The photo or video is not changed.
    pub fn set_hidden(&self, ids: &[u32], hidden: bool) -> Result<()> {
        self.set_item_mark("hidden", ids, hidden)
    }

    fn set_item_mark(&self, column: &str, ids: &[u32], on: bool) -> Result<()> {
        let stored: Vec<i64> = ids.iter().map(|id| i64::from(*id)).collect();
        let column = column.to_owned();
        let writing = stored.clone();
        self.index.write(move |transaction| {
            let sql = format!("UPDATE items SET {column} = ?1 WHERE id = ?2");
            for id in writing {
                transaction.execute(&sql, params![i64::from(on), id])?;
            }
            Ok(())
        })?;
        self.rewrite_folders_of_items(&stored)?;
        (self.on_change)();
        Ok(())
    }

    /// Where a folder sits on disk, or `None` when that folder is no longer
    /// in the index. The folder is not opened, and nothing inside it is read.
    pub fn folder_directory(&self, folder_id: i64) -> Result<Option<PathBuf>> {
        self.folder_directory_of(Some(folder_id), None, None)
    }

    /// The same, for a folder that only holds other folders and so has no
    /// number of its own. `rel_path` is the path below the added folder.
    pub fn folder_directory_of(
        &self,
        folder_id: Option<i64>,
        library_folder_id: Option<i64>,
        rel_path: Option<&str>,
    ) -> Result<Option<PathBuf>> {
        crate::delete::folder_path(
            &self.index,
            &crate::delete::FolderAsk {
                folder_id,
                library_folder_id,
                rel_path: rel_path.map(str::to_owned),
            },
        )
    }

    /// Hides or shows a folder and everything inside it. Nothing inside a
    /// photo or video is changed.
    pub fn set_folder_hidden(&self, folder_id: i64, hidden: bool) -> Result<()> {
        self.index.write(move |transaction| {
            transaction.execute(
                "UPDATE folders SET hidden = ?1 WHERE id = ?2",
                params![i64::from(hidden), folder_id],
            )?;
            Ok(())
        })?;
        self.rewrite_folder_file(folder_id)?;
        (self.on_change)();
        Ok(())
    }

    fn rewrite_folders_of_items(&self, ids: &[i64]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let ids = ids.to_vec();
        let folder_ids: Vec<i64> = self.index.read(|connection| {
            let mut folder_ids = Vec::new();
            let mut find =
                connection.prepare_cached("SELECT folder_id FROM items WHERE id = ?1")?;
            for id in ids {
                if let Some(folder_id) = find.query_row([id], |row| row.get(0)).optional()?
                    && !folder_ids.contains(&folder_id)
                {
                    folder_ids.push(folder_id);
                }
            }
            Ok(folder_ids)
        })?;
        for folder_id in folder_ids {
            self.rewrite_folder_file(folder_id)?;
        }
        Ok(())
    }

    /// Rewrites one folder's file from the index. A folder that is not a
    /// directory, or that cannot be written, keeps its marks in the index
    /// and is reported as such. No photo or video is opened.
    fn rewrite_folder_file(&self, folder_id: i64) -> Result<()> {
        let found: Option<(String, String, bool)> = self.index.read(|connection| {
            connection
                .query_row(
                    "SELECT library_folders.path, folders.rel_path, folders.hidden
                     FROM folders JOIN library_folders
                       ON library_folders.id = folders.library_folder_id
                     WHERE folders.id = ?1",
                    [folder_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? != 0)),
                )
                .optional()
        })?;
        let Some((root, rel_path, folder_hidden)) = found else {
            return Ok(());
        };
        struct MarksInIndex {
            files: Vec<(String, bool, bool)>,
            turns: Vec<(String, u8)>,
        }
        let listed = self.index.read(|connection| {
            let mut find = connection.prepare(
                "SELECT name, starred, hidden, orientation, orientation_kept FROM items
                     WHERE folder_id = ?1 AND (starred = 1 OR hidden = 1 OR orientation_kept = 1)
                     ORDER BY name COLLATE NOCASE",
            )?;
            let mut files = Vec::new();
            let mut turns = Vec::new();
            let mut rows = find.query([folder_id])?;
            while let Some(row) = rows.next()? {
                let name: String = row.get(0)?;
                let starred = row.get::<_, i64>(1)? != 0;
                let hidden = row.get::<_, i64>(2)? != 0;
                if starred || hidden {
                    files.push((name.clone(), starred, hidden));
                }
                if row.get::<_, i64>(4)? != 0
                    && let Some(turn) = row.get::<_, Option<i64>>(3)?
                    && (1..=8).contains(&turn)
                {
                    turns.push((name, turn as u8));
                }
            }
            Ok(MarksInIndex { files, turns })
        })?;
        let directory = crate::marks::directory_of(Path::new(&root), &rel_path);
        let marks = crate::marks::FolderMarks {
            hidden: folder_hidden,
            files: listed.files,
            turns: listed.turns,
        };
        let unwritten = if directory.is_dir() {
            i64::from(crate::marks::write_marks(&directory, &marks).is_err())
        } else {
            1
        };
        self.index.write(move |transaction| {
            transaction.execute(
                "UPDATE folders SET marks_unwritten = ?1 WHERE id = ?2",
                params![unwritten, folder_id],
            )?;
            Ok(())
        })
    }

    /// The sentence for a move, split, or merge, before anything changes.
    pub fn preview_move(&self, ask: &crate::moves::Ask) -> Result<crate::moves::MovePreview> {
        crate::moves::preview(&self.index, ask)
    }

    /// Moves the files, then tells the window the library changed.
    /// A star or a hide in `.lightfolder.ini` is rewritten for the folders
    /// the files left and the folders they arrived in.
    pub fn commit_move(&self, ask: &crate::moves::Ask) -> Result<crate::moves::MoveDone> {
        let mut folders = self.marked_folder_ids()?;
        folders.extend(self.folders_of_ask(ask)?);
        let done = crate::moves::commit(&self.index, ask)?;
        folders.extend(self.marked_folder_ids()?);
        folders.extend(self.folders_of_ask(ask)?);
        self.rewrite_these(&folders)?;
        (self.on_change)();
        Ok(done)
    }

    /// The sentence for renaming one file, before anything changes.
    pub fn preview_rename(&self, id: i64, name: &str) -> Result<crate::moves::MovePreview> {
        crate::moves::preview_rename(&self.index, id, name)
    }

    /// Renames one file, then tells the window the library changed.
    /// A star in `.lightfolder.ini` is rewritten for that file's folder.
    pub fn commit_rename(&self, id: i64, name: &str) -> Result<crate::moves::MoveDone> {
        let mut folders = self.marked_folder_ids()?;
        folders.extend(self.folders_of_items(&[id])?);
        let done = crate::moves::commit_rename(&self.index, id, name)?;
        folders.extend(self.marked_folder_ids()?);
        folders.extend(self.folders_of_items(&[id])?);
        self.rewrite_these(&folders)?;
        if done.moved > 0 {
            (self.on_change)();
        }
        Ok(done)
    }

    /// The sentence for renaming one folder, before anything changes.
    /// The folder is not opened, so an online-only folder is not downloaded.
    pub fn preview_rename_folder(
        &self,
        folder_id: Option<i64>,
        library_folder_id: Option<i64>,
        rel_path: Option<&str>,
        name: &str,
    ) -> Result<crate::folder_rename::FolderRenamePreview> {
        let scanning = self.folder_rename_is_scanning(folder_id, library_folder_id)?;
        let disk = crate::disk::RealDisk;
        crate::folder_rename::preview(
            &self.index,
            &rename_ask(folder_id, library_folder_id, rel_path),
            name,
            &rename_checks(&disk, scanning),
        )
    }

    /// Renames one folder in its parent, then points the index at the new
    /// name. Photos keep their numbers, so stars, hidden marks, and
    /// thumbnails stay. The watcher is held across the rename so it is not
    /// seen as a removal and an addition.
    pub fn commit_rename_folder(
        &self,
        folder_id: Option<i64>,
        library_folder_id: Option<i64>,
        rel_path: Option<&str>,
        name: &str,
    ) -> Result<crate::folder_rename::FolderRenameDone> {
        let scanning = self.folder_rename_is_scanning(folder_id, library_folder_id)?;
        let disk = crate::disk::RealDisk;
        let checks = rename_checks(&disk, scanning);
        let plan = crate::folder_rename::plan(
            &self.index,
            &rename_ask(folder_id, library_folder_id, rel_path),
            name,
            &checks,
        )?;
        if let Some(reason) = &plan.blocked {
            return Ok(rename_stopped(reason));
        }
        let ids = self.library_ids_for_rename(&plan)?;
        for id in &ids {
            if self.scan_is_running(*id) {
                return Ok(rename_stopped(
                    "This folder is being scanned, so it was not renamed.",
                ));
            }
        }
        let mut held = Vec::new();
        for id in &ids {
            if !self.hold_watch(*id, &plan.old_abs, &plan.new_abs) {
                for id in &held {
                    self.release_watch(*id);
                }
                return Ok(rename_stopped(
                    "This folder is being checked, so it was not renamed.",
                ));
            }
            held.push(*id);
        }
        let done = crate::folder_rename::commit_planned(&self.index, &plan, &checks, |_| {});
        if done.renamed
            && let Some(id) = done.library_folder_id
        {
            let _ = self.refresh_exclusions(id);
        }
        for id in &held {
            self.release_watch(*id);
        }
        if done.renamed {
            (self.on_change)();
        }
        Ok(done)
    }

    fn folder_rename_is_scanning(
        &self,
        folder_id: Option<i64>,
        library_folder_id: Option<i64>,
    ) -> Result<bool> {
        let library_id = if let Some(id) = library_folder_id {
            Some(id)
        } else if let Some(folder_id) = folder_id {
            self.index.read(move |connection| {
                connection
                    .query_row(
                        "SELECT library_folder_id FROM folders WHERE id = ?1",
                        [folder_id],
                        |row| row.get(0),
                    )
                    .optional()
            })?
        } else {
            None
        };
        Ok(library_id.is_some_and(|id| self.scan_is_running(id)))
    }

    fn library_ids_for_rename(&self, plan: &crate::folder_rename::Plan) -> Result<Vec<i64>> {
        let old_abs = plan.old_abs.clone();
        let mut ids = vec![plan.library_folder_id];
        let extra: Vec<(i64, String)> = self.index.read(|connection| {
            let mut query = connection.prepare("SELECT id, path FROM library_folders")?;
            let rows = query
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })?;
        for (id, path) in extra {
            if Path::new(&path).starts_with(&old_abs) {
                ids.push(id);
            }
        }
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }

    fn refresh_exclusions(&self, library_folder_id: i64) -> Result<()> {
        let paths = self.index.read(move |connection| {
            let mut query = connection
                .prepare("SELECT rel_path FROM folder_exclusions WHERE library_folder_id = ?1")?;
            let rows = query
                .query_map([library_folder_id], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?;
            Ok(rows)
        })?;
        self.exclusions
            .lock()
            .unwrap()
            .insert(library_folder_id, paths);
        Ok(())
    }

    /// The sentence for deleting files, before anything changes.
    pub fn preview_delete(&self, ids: &[i64]) -> Result<crate::delete::DeletePreview> {
        crate::delete::preview(&self.index, ids)
    }

    /// Finds identical files in one folder, or in the whole library when
    /// `folder_id` is `None`. Nothing is removed.
    pub fn find_duplicates(
        &self,
        folder_id: Option<i64>,
        disk: &dyn crate::disk::Disk,
        cancel: &std::sync::atomic::AtomicBool,
        on_progress: impl FnMut(u32, u32, &str),
    ) -> Result<crate::duplicates::DuplicateReport> {
        crate::duplicates::find(&self.index, folder_id, disk, cancel, on_progress)
    }

    /// The sentence for deleting one folder from disk, before anything changes.
    /// An online-only file is not opened.
    pub fn preview_delete_folder(
        &self,
        folder_id: Option<i64>,
        library_folder_id: Option<i64>,
        rel_path: Option<&str>,
    ) -> Result<crate::delete::FolderDeletePreview> {
        crate::delete::preview_folder(
            &self.index,
            &folder_ask(folder_id, library_folder_id, rel_path),
            &drive_keeps_a_bin,
            &crate::disk::RealDisk,
        )
    }

    /// Sends one folder to the Recycle Bin or Trash, then drops it from the
    /// index. Nothing is removed for good. The added folder itself is also
    /// taken out of the library, because it is no longer on disk.
    pub fn commit_delete_folder(
        &self,
        folder_id: Option<i64>,
        library_folder_id: Option<i64>,
        rel_path: Option<&str>,
    ) -> Result<crate::delete::DeleteDone> {
        let commit = crate::delete::commit_folder(
            &self.index,
            &folder_ask(folder_id, library_folder_id, rel_path),
            &drive_keeps_a_bin,
            &crate::disk::RealDisk,
        )?;
        if let Some(id) = commit.take_library {
            if let Err(error) = self.remove_folder(id) {
                return Ok(crate::delete::DeleteDone {
                    deleted: commit.done.deleted,
                    skipped: commit.done.skipped,
                    sentence: format!(
                        "{} Lightfolder could not take it out of the library: {error}",
                        commit.done.sentence
                    ),
                    removed: commit.done.removed,
                });
            }
        } else if commit.changed {
            (self.on_change)();
        }
        Ok(commit.done)
    }

    /// Sends the files to the Recycle Bin or Trash, then drops them from the index.
    /// A star in `.lightfolder.ini` is rewritten for the folders they left.
    pub fn commit_delete(&self, ids: &[i64]) -> Result<crate::delete::DeleteDone> {
        let mut folders = self.marked_folder_ids()?;
        folders.extend(self.folders_of_items(ids)?);
        let done = crate::delete::commit(&self.index, ids)?;
        if done.deleted > 0 {
            folders.extend(self.marked_folder_ids()?);
            self.rewrite_these(&folders)?;
            (self.on_change)();
        }
        Ok(done)
    }

    /// The table for renaming several files. Nothing is changed.
    pub fn preview_batch(
        &self,
        ids: &[i64],
        pieces: &[crate::batch::NamePiece],
    ) -> Result<crate::batch::BatchPreview> {
        crate::batch::preview(&self.index, ids, pieces)
    }

    /// Renames the files the table described, then rewrites their folder files.
    pub fn commit_batch(
        &self,
        ids: &[i64],
        pieces: &[crate::batch::NamePiece],
    ) -> Result<crate::moves::MoveDone> {
        let mut folders = self.marked_folder_ids()?;
        folders.extend(self.folders_of_items(ids)?);
        let done = crate::batch::commit(&self.index, ids, pieces)?;
        if done.moved > 0 {
            folders.extend(self.marked_folder_ids()?);
            self.rewrite_these(&folders)?;
            (self.on_change)();
        }
        Ok(done)
    }

    /// What an export needs to know about these items.
    pub fn export_sources(&self, ids: &[i64]) -> Result<Vec<crate::export::Source>> {
        crate::export::sources(&self.index, ids)
    }

    /// The sentence for turning photos. Nothing is changed.
    pub fn preview_rotate(
        &self,
        ids: &[i64],
        turn: crate::rotate::Turn,
    ) -> Result<crate::rotate::RotatePreview> {
        crate::rotate::preview(&self.index, ids, turn)
    }

    /// Turns the photos, then rewrites the folder files that remember a turn.
    pub fn commit_rotate(
        &self,
        ids: &[i64],
        turn: crate::rotate::Turn,
    ) -> Result<crate::moves::MoveDone> {
        let mut folders = self.folders_of_items(ids)?;
        let done = crate::rotate::commit(&self.index, ids, turn)?;
        if done.moved > 0 {
            folders.extend(self.folders_of_items(ids)?);
            self.rewrite_these(&folders)?;
            (self.on_change)();
        }
        Ok(done)
    }

    /// Photos whose turn is remembered, so a thumbnail can be made again.
    pub fn remembered_turns(&self) -> Result<Vec<u32>> {
        self.index.read(|connection| {
            let mut query =
                connection.prepare("SELECT id FROM items WHERE orientation_kept = 1")?;
            let rows = query
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    /// Puts the latest move back, when there is one.
    pub fn undo_move(&self) -> Result<Option<crate::moves::MoveDone>> {
        let mut folders = self.marked_folder_ids()?;
        let done = crate::moves::undo(&self.index)?;
        if done.is_some() {
            folders.extend(self.marked_folder_ids()?);
            self.rewrite_these(&folders)?;
            (self.on_change)();
        }
        Ok(done)
    }

    /// Folders a move will read or write, so their folder files can be rewritten.
    fn folders_of_ask(&self, ask: &crate::moves::Ask) -> Result<Vec<i64>> {
        match ask {
            crate::moves::Ask::Items { ids, dest_folder } => {
                let mut folders = self.folders_of_items(ids)?;
                folders.push(*dest_folder);
                Ok(folders)
            }
            crate::moves::Ask::NewFolder { ids, .. } => self.folders_of_items(ids),
            crate::moves::Ask::Merge { source, dest } => Ok(vec![*source, *dest]),
        }
    }

    fn folders_of_items(&self, ids: &[i64]) -> Result<Vec<i64>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids = ids.to_vec();
        self.index.read(move |connection| {
            let mut query = connection.prepare("SELECT folder_id FROM items WHERE id = ?1")?;
            let mut folders = Vec::new();
            for id in ids {
                if let Some(folder_id) = query.query_row([id], |row| row.get(0)).optional()? {
                    folders.push(folder_id);
                }
            }
            Ok(folders)
        })
    }

    fn marked_folder_ids(&self) -> Result<Vec<i64>> {
        self.index.read(|connection| {
            let mut query = connection.prepare(
                "SELECT DISTINCT folder_id FROM items
                     WHERE starred = 1 OR hidden = 1 OR orientation_kept = 1",
            )?;
            let rows = query
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    fn rewrite_these(&self, folder_ids: &[i64]) -> Result<()> {
        let mut seen = Vec::new();
        for id in folder_ids {
            if seen.contains(id) {
                continue;
            }
            seen.push(*id);
            self.rewrite_folder_file(*id)?;
        }
        Ok(())
    }

    /// Lists this folder again now.
    pub fn rescan(self: &Arc<Self>, library_folder_id: i64) -> Result<()> {
        let path: String = match self.index.read(|connection| {
            connection.query_row(
                "SELECT path FROM library_folders WHERE id = ?1",
                [library_folder_id],
                |row| row.get(0),
            )
        }) {
            Ok(path) => path,
            Err(Error::Index(rusqlite::Error::QueryReturnedNoRows)) => {
                return Err(Error::UnknownLibraryFolder(library_folder_id));
            }
            Err(error) => return Err(error),
        };
        let mut scans = self.scans.lock().unwrap();
        let already = scans
            .get(&library_folder_id)
            .is_some_and(|scan| matches!(*scan.outcome.lock().unwrap(), ScanOutcome::Running));
        if !already {
            self.start_scan(&mut scans, library_folder_id, PathBuf::from(path));
        }
        drop(scans);
        (self.on_change)();
        Ok(())
    }

    /// The folders directly inside an added folder, or inside one of them.
    ///
    /// Only the names are read. No file is opened, so a file that is online
    /// only is not downloaded. A folder that was left out is still named, so
    /// it can be included again.
    pub fn list_child_folders(
        &self,
        library_folder_id: i64,
        rel_path: &str,
    ) -> Result<Vec<ChildFolder>> {
        if !rel_path.is_empty() && !valid_rel(rel_path) {
            return Err(Error::UnsupportedPath(rel_path.to_owned()));
        }
        let root = self.library_root(library_folder_id)?;
        let names = child_names(&root, rel_path)?;
        let exclusions = self.exclusions_for(library_folder_id);
        let parent_excluded = exclusion_covers(rel_path, &exclusions);
        Ok(names
            .into_iter()
            .map(|name| {
                let rel_path = join_rel(rel_path, &name);
                let included = !parent_excluded && !exclusion_covers(&rel_path, &exclusions);
                let partial = included
                    && exclusions
                        .iter()
                        .any(|excluded| excluded.starts_with(&format!("{rel_path}/")));
                ChildFolder {
                    name,
                    rel_path,
                    included,
                    partial,
                }
            })
            .collect())
    }

    /// Includes or leaves out a folder inside one that was added.
    ///
    /// Leaving a folder out forgets it in the index and does not delete or
    /// change anything on disk. Including it again lists that folder and
    /// what is inside it. The folder that was added cannot be left out this
    /// way; removing it is a separate step.
    pub fn set_included(
        self: &Arc<Self>,
        library_folder_id: i64,
        rel_path: &str,
        included: bool,
    ) -> Result<()> {
        if !valid_rel(rel_path) {
            return Err(Error::UnsupportedPath(rel_path.to_owned()));
        }
        let root = self.library_root(library_folder_id)?;
        let current = self.exclusions_for(library_folder_id);
        let next = plan_exclusions(&current, rel_path, included, &root)?;
        self.store_exclusions(library_folder_id, next)?;
        self.inclusion_epoch.fetch_add(1, Ordering::AcqRel);

        if included {
            if self.scan_is_running(library_folder_id) {
                self.restart_scan(library_folder_id)?;
            } else {
                self.index_subtree(library_folder_id, &root, rel_path)?;
            }
        } else {
            self.forget_subtree(library_folder_id, rel_path)?;
            if self.scan_is_running(library_folder_id) {
                self.restart_scan(library_folder_id)?;
            }
        }
        (self.on_change)();
        Ok(())
    }

    fn library_root(&self, library_folder_id: i64) -> Result<PathBuf> {
        match self.index.read(|connection| {
            connection.query_row(
                "SELECT path FROM library_folders WHERE id = ?1",
                [library_folder_id],
                |row| row.get::<_, String>(0),
            )
        }) {
            Ok(path) => Ok(PathBuf::from(path)),
            Err(Error::Index(rusqlite::Error::QueryReturnedNoRows)) => {
                Err(Error::UnknownLibraryFolder(library_folder_id))
            }
            Err(error) => Err(error),
        }
    }

    fn exclusions_for(&self, library_folder_id: i64) -> Vec<String> {
        self.exclusions
            .lock()
            .unwrap()
            .get(&library_folder_id)
            .cloned()
            .unwrap_or_default()
    }

    fn store_exclusions(&self, library_folder_id: i64, paths: Vec<String>) -> Result<()> {
        let writing = paths.clone();
        self.index.write(move |transaction| {
            transaction.execute(
                "DELETE FROM folder_exclusions WHERE library_folder_id = ?1",
                [library_folder_id],
            )?;
            for path in &writing {
                transaction.execute(
                    "INSERT INTO folder_exclusions (library_folder_id, rel_path) VALUES (?1, ?2)",
                    params![library_folder_id, path],
                )?;
            }
            Ok(())
        })?;
        let mut stored = self.exclusions.lock().unwrap();
        if paths.is_empty() {
            stored.remove(&library_folder_id);
        } else {
            stored.insert(library_folder_id, paths);
        }
        Ok(())
    }

    fn forget_subtree(&self, library_folder_id: i64, rel_path: &str) -> Result<()> {
        let prefix = format!("{rel_path}/");
        let rel_path = rel_path.to_owned();
        self.index.write(move |transaction| {
            let mut query = transaction
                .prepare("SELECT id, rel_path FROM folders WHERE library_folder_id = ?1")?;
            let rows = query
                .query_map([library_folder_id], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
            drop(query);
            for (folder_id, path) in rows {
                if path == rel_path || path.starts_with(&prefix) {
                    transaction.execute("DELETE FROM folders WHERE id = ?1", [folder_id])?;
                }
            }
            Ok(())
        })
    }

    /// Lists one folder that was just included, and the folders inside it.
    /// A folder that is still left out is not listed.
    fn index_subtree(&self, library_folder_id: i64, root: &Path, rel_path: &str) -> Result<()> {
        let exclusions = self.exclusions_for(library_folder_id);
        if exclusion_covers(rel_path, &exclusions) {
            return Ok(());
        }
        let report_new = self.had_full_check(library_folder_id);
        let before_id = self.max_item_id(library_folder_id);
        let mut scope = HashSet::new();
        let mut queue = vec![rel_path.to_owned()];
        scope.insert(rel_path.to_owned());
        let mut listed = Vec::new();
        let mut failed = Vec::new();
        let mut seen = Vec::new();
        let mut batch = Vec::new();
        while let Some(rel) = queue.pop() {
            if exclusion_covers(&rel, &exclusions) {
                continue;
            }
            match crate::listing::list_folder(&scanner::absolute(root, &rel)) {
                Ok(listing) => {
                    listed.push(ListedFolder {
                        rel_path: rel.clone(),
                        file_id: None,
                    });
                    if !listing.files.is_empty() {
                        seen.push(seen_folder(&rel, &listing.files));
                        batch.push(ScannedFolder {
                            rel_path: rel.clone(),
                            file_id: None,
                            files: listing.files,
                        });
                    }
                    for child in listing.subfolders {
                        let child_rel = join_rel(&rel, &child.name);
                        if exclusion_covers(&child_rel, &exclusions) {
                            continue;
                        }
                        if scope.insert(child_rel.clone()) {
                            queue.push(child_rel);
                        }
                    }
                }
                Err(_) => failed.push(rel),
            }
        }
        self.save_batch(library_folder_id, batch)?;
        let scope_for_write = scope.clone();
        self.index.write(move |transaction| {
            apply_reconcile(
                transaction,
                library_folder_id,
                &listed,
                &failed,
                &seen,
                Some(&scope_for_write),
            )
        })?;
        if report_new {
            self.note_new(library_folder_id, before_id, Some(&scope));
        }
        Ok(())
    }

    fn restart_scan(self: &Arc<Self>, library_folder_id: i64) -> Result<()> {
        let root = self.library_root(library_folder_id)?;
        let mut scans = self.scans.lock().unwrap();
        if let Some(scan) = scans.get(&library_folder_id) {
            scan.cancel.store(true, Ordering::Relaxed);
        }
        self.start_scan(&mut scans, library_folder_id, root);
        Ok(())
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
        // The first full check of a folder you just added fills the library.
        // It is not a pile of new arrivals. A later check is.
        let report_new = self.had_full_check(library_folder_id);
        let before_id = self.max_item_id(library_folder_id);
        let mut batch: Vec<ScannedFolder> = Vec::new();
        let mut batch_files = 0;
        let mut last_notified = Instant::now();
        let mut failure: Option<Error> = None;
        let epoch = self.inclusion_epoch.load(Ordering::Acquire);

        let mut seen: Vec<SeenFolder> = Vec::new();
        let scanned = scanner::scan(
            root,
            &scan.cancel,
            &|rel| exclusion_covers(rel, &self.exclusions_for(library_folder_id)),
            Some(self.pace.as_ref()),
            |folder| {
                if failure.is_some()
                    || exclusion_covers(&folder.rel_path, &self.exclusions_for(library_folder_id))
                {
                    return;
                }
                seen.push(SeenFolder {
                    rel_path: folder.rel_path.clone(),
                    files: folder
                        .files
                        .iter()
                        .map(|file| SeenFile {
                            name: file.name.clone(),
                            size: file.size as i64,
                            modified_ns: file.modified_ns,
                            file_id: file.file_id.map(|id| id as i64),
                        })
                        .collect(),
                });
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
            },
        );
        let summary = match scanned {
            Ok(summary) => summary,
            Err(error) => {
                // The folder itself could not be listed. Leave every entry.
                self.mark_offline(library_folder_id)?;
                return Err(error.into());
            }
        };

        if let Some(error) = failure {
            return Err(error);
        }
        if summary.cancelled || self.inclusion_epoch.load(Ordering::Acquire) != epoch {
            return Ok(());
        }
        self.save_batch(library_folder_id, batch)?;
        scan.files_found
            .fetch_add(batch_files as u64, Ordering::Relaxed);
        let exclusions = self.exclusions_for(library_folder_id);
        let listed: Vec<ListedFolder> = summary
            .listed
            .into_iter()
            .filter(|folder| !exclusion_covers(&folder.rel_path, &exclusions))
            .collect();
        let seen: Vec<SeenFolder> = seen
            .into_iter()
            .filter(|folder| !exclusion_covers(&folder.rel_path, &exclusions))
            .collect();
        self.reconcile(library_folder_id, &listed, &summary.failed, &seen)?;
        self.rewrite_unwritten(library_folder_id)?;
        if report_new {
            self.note_new(library_folder_id, before_id, None);
        }

        let finished_at_ms = now_ms();
        self.index.write(move |transaction| {
            transaction.execute(
                "UPDATE library_folders
                 SET last_full_check_ms = ?1, offline = 0 WHERE id = ?2",
                params![finished_at_ms, library_folder_id],
            )
        })?;
        Ok(())
    }

    fn mark_offline(&self, library_folder_id: i64) -> Result<()> {
        self.index.write(move |transaction| {
            transaction.execute(
                "UPDATE library_folders SET offline = 1 WHERE id = ?1",
                [library_folder_id],
            )?;
            Ok(())
        })
    }

    fn rewrite_unwritten(&self, library_folder_id: i64) -> Result<()> {
        let folder_ids: Vec<i64> = self.index.read(|connection| {
            let mut find = connection.prepare(
                "SELECT id FROM folders
                 WHERE library_folder_id = ?1 AND marks_unwritten = 1",
            )?;
            let rows = find.query_map([library_folder_id], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<_>>()
        })?;
        for folder_id in folder_ids {
            self.rewrite_folder_file(folder_id)?;
        }
        Ok(())
    }

    /// Records the listings of several folders in one all-or-nothing step.
    fn save_batch(&self, library_folder_id: i64, batch: Vec<ScannedFolder>) -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        // Marks are read before the index is written, and only for a folder
        // that is already a directory. A photo is never opened to do this.
        let root: String = self.index.read(|connection| {
            connection.query_row(
                "SELECT path FROM library_folders WHERE id = ?1",
                [library_folder_id],
                |row| row.get(0),
            )
        })?;
        let incoming: Vec<crate::marks::FolderMarks> = batch
            .iter()
            .map(|folder| {
                let directory = crate::marks::directory_of(Path::new(&root), &folder.rel_path);
                if directory.is_dir() {
                    crate::marks::read_marks(&directory)
                } else {
                    crate::marks::FolderMarks::default()
                }
            })
            .collect();
        self.index.write(move |transaction| {
            let mut save_folder = transaction.prepare_cached(
                "INSERT INTO folders (library_folder_id, rel_path, item_count, file_id)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (library_folder_id, rel_path)
                 DO UPDATE SET item_count = excluded.item_count,
                     file_id = COALESCE(excluded.file_id, folders.file_id)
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
                     orientation_kept = CASE
                         WHEN size = excluded.size AND modified_ns = excluded.modified_ns
                         THEN orientation_kept ELSE 0 END,
                     duration_ms = CASE
                         WHEN size = excluded.size AND modified_ns = excluded.modified_ns
                         THEN duration_ms END",
            )?;
            let mut find_folder = transaction.prepare_cached(
                "SELECT id FROM folders WHERE library_folder_id = ?1 AND rel_path = ?2",
            )?;
            let mut find_item = transaction
                .prepare_cached("SELECT id FROM items WHERE folder_id = ?1 AND name = ?2")?;
            for (folder, marks) in batch.iter().zip(incoming) {
                let folder_existed: Option<i64> = find_folder
                    .query_row(params![library_folder_id, folder.rel_path], |row| {
                        row.get(0)
                    })
                    .optional()?;
                // Fails, undoing the whole batch, if the library folder was
                // removed while this scan was running.
                let folder_id: i64 = save_folder.query_row(
                    params![
                        library_folder_id,
                        folder.rel_path,
                        folder.files.len() as i64,
                        folder.file_id.map(|id| id as i64),
                    ],
                    |row| row.get(0),
                )?;
                // A folder file is read only when the folder is first added.
                if folder_existed.is_none() && marks.hidden {
                    transaction
                        .execute("UPDATE folders SET hidden = 1 WHERE id = ?1", [folder_id])?;
                }
                for file in &folder.files {
                    let from_file = marks.file(&file.name);
                    let item_existed = if from_file.is_some() || marks.turn(&file.name).is_some() {
                        find_item
                            .query_row(params![folder_id, file.name], |row| row.get::<_, i64>(0))
                            .optional()?
                            .is_some()
                    } else {
                        true
                    };
                    save_item.execute(params![
                        folder_id,
                        file.name,
                        file.kind.as_index_value(),
                        file.size as i64,
                        file.modified_ns,
                        file.file_id.map(|id| id as i64),
                    ])?;
                    if let Some((starred, hidden)) = from_file
                        && !item_existed
                    {
                        transaction.execute(
                            "UPDATE items SET starred = ?1, hidden = ?2
                                 WHERE folder_id = ?3 AND name = ?4",
                            params![i64::from(starred), i64::from(hidden), folder_id, file.name],
                        )?;
                    }
                    if let Some(turn) = marks.turn(&file.name)
                        && !item_existed
                    {
                        transaction.execute(
                            "UPDATE items SET orientation = ?1, orientation_kept = 1
                                 WHERE folder_id = ?2 AND name = ?3",
                            params![i64::from(turn), folder_id, file.name],
                        )?;
                    }
                }
            }
            Ok(())
        })
    }

    /// After a listing that finished, keep entries that moved or were renamed,
    /// drop entries that are really gone, and leave anything under a folder
    /// that could not be listed.
    fn reconcile(
        &self,
        library_folder_id: i64,
        listed: &[ListedFolder],
        failed: &[String],
        seen: &[SeenFolder],
    ) -> Result<()> {
        let listed = listed.to_vec();
        let failed = failed.to_vec();
        let seen = seen.to_vec();
        self.index.write(move |transaction| {
            apply_reconcile(
                transaction,
                library_folder_id,
                &listed,
                &failed,
                &seen,
                None,
            )
        })
    }
}

#[derive(Clone)]
struct SeenFile {
    name: String,
    size: i64,
    modified_ns: i64,
    file_id: Option<i64>,
}

#[derive(Clone)]
struct SeenFolder {
    rel_path: String,
    files: Vec<SeenFile>,
}

fn parent_rel(rel_path: &str) -> &str {
    match rel_path.rfind('/') {
        Some(index) => &rel_path[..index],
        None => "",
    }
}

fn listing_failed(rel_path: &str, failed: &[String]) -> bool {
    failed
        .iter()
        .any(|failed| rel_path == failed || rel_path.starts_with(&format!("{failed}/")))
}

fn apply_reconcile(
    transaction: &rusqlite::Transaction<'_>,
    library_folder_id: i64,
    listed: &[ListedFolder],
    failed: &[String],
    seen: &[SeenFolder],
    // None checks the whole library folder. Some leaves every other folder alone.
    scope: Option<&HashSet<String>>,
) -> rusqlite::Result<()> {
    let mut remember_folder = transaction.prepare(
        "INSERT INTO folders (library_folder_id, rel_path, item_count, file_id)
         VALUES (?1, ?2, 0, ?3)
         ON CONFLICT (library_folder_id, rel_path)
         DO UPDATE SET file_id = COALESCE(excluded.file_id, folders.file_id)",
    )?;
    for folder in listed {
        remember_folder.execute(params![
            library_folder_id,
            folder.rel_path,
            folder.file_id.map(|id| id as i64),
        ])?;
    }
    drop(remember_folder);

    let folders = folder_rows(transaction, library_folder_id)?;
    let mut by_file_id: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
    for (id, rel_path, file_id) in &folders {
        if let Some(file_id) = file_id {
            by_file_id
                .entry(*file_id)
                .or_default()
                .push((*id, rel_path.clone()));
        }
    }
    for folder in listed {
        let Some(file_id) = folder.file_id else {
            continue;
        };
        let Some(group) = by_file_id.get(&(file_id as i64)) else {
            continue;
        };
        let at_new = group
            .iter()
            .find(|(_, rel_path)| rel_path == &folder.rel_path)
            .map(|(id, _)| *id);
        let old = group
            .iter()
            .find(|(_, rel_path)| rel_path != &folder.rel_path)
            .map(|(id, rel_path)| (*id, rel_path.clone()));
        let Some((old_id, old_path)) = old else {
            continue;
        };
        if let Some(new_id) = at_new {
            if new_id == old_id {
                continue;
            }
            transaction.execute(
                "DELETE FROM items WHERE folder_id = ?1
                 AND name IN (SELECT name FROM items WHERE folder_id = ?2)",
                params![new_id, old_id],
            )?;
            transaction.execute(
                "UPDATE items SET folder_id = ?1 WHERE folder_id = ?2",
                params![old_id, new_id],
            )?;
            transaction.execute("DELETE FROM folders WHERE id = ?1", [new_id])?;
        }
        transaction.execute(
            "UPDATE folders SET rel_path = ?1, file_id = ?2 WHERE id = ?3",
            params![folder.rel_path, file_id as i64, old_id],
        )?;
        // A renamed folder keeps the folders inside it. A full check lists
        // those too and matches them on its own; a check of only the parent
        // has to carry their paths along.
        if !old_path.is_empty() {
            let prefix = format!("{old_path}/");
            let descendants = folder_rows(transaction, library_folder_id)?;
            let taken: HashSet<String> = descendants
                .iter()
                .map(|(_, path, _)| path.clone())
                .collect();
            for (id, path, _) in descendants {
                let Some(rest) = path.strip_prefix(&prefix) else {
                    continue;
                };
                let updated = format!("{}/{rest}", folder.rel_path);
                // A full check has already listed the folder under its new
                // path, and matches it by file id. Carrying the old path
                // forward is only for a check that did not list inside.
                if taken.contains(&updated) {
                    continue;
                }
                transaction.execute(
                    "UPDATE folders SET rel_path = ?1 WHERE id = ?2",
                    params![updated, id],
                )?;
            }
        }
    }

    let folders = folder_rows(transaction, library_folder_id)?;
    let mut folder_of: HashMap<String, i64> = HashMap::new();
    for (id, rel_path, _) in &folders {
        folder_of.insert(rel_path.clone(), *id);
    }
    let checked: HashSet<&str> = listed
        .iter()
        .map(|folder| folder.rel_path.as_str())
        .filter(|rel_path| scope.is_none_or(|scope| scope.contains(*rel_path)))
        .collect();

    let mut seen_at: HashMap<(String, String), &SeenFile> = HashMap::new();
    for folder in seen {
        for file in &folder.files {
            seen_at.insert((folder.rel_path.clone(), file.name.clone()), file);
        }
    }

    let mut items = transaction.prepare(
        "SELECT items.id, items.folder_id, folders.rel_path, items.name,
                items.size, items.modified_ns, items.file_id
         FROM items JOIN folders ON folders.id = items.folder_id
         WHERE folders.library_folder_id = ?1",
    )?;
    let item_rows = items
        .query_map([library_folder_id], |row| {
            Ok(ItemRow {
                id: row.get(0)?,
                rel_path: row.get(2)?,
                name: row.get(3)?,
                size: row.get(4)?,
                modified_ns: row.get(5)?,
                file_id: row.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(items);

    let mut missing_by_file_id: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut missing_by_signature: HashMap<(String, i64, i64), Vec<i64>> = HashMap::new();
    let mut gone: Vec<i64> = Vec::new();
    for item in &item_rows {
        if listing_failed(&item.rel_path, failed) || !checked.contains(item.rel_path.as_str()) {
            continue;
        }
        if seen_at.contains_key(&(item.rel_path.clone(), item.name.clone())) {
            continue;
        }
        gone.push(item.id);
        if let Some(file_id) = item.file_id {
            missing_by_file_id.entry(file_id).or_default().push(item.id);
        } else {
            missing_by_signature
                .entry((item.name.clone(), item.size, item.modified_ns))
                .or_default()
                .push(item.id);
        }
    }

    let mut claimed: HashSet<i64> = HashSet::new();
    for folder in seen {
        if listing_failed(&folder.rel_path, failed) || !checked.contains(folder.rel_path.as_str()) {
            continue;
        }
        let Some(&dest) = folder_of.get(&folder.rel_path) else {
            continue;
        };
        for file in &folder.files {
            let found = file.file_id.and_then(|file_id| {
                missing_by_file_id
                    .get(&file_id)
                    .and_then(|ids| ids.iter().copied().find(|id| !claimed.contains(id)))
            });
            let found = found.or_else(|| {
                if file.file_id.is_some() {
                    return None;
                }
                missing_by_signature
                    .get(&(file.name.clone(), file.size, file.modified_ns))
                    .and_then(|ids| ids.iter().copied().find(|id| !claimed.contains(id)))
            });
            let Some(item_id) = found else {
                continue;
            };
            claimed.insert(item_id);
            transaction.execute(
                "DELETE FROM items WHERE folder_id = ?1 AND name = ?2 AND id != ?3",
                params![dest, file.name, item_id],
            )?;
            transaction.execute(
                "UPDATE items SET folder_id = ?1, name = ?2, size = ?3, modified_ns = ?4,
                     file_id = COALESCE(?5, file_id),
                     meta_state = CASE
                         WHEN size = ?3 AND modified_ns = ?4 THEN meta_state ELSE 0 END,
                     orientation_kept = CASE
                         WHEN size = ?3 AND modified_ns = ?4 THEN orientation_kept ELSE 0 END,
                     duration_ms = CASE
                         WHEN size = ?3 AND modified_ns = ?4 THEN duration_ms END
                 WHERE id = ?6",
                params![
                    dest,
                    file.name,
                    file.size,
                    file.modified_ns,
                    file.file_id,
                    item_id
                ],
            )?;
        }
    }
    for item_id in gone {
        if !claimed.contains(&item_id) {
            transaction.execute("DELETE FROM items WHERE id = ?1", [item_id])?;
        }
    }

    let folders = folder_rows(transaction, library_folder_id)?;
    let present: HashSet<&str> = listed
        .iter()
        .map(|folder| folder.rel_path.as_str())
        .collect();
    let mut remove = Vec::new();
    if let Some(scope) = scope {
        let mut gone_paths = Vec::new();
        for (_, rel_path, _) in &folders {
            if present.contains(rel_path.as_str()) || listing_failed(rel_path, failed) {
                continue;
            }
            let parent = parent_rel(rel_path);
            let parent_checked = scope.contains(parent) && checked.contains(parent);
            let itself_gone = !rel_path.is_empty() && scope.contains(rel_path);
            if parent_checked || itself_gone {
                gone_paths.push(rel_path.clone());
            }
        }
        for (id, rel_path, _) in &folders {
            if gone_paths
                .iter()
                .any(|gone| rel_path == gone || rel_path.starts_with(&format!("{gone}/")))
            {
                remove.push(*id);
            }
        }
    } else {
        for (id, rel_path, _) in &folders {
            if present.contains(rel_path.as_str()) || listing_failed(rel_path, failed) {
                continue;
            }
            remove.push(*id);
        }
    }
    for id in remove {
        transaction.execute("DELETE FROM folders WHERE id = ?1", [id])?;
    }
    transaction.execute(
        "UPDATE folders SET item_count = (
             SELECT count(*) FROM items WHERE items.folder_id = folders.id
         ) WHERE library_folder_id = ?1",
        [library_folder_id],
    )?;
    Ok(())
}

struct ItemRow {
    id: i64,
    rel_path: String,
    name: String,
    size: i64,
    modified_ns: i64,
    file_id: Option<i64>,
}

fn folder_rows(
    transaction: &rusqlite::Transaction<'_>,
    library_folder_id: i64,
) -> rusqlite::Result<Vec<(i64, String, Option<i64>)>> {
    let mut query = transaction
        .prepare("SELECT id, rel_path, file_id FROM folders WHERE library_folder_id = ?1")?;
    let rows = query
        .query_map([library_folder_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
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

/// One folder directly inside an added folder, or inside one of those.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildFolder {
    pub name: String,
    /// Path below the added folder, with '/' between names.
    pub rel_path: String,
    /// This folder and everything inside it are in the library.
    pub included: bool,
    /// Included, and a folder inside it has been left out.
    pub partial: bool,
}

fn load_exclusions(index: &Index) -> Result<HashMap<i64, Vec<String>>> {
    index.read(|connection| {
        let mut query =
            connection.prepare("SELECT library_folder_id, rel_path FROM folder_exclusions")?;
        let mut rows = query.query([])?;
        let mut map: HashMap<i64, Vec<String>> = HashMap::new();
        while let Some(row) = rows.next()? {
            map.entry(row.get(0)?).or_default().push(row.get(1)?);
        }
        Ok(map)
    })
}

fn valid_rel(rel_path: &str) -> bool {
    !rel_path.is_empty()
        && rel_path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn join_rel(parent: &str, child: &str) -> String {
    if parent.is_empty() {
        child.to_owned()
    } else {
        format!("{parent}/{child}")
    }
}

fn exclusion_covers(rel_path: &str, exclusions: &[String]) -> bool {
    exclusions
        .iter()
        .any(|excluded| rel_path == excluded || rel_path.starts_with(&format!("{excluded}/")))
}

fn child_names(root: &Path, rel_path: &str) -> Result<Vec<String>> {
    let mut names: Vec<String> = crate::listing::list_folder(&scanner::absolute(root, rel_path))?
        .subfolders
        .into_iter()
        .map(|folder| folder.name)
        .collect();
    names.sort();
    Ok(names)
}

/// The exclusion list after checking or clearing one folder.
///
/// Checking a folder that sits inside one that was left out includes the
/// path down to it, and leaves out the neighbouring folders that were not
/// checked. That needs their names, which are listed and not opened.
fn plan_exclusions(
    current: &[String],
    rel_path: &str,
    included: bool,
    root: &Path,
) -> Result<Vec<String>> {
    let under = format!("{rel_path}/");
    let mut next: Vec<String> = current
        .iter()
        .filter(|excluded| *excluded != rel_path && !excluded.starts_with(&under))
        .cloned()
        .collect();
    if included {
        let ancestor = current
            .iter()
            .filter(|excluded| rel_path.starts_with(&format!("{excluded}/")))
            .max_by_key(|excluded| excluded.len());
        if let Some(ancestor) = ancestor {
            next.retain(|excluded| excluded != ancestor);
            let mut at = ancestor.clone();
            let rest = &rel_path[ancestor.len() + 1..];
            for component in rest.split('/') {
                for child in child_names(root, &at)? {
                    if child != component {
                        next.push(join_rel(&at, &child));
                    }
                }
                at = join_rel(&at, component);
            }
        }
    } else {
        next.push(rel_path.to_owned());
    }
    next.sort();
    next.dedup();
    Ok(next)
}

fn seen_folder(rel_path: &str, files: &[crate::listing::FileEntry]) -> SeenFolder {
    SeenFolder {
        rel_path: rel_path.to_owned(),
        files: files
            .iter()
            .map(|file| SeenFile {
                name: file.name.clone(),
                size: file.size as i64,
                modified_ns: file.modified_ns,
                file_id: file.file_id.map(|id| id as i64),
            })
            .collect(),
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

    fn set_modified(path: &Path, secs: u64) {
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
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
    fn a_later_check_reports_new_photos_and_the_first_scan_does_not() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();

        let notices = Arc::new(Mutex::new(Vec::new()));
        let sink = notices.clone();
        library.set_new_photos_listener(Arc::new(move |found| {
            sink.lock().unwrap().push(found);
        }));
        assert!(
            notices.lock().unwrap().is_empty(),
            "adding a folder is not a new arrival"
        );

        // The live watcher would check the same files. This is the rescan.
        library.set_watch(id, false).unwrap();
        let older = fixture.photos.join("2019/Lisbon/older.jpg");
        let newer = fixture.photos.join("2018/Skiing/newer.jpg");
        fs::write(&older, b"older").unwrap();
        fs::write(&newer, b"newer").unwrap();
        set_modified(&older, 1_700_000_000);
        set_modified(&newer, 1_700_000_100);
        library.rescan_for_tests(id);
        library.wait_for_scans();

        let found = notices.lock().unwrap().clone();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "newer.jpg");
        assert_eq!(found[0].label, "Recents");
        assert_eq!(found[0].folder_key, "");
        assert_eq!(found[0].count, 2);

        // A rename keeps the old row, so it is not a new photo.
        fs::rename(&newer, fixture.photos.join("2019/Lisbon/renamed.jpg")).unwrap();
        library.rescan_for_tests(id);
        library.wait_for_scans();
        assert_eq!(notices.lock().unwrap().len(), 1);

        // Rewriting a file that is already indexed is not a new photo either.
        fs::write(&older, b"changed").unwrap();
        library.rescan_for_tests(id);
        library.wait_for_scans();
        assert_eq!(notices.lock().unwrap().len(), 1);

        library.set_watch(id, true).unwrap();
        let watched = fixture.photos.join("2019/Lisbon/watched.jpg");
        fs::write(&watched, b"watched").unwrap();
        let checked = library.check_changed(id, &["2019/Lisbon".to_owned()]);
        assert!(matches!(checked, Checked::Done { .. }));
        let watched_notices: Vec<_> = notices
            .lock()
            .unwrap()
            .iter()
            .filter(|found| found.name == "watched.jpg")
            .cloned()
            .collect();
        assert!(!watched_notices.is_empty());
        assert_eq!(watched_notices[0].label, "Lisbon");
        assert_eq!(watched_notices[0].count, 1);
        assert!(watched_notices[0].folder_key.ends_with("2019/Lisbon"));
    }

    #[test]
    fn leaving_out_a_child_forgets_it_in_the_index_and_keeps_the_files() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        let files_before = fixture.files_on_disk();

        library.set_included(id, "2018", false).unwrap();
        library.wait_for_scans();

        let snapshot = library.snapshot().unwrap();
        assert_eq!(snapshot.total_items, 4);
        assert!(
            snapshot.library_folders[0]
                .folders
                .iter()
                .all(|folder| !folder.rel_path.starts_with("2018"))
        );
        assert_eq!(fixture.files_on_disk(), files_before);
        assert!(fixture.photos.join("2018/Skiing/d.png").is_file());

        let children = library.list_child_folders(id, "").unwrap();
        let year = children.iter().find(|child| child.name == "2018").unwrap();
        assert!(!year.included);
        assert!(!year.partial);
        let other = children.iter().find(|child| child.name == "2019").unwrap();
        assert!(other.included);
        assert!(!other.partial);

        library.set_included(id, "2018/Skiing", true).unwrap();
        library.wait_for_scans();
        let snapshot = library.snapshot().unwrap();
        assert_eq!(snapshot.total_items, 6);
        let children = library.list_child_folders(id, "2018").unwrap();
        assert!(
            children
                .iter()
                .any(|child| child.name == "Skiing" && child.included)
        );
        assert_eq!(fixture.files_on_disk(), files_before);
    }

    #[test]
    fn a_folder_carries_the_newest_modified_time_of_its_files() {
        use std::collections::HashMap;

        let fixture = Fixture::new();
        let library = fixture.open();
        library.add_folder(&fixture.photos).unwrap();
        library.wait_for_scans();

        let from_index: HashMap<String, i64> = library
            .index
            .read(|connection| {
                connection
                    .prepare(
                        "SELECT rel_path, MAX(modified_ns) FROM items
                         JOIN folders ON folders.id = items.folder_id
                         GROUP BY folders.id",
                    )?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect()
            })
            .unwrap();

        let snapshot = library.snapshot().unwrap();
        for folder in &snapshot.library_folders[0].folders {
            assert_eq!(
                folder.modified_ns,
                from_index[folder.rel_path.as_str()],
                "{}",
                folder.rel_path
            );
            assert!(folder.modified_ns > 0, "{}", folder.rel_path);
        }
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
                        "SELECT rel_path, name, kind, size, items.file_id IS NOT NULL AND modified_ns > 0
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
        library.wait_for_scans();

        assert_eq!(library.snapshot().unwrap(), before);
    }

    fn item_ids(library: &Library) -> Vec<(String, String, i64)> {
        library
            .index
            .read(|connection| {
                connection
                    .prepare(
                        "SELECT rel_path, name, items.id
                         FROM items JOIN folders ON folders.id = items.folder_id
                         ORDER BY rel_path, name",
                    )?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                    .collect()
            })
            .unwrap()
    }

    #[test]
    fn a_rescan_drops_a_deleted_file_and_keeps_every_other_id() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        let before = item_ids(&library);
        fs::remove_file(fixture.photos.join("2019/Lisbon/b.jpg")).unwrap();

        library.rescan_for_tests(id);
        library.wait_for_scans();

        let after = item_ids(&library);
        assert!(after.iter().all(|item| item.1 != "b.jpg"));
        assert_eq!(after.len(), before.len() - 1);
        for item in &after {
            assert!(before.contains(item), "{item:?} changed its id");
        }
    }

    #[test]
    fn renaming_or_moving_a_file_keeps_its_id() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        let before = item_ids(&library);
        let photo = before.iter().find(|item| item.1 == "a.jpg").unwrap().2;
        fs::rename(
            fixture.photos.join("2019/Lisbon/a.jpg"),
            fixture.photos.join("2018/Skiing/a.jpg"),
        )
        .unwrap();

        library.rescan_for_tests(id);
        library.wait_for_scans();

        let after = item_ids(&library);
        assert_eq!(
            after.iter().find(|item| item.1 == "a.jpg"),
            Some(&("2018/Skiing".to_string(), "a.jpg".to_string(), photo))
        );
        assert_eq!(after.len(), before.len());
    }

    #[test]
    fn renaming_a_folder_keeps_the_ids_inside_it() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        let before = item_ids(&library);
        fs::rename(fixture.photos.join("2019"), fixture.photos.join("archive")).unwrap();

        library.rescan_for_tests(id);
        library.wait_for_scans();

        let after = item_ids(&library);
        assert_eq!(after.len(), before.len());
        for (path, name, item_id) in &before {
            let expected = path.replacen("2019", "archive", 1);
            assert!(
                after.contains(&(expected, name.clone(), *item_id)),
                "{path}/{name} was not kept"
            );
        }
    }

    #[test]
    fn a_folder_that_cannot_be_listed_keeps_its_entries() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        let before = library.snapshot().unwrap().total_items;

        let unplugged = fixture.photos.with_file_name("photos-unplugged");
        fs::rename(&fixture.photos, &unplugged).unwrap();
        library.rescan_for_tests(id);
        library.wait_for_scans();

        let snapshot = library.snapshot().unwrap();
        assert_eq!(snapshot.total_items, before);
        assert!(snapshot.library_folders[0].offline);
        fs::rename(&unplugged, &fixture.photos).unwrap();
    }

    #[test]
    fn scan_once_is_left_until_asked_and_watch_always_is_caught_up_at_start() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        library.set_watch(id, false).unwrap();
        fs::remove_file(fixture.photos.join("top.jpg")).unwrap();
        drop(library);

        let library = fixture.open();
        library.wait_for_scans();
        assert_eq!(library.snapshot().unwrap().total_items, 6);

        library.rescan_for_tests(id);
        library.wait_for_scans();
        assert_eq!(library.snapshot().unwrap().total_items, 5);
        assert!(!library.snapshot().unwrap().library_folders[0].watch);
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
                watch: true,
                offline: false,
                pace: "live".into(),
                marks_in_index_only: false,
                scan: ScanSnapshot::Scanning { files_found: 2 },
                folders: vec![FolderSnapshot {
                    id: 7,
                    rel_path: "2019/Lisbon".into(),
                    item_count: 3,
                    hidden: false,
                    date_ms: Some(1_552_399_509_000),
                    modified_ns: 1_552_399_509_000_000_000,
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
                    "watch": true,
                    "offline": false,
                    "pace": "live",
                    "marksInIndexOnly": false,
                    "scan": { "state": "scanning", "filesFound": 2 },
                    "folders": [{
                        "id": 7,
                        "relPath": "2019/Lisbon",
                        "itemCount": 3,
                        "hidden": false,
                        "dateMs": 1_552_399_509_000i64,
                        "modifiedNs": 1_552_399_509_000_000_000i64,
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

    /// Twelve seconds, and no longer. Two seconds in, `nudge` runs once, so a
    /// notice the computer dropped is asked for again without stretching the
    /// wait. `nudge` does nothing when the caller has nothing to repeat.
    fn wait_until(ready: impl Fn() -> bool, nudge: impl Fn()) {
        let start = Instant::now();
        let mut nudged = false;
        while !ready() {
            if !nudged && start.elapsed() > Duration::from_secs(2) {
                nudge();
                nudged = true;
            }
            if start.elapsed() > Duration::from_secs(12) {
                panic!("the watched folder did not catch up");
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Writes and removes a marker so the folder is checked again. The marker
    /// is gone before that check, which lists whatever really changed.
    fn poke(folder: &Path) {
        let marker = folder.join(".watch-poke");
        let _ = fs::write(&marker, b"1");
        let _ = fs::remove_file(marker);
    }

    #[test]
    fn a_file_added_or_removed_outside_the_app_shows_up_on_its_own() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        let lisbon = fixture.photos.join("2019/Lisbon");
        fs::write(lisbon.join("new.jpg"), b"new").unwrap();
        wait_until(
            || item_ids(&library).iter().any(|item| item.1 == "new.jpg"),
            || poke(&lisbon),
        );
        fs::remove_file(lisbon.join("b.jpg")).unwrap();
        wait_until(
            || item_ids(&library).iter().all(|item| item.1 != "b.jpg"),
            || poke(&lisbon),
        );
        let _ = id;
        assert!(library.partial_checks.load(Ordering::Relaxed) >= 1);
    }

    #[test]
    fn renaming_a_file_outside_the_app_keeps_its_id() {
        let fixture = Fixture::new();
        let library = fixture.open();
        added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        let photo = item_ids(&library)
            .into_iter()
            .find(|item| item.1 == "a.jpg")
            .unwrap()
            .2;
        let lisbon = fixture.photos.join("2019/Lisbon");
        fs::rename(lisbon.join("a.jpg"), lisbon.join("z.jpg")).unwrap();
        wait_until(
            || {
                item_ids(&library)
                    .iter()
                    .any(|item| item.1 == "z.jpg" && item.2 == photo)
            },
            || poke(&lisbon),
        );
    }

    #[test]
    fn renaming_a_folder_outside_the_app_keeps_the_ids_inside_it() {
        let fixture = Fixture::new();
        let library = fixture.open();
        added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        let before = item_ids(&library);
        fs::rename(fixture.photos.join("2019"), fixture.photos.join("archive")).unwrap();
        wait_until(
            || {
                let after = item_ids(&library);
                before.iter().all(|(path, name, item_id)| {
                    let expected = path.replacen("2019", "archive", 1);
                    after.contains(&(expected, name.clone(), *item_id))
                })
            },
            || poke(&fixture.photos),
        );
    }

    #[test]
    fn a_burst_of_new_files_is_one_check() {
        let fixture = Fixture::new();
        let library = fixture.open();
        added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        for number in 0..40 {
            fs::write(
                fixture.photos.join(format!("2019/Lisbon/n{number}.jpg")),
                b"x",
            )
            .unwrap();
        }
        wait_until(
            || {
                item_ids(&library)
                    .iter()
                    .filter(|item| item.1.starts_with('n'))
                    .count()
                    == 40
            },
            || {},
        );
        assert!(library.partial_checks.load(Ordering::Relaxed) <= 5);
    }

    #[test]
    fn scan_once_is_not_watched() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        library.set_watch(id, false).unwrap();
        fs::write(fixture.photos.join("top-later.jpg"), b"later").unwrap();
        thread::sleep(Duration::from_secs(2));
        assert!(
            item_ids(&library)
                .iter()
                .all(|item| item.1 != "top-later.jpg")
        );
    }

    #[test]
    fn a_folder_that_goes_away_and_comes_back_is_kept() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        let before = library.snapshot().unwrap().total_items;
        let unplugged = fixture.photos.with_file_name("photos-unplugged");
        fs::rename(&fixture.photos, &unplugged).unwrap();
        wait_until(
            || library.snapshot().unwrap().library_folders[0].offline,
            || {},
        );
        assert_eq!(library.snapshot().unwrap().total_items, before);
        fs::rename(&unplugged, &fixture.photos).unwrap();
        wait_until(
            || !library.snapshot().unwrap().library_folders[0].offline,
            || {},
        );
        assert_eq!(library.snapshot().unwrap().total_items, before);
        let _ = id;
    }

    #[test]
    fn a_star_is_written_into_the_folder_the_file_moves_to() {
        let fixture = Fixture::new();
        let library = fixture.open();
        library.add_folder(&fixture.photos).unwrap();
        library.wait_for_scans();
        let (lisbon, skiing, item): (i64, i64, i64) = library
            .index
            .read(|connection| {
                Ok((
                    connection.query_row(
                        "SELECT id FROM folders WHERE rel_path = '2019/Lisbon'",
                        [],
                        |row| row.get(0),
                    )?,
                    connection.query_row(
                        "SELECT id FROM folders WHERE rel_path = '2018/Skiing'",
                        [],
                        |row| row.get(0),
                    )?,
                    connection.query_row(
                        "SELECT items.id FROM items JOIN folders ON folders.id = items.folder_id
                         WHERE folders.rel_path = '2019/Lisbon' AND items.name = 'a.jpg'",
                        [],
                        |row| row.get(0),
                    )?,
                ))
            })
            .unwrap();
        library.set_starred(&[item as u32], true).unwrap();
        library
            .commit_move(&crate::moves::Ask::Items {
                ids: vec![item],
                dest_folder: skiing,
            })
            .unwrap();
        let left = fixture.photos.join("2019/Lisbon/.lightfolder.ini");
        let arrived =
            fs::read_to_string(fixture.photos.join("2018/Skiing/.lightfolder.ini")).unwrap();
        assert!(
            fs::read_to_string(&left)
                .ok()
                .is_none_or(|text| !text.contains("a.jpg")),
            "the old folder still lists a.jpg"
        );
        assert!(arrived.contains("[a.jpg]"), "{arrived}");
        assert!(arrived.contains("star=yes"), "{arrived}");
        assert!(fixture.photos.join("2018/Skiing/a.jpg").is_file());
        assert!(!fixture.photos.join("2019/Lisbon/a.jpg").exists());
        let _ = lisbon;
    }

    #[test]
    fn deleting_a_folder_from_disk_uses_the_bin_and_forgets_an_added_folder() {
        let fixture = Fixture::new();
        let library = fixture.open();
        let id = added(library.add_folder(&fixture.photos).unwrap());
        library.wait_for_scans();
        let skiing = fs::read(fixture.photos.join("2018/Skiing/d.png")).unwrap();

        let done = crate::delete::in_private_bin(fixture._home.path(), || {
            library
                .commit_delete_folder(None, Some(id), Some("2019"))
                .unwrap()
        });
        assert_eq!(done.deleted, 1, "{}", done.sentence);
        assert!(
            done.sentence.contains("Recycle Bin or Trash"),
            "{}",
            done.sentence
        );
        assert!(!fixture.photos.join("2019").exists());
        assert_eq!(
            fs::read(fixture.photos.join("2018/Skiing/d.png")).unwrap(),
            skiing
        );
        assert!(fixture.photos.join("top.jpg").is_file());
        let snapshot = library.snapshot().unwrap();
        assert!(
            snapshot.library_folders[0]
                .folders
                .iter()
                .all(|folder| !folder.rel_path.starts_with("2019"))
        );
        assert!(
            snapshot.library_folders[0]
                .folders
                .iter()
                .any(|folder| folder.rel_path == "2018/Skiing")
        );

        let root = snapshot.library_folders[0]
            .folders
            .iter()
            .find(|folder| folder.rel_path.is_empty())
            .unwrap()
            .id;
        let done = crate::delete::in_private_bin(fixture._home.path(), || {
            library
                .commit_delete_folder(Some(root), None, None)
                .unwrap()
        });
        assert_eq!(done.deleted, 1, "{}", done.sentence);
        assert!(library.snapshot().unwrap().library_folders.is_empty());
        assert!(!fixture.photos.exists());
    }
}
