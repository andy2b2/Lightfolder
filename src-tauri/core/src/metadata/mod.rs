//! The metadata reader: reads the details stored inside every photo and
//! video, in the background, and keeps them in the index so that no file is
//! read twice (v1 plan, sections 6 and 15).
//!
//! Work is done in this order: tiles on screen, tiles just off screen, the
//! folder being looked at, then every other folder, newest first. A new
//! look replaces the on-screen list, and a background batch stops at the
//! next file so the window is not stuck behind it. Background threads run
//! behind the window. The item whose properties are asked for is read
//! there and then.
//!
//! Every file is opened through `disk`, so a file whose contents are
//! online only is never opened and never downloaded. Its details are read
//! once it is on this computer.

pub mod read;

use std::collections::{HashSet, VecDeque};
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::Result;
use crate::disk::{self, Disk, Opened, RealDisk};
use crate::library::Library;
use crate::media::MediaKind;
use crate::pace::{self, Pace};
pub use read::{DateSource, FileDetails, Reader, Zone};

/// How often the count of files read is passed on.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// How many files a worker reads before saving what it found in one go.
const BATCH: usize = 64;
/// The most tiles one call may name.
const MOST_LOOKED_AT: usize = 2_000;

/// How far the background reading has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// Items that need nothing more done.
    pub done: u64,
    /// Items in the library.
    pub total: u64,
}

/// How many items go by each kind of date.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    /// A date taken, written by the camera.
    pub taken: u64,
    /// A video's recording date.
    pub recorded: u64,
    /// The file's modified time, the file holding no date of its own.
    pub modified: u64,
    /// Files not read: cloud-only ones, and ones that could not be opened.
    pub not_read: u64,
}

/// Called, from the reading threads, with how far the reading has got each
/// time more files have been read, a few times a second at most.
pub type ProgressListener = Arc<dyn Fn(Progress) + Send + Sync>;

/// Whether what is inside an item's file is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DetailsState {
    /// The file has been read.
    Read,
    /// The file's contents are online only (OneDrive, iCloud). It is never
    /// opened, because that would download it.
    Cloud,
    /// The file could not be opened or read just now.
    Unreadable,
}

/// Everything the properties panel shows about one item.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemProperties {
    pub id: u32,
    pub name: String,
    pub kind: MediaKind,
    /// The full path of the folder the file is in.
    pub folder: String,
    pub size: u64,
    pub details: DetailsState,
    /// The date the item is sorted by, as the clock on the wall showed it:
    /// milliseconds from the start of 1970 to that date and time of day.
    pub date_ms: i64,
    pub date_source: DateSource,
    /// Width and height the right way up.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub exposure_seconds: Option<f64>,
    pub f_number: Option<f64>,
    pub iso: Option<u32>,
    pub focal_length_mm: Option<f64>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

pub struct MetadataOptions {
    /// How many files are read at once.
    pub workers: usize,
    /// Whether to work through the whole library. Without it, only the
    /// tiles on screen and the items asked about are read.
    pub background: bool,
    pub(crate) disk: Arc<dyn Disk>,
    pub(crate) zone: Zone,
    /// How many files a worker reads before saving what it found.
    pub(crate) batch: usize,
    /// While the library keeps changing (a scan is running), the list of
    /// background work is redrawn this often at most.
    pub(crate) replan_after: Duration,
    /// The allowance shared with scans and thumbnails. Without it, this
    /// pool runs as many workers as `workers` says, which is what the
    /// speed checks measure.
    pub(crate) pace: Option<Arc<Pace>>,
}

impl MetadataOptions {
    pub fn with_workers(mut self, workers: usize) -> Self {
        self.workers = workers.max(1);
        self
    }

    pub fn without_background(mut self) -> Self {
        self.background = false;
        self
    }

    /// Shares the window's allowance. Background reads then stay within it.
    /// Tiles on screen are still read first, and do not take a place.
    pub fn with_pace(mut self, pace: Arc<Pace>) -> Self {
        self.pace = Some(pace);
        self
    }
}

impl Default for MetadataOptions {
    fn default() -> Self {
        // Reading a file's details is mostly waiting for the disk, so every
        // processor can take a share without the window feeling it.
        let processors = thread::available_parallelism().map_or(2, |count| count.get());
        MetadataOptions {
            workers: processors.clamp(1, 8),
            background: true,
            disk: Arc::new(RealDisk),
            zone: Zone::Computer,
            batch: BATCH,
            replan_after: Duration::from_secs(1),
            pace: None,
        }
    }
}

pub struct MetadataReader {
    library: Arc<Library>,
    listener: ProgressListener,
    options: MetadataOptions,
    state: Mutex<State>,
    /// Wakes the worker threads when there is something to do.
    work: Condvar,
    /// Wakes `wait_until_idle` when there is nothing left to do.
    idle: Condvar,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

struct State {
    /// Tiles on screen whose files have not been read.
    on_screen: VecDeque<u32>,
    current_folder: Option<i64>,
    /// The rest of the library, a folder at a time, newest folder first.
    background: VecDeque<FolderJobs>,
    /// How many items are in `background`, and how many taken from it are
    /// being read now.
    queued: u64,
    in_flight: u64,
    total: u64,
    /// Goes up each time the library changes; `planned_version` is the
    /// value `background` was last drawn up for.
    library_version: u64,
    planned_version: u64,
    planning: bool,
    last_planned: Option<Instant>,
    /// Workers that are busy, whether reading or planning.
    busy: usize,
    /// Items found cloud-only since the app started. Left out of the
    /// background work, and looked at again when they are on screen or
    /// their properties are asked for.
    cloud: HashSet<u32>,
    /// Items whose files could not be read since the library last changed.
    unreadable: HashSet<u32>,
    last_progress: Instant,
    stop: bool,
}

struct FolderJobs {
    folder_id: i64,
    ids: VecDeque<u32>,
}

enum Next {
    Items { ids: Vec<u32>, background: bool },
    Plan(u64),
    Wait(Option<Duration>),
}

struct Plan {
    background: VecDeque<FolderJobs>,
    total: u64,
}

/// One item as the index has it.
struct Row {
    id: u32,
    name: String,
    kind: MediaKind,
    size: i64,
    modified_ns: i64,
    folder: PathBuf,
    read: bool,
    date: Option<(i64, DateSource)>,
    details: FileDetails,
}

impl Row {
    fn path(&self) -> PathBuf {
        self.folder.join(&self.name)
    }
}

/// What came of trying to read one file.
enum Attempt {
    Read(Box<FileDetails>),
    Cloud,
    Unreadable,
}

/// The details of one file, ready to be written to the index.
struct Found {
    id: u32,
    /// The size and modified time the file had in the index when it was
    /// read. If they have changed since, the details are of an older file
    /// and are not kept.
    size: i64,
    modified_ns: i64,
    date: (i64, DateSource),
    details: FileDetails,
}

#[derive(Default)]
struct Outcome {
    cloud: Vec<u32>,
    unreadable: Vec<u32>,
    read: Vec<u32>,
    /// Taken from the backlog and put back because the window asked for
    /// something else first.
    deferred: Vec<u32>,
}

const ROW_COLUMNS: &str = "items.id, items.name, items.kind, items.size, items.modified_ns,
    folders.rel_path, library_folders.path, items.meta_state, items.date_ms,
    items.date_source, items.width, items.height, items.orientation, items.duration_ms,
    items.camera_make, items.camera_model, items.lens, items.exposure_s, items.f_number,
    items.iso, items.focal_length_mm, items.latitude, items.longitude";

impl MetadataReader {
    /// Starts the worker threads.
    pub fn start(
        library: Arc<Library>,
        listener: ProgressListener,
        options: MetadataOptions,
    ) -> Result<Arc<MetadataReader>> {
        let reader = Arc::new(MetadataReader {
            library,
            listener,
            state: Mutex::new(State {
                on_screen: VecDeque::new(),
                current_folder: None,
                background: VecDeque::new(),
                queued: 0,
                in_flight: 0,
                total: 0,
                library_version: 1,
                planned_version: 0,
                planning: false,
                last_planned: None,
                busy: 0,
                cloud: HashSet::new(),
                unreadable: HashSet::new(),
                last_progress: Instant::now(),
                stop: false,
            }),
            work: Condvar::new(),
            idle: Condvar::new(),
            workers: Mutex::new(Vec::new()),
            options,
        });

        let mut workers = reader.workers.lock().unwrap();
        let count = match &reader.options.pace {
            Some(pace) => pace.max_processors(),
            None => reader.options.workers.max(1),
        };
        for number in 0..count {
            let reader = reader.clone();
            workers.push(
                thread::Builder::new()
                    .name(format!("details-{number}"))
                    .spawn(move || reader.run_worker(number))?,
            );
        }
        drop(workers);
        Ok(reader)
    }

    /// Says which tiles the window is showing (`visible`), which are just
    /// off screen (`nearby`), and which folder is open, if one is. Those
    /// files are read ahead of the rest of the library, the visible ones
    /// first. A later call replaces that list, so tiles that scrolled away
    /// are not read first.
    pub fn look_at(&self, visible: &[u32], nearby: &[u32], folder: Option<i64>) -> Result<()> {
        let not_read: VecDeque<u32> = self.library.index.read(|connection| {
            let mut find = connection
                .prepare_cached("SELECT 1 FROM items WHERE id = ?1 AND meta_state = 0")?;
            let mut not_read = VecDeque::new();
            for &id in visible.iter().chain(nearby).take(MOST_LOOKED_AT) {
                if find.exists([id])? {
                    not_read.push_back(id);
                }
            }
            Ok(not_read)
        })?;

        let mut state = self.lock();
        state.on_screen = not_read;
        if state.current_folder != folder {
            state.current_folder = folder;
            bring_current_folder_first(&mut state);
        }
        let anything = !state.on_screen.is_empty();
        drop(state);
        if anything {
            self.work.notify_all();
        }
        Ok(())
    }

    /// Everything the properties panel shows about one item, or `None` if
    /// it is no longer in the index. If the item's file has not been read
    /// yet it is read now, unless its contents are online only.
    pub fn properties(&self, id: u32) -> Result<Option<ItemProperties>> {
        let Some(mut row) = self.rows(&[id])?.pop() else {
            return Ok(None);
        };
        let mut state = DetailsState::Read;
        if !row.read {
            // Read on a thread of its own, so that forbidding downloads
            // does not outlast this one file on whichever thread asked.
            let attempt = thread::scope(|scope| {
                scope
                    .spawn(|| {
                        disk::forbid_downloads_on_this_thread();
                        self.attempt(&row, &mut Reader::default())
                    })
                    .join()
                    .unwrap_or(Attempt::Unreadable)
            });
            match attempt {
                Attempt::Read(details) => {
                    let found = self.found(&row, *details);
                    row.date = Some(found.date);
                    row.details = found.details.clone();
                    self.save(vec![found])?;
                    let mut state = self.lock();
                    state.cloud.remove(&id);
                    let progress = progress(&state);
                    drop(state);
                    // The item may now sort somewhere else.
                    (self.listener)(progress);
                }
                Attempt::Cloud => {
                    state = DetailsState::Cloud;
                    self.lock().cloud.insert(id);
                }
                Attempt::Unreadable => state = DetailsState::Unreadable,
            }
        }

        let (date_ms, date_source) = row.date.unwrap_or_else(|| self.modified_date(&row));
        let details = row.details;
        // A photo held sideways is stored lying down; the note of which
        // way up it was says so.
        let (width, height) = if matches!(details.orientation, Some(5..=8)) {
            (details.height, details.width)
        } else {
            (details.width, details.height)
        };
        Ok(Some(ItemProperties {
            id,
            camera: camera_name(
                details.camera_make.as_deref(),
                details.camera_model.as_deref(),
            ),
            name: row.name,
            kind: row.kind,
            folder: row.folder.display().to_string(),
            size: row.size.max(0) as u64,
            details: state,
            date_ms,
            date_source,
            width,
            height,
            duration_ms: details.duration_ms,
            lens: details.lens,
            exposure_seconds: details.exposure_s,
            f_number: details.f_number,
            iso: details.iso,
            focal_length_mm: details.focal_length_mm,
            latitude: details.latitude,
            longitude: details.longitude,
        }))
    }

    /// Must be called whenever the library changes: folders added or
    /// removed, or a scan finding more files.
    pub fn library_changed(&self) {
        let mut state = self.lock();
        state.library_version += 1;
        state.unreadable.clear();
        drop(state);
        self.work.notify_all();
    }

    pub fn progress(&self) -> Progress {
        progress(&self.lock())
    }

    /// How many items go by each kind of date, and how many have not been
    /// read.
    pub fn tally(&self) -> Result<Tally> {
        self.library.index.read(|connection| {
            let mut tally = Tally::default();
            let mut count = connection.prepare_cached(
                "SELECT meta_state, date_source, count(*) FROM items GROUP BY 1, 2",
            )?;
            let mut rows = count.query([])?;
            while let Some(row) = rows.next()? {
                let read = row.get::<_, i64>(0)? != 0;
                let source: Option<i64> = row.get(1)?;
                let items = row.get::<_, i64>(2)?.max(0) as u64;
                match source.map(DateSource::from_index_value) {
                    _ if !read => tally.not_read += items,
                    Some(DateSource::Taken) => tally.taken += items,
                    Some(DateSource::Recorded) => tally.recorded += items,
                    Some(DateSource::Modified) | None => tally.modified += items,
                }
            }
            Ok(tally)
        })
    }

    /// Waits until every file that can be read has been read. For tests
    /// and speed measurements.
    pub fn wait_until_idle(&self) {
        let state = self.lock();
        let _state = self
            .idle
            .wait_while(state, |state| !self.is_idle(state))
            .unwrap();
    }

    /// Stops the worker threads once each has finished the files it is on,
    /// and waits for them.
    pub fn shutdown(&self) {
        self.lock().stop = true;
        self.work.notify_all();
        let workers = std::mem::take(&mut *self.workers.lock().unwrap());
        for worker in workers {
            let _ = worker.join();
        }
        self.idle.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn is_idle(&self, state: &State) -> bool {
        if state.stop {
            return true;
        }
        let background_done = !self.options.background
            || (state.planned_version == state.library_version && state.queued == 0);
        state.busy == 0 && state.on_screen.is_empty() && background_done
    }

    fn run_worker(&self, index: usize) {
        disk::forbid_downloads_on_this_thread();
        if self.options.pace.is_some() {
            pace::prefer_background();
        }
        let mut files = Reader::default();
        let mut state = self.lock();
        loop {
            if state.stop {
                return;
            }
            if self
                .options
                .pace
                .as_ref()
                .is_some_and(|pace| !pace.unlimited() && index >= pace.processors())
            {
                drop(state);
                if let Some(pace) = &self.options.pace {
                    pace.wait_until_allowed(index);
                }
                state = self.lock();
                continue;
            }
            match self.next_job(&mut state) {
                Next::Items { ids, background } => {
                    drop(state);
                    // Tiles on screen are a few small reads and do not take
                    // a place. The rest of the library shares the allowance
                    // with thumbnails and scans.
                    let _permit = if background {
                        self.options.pace.as_deref().map(Pace::enter)
                    } else {
                        None
                    };
                    if !background && self.options.pace.is_some() {
                        pace::prefer_foreground();
                    }
                    let outcome = self.read_items(&ids, &mut files, background);
                    drop(_permit);
                    if self.options.pace.is_some() {
                        if background {
                            pace::yield_background(self.options.pace.as_deref());
                        }
                        pace::prefer_background();
                    }
                    state = self.lock();
                    state.busy -= 1;
                    if background {
                        state.in_flight = state.in_flight.saturating_sub(ids.len() as u64);
                    }
                    if !outcome.deferred.is_empty() {
                        let count = outcome.deferred.len() as u64;
                        let folder_id = state.current_folder.unwrap_or(0);
                        state.queued += count;
                        state.background.push_front(FolderJobs {
                            folder_id,
                            ids: outcome.deferred.iter().copied().collect(),
                        });
                    }
                    let any_read = !outcome.read.is_empty();
                    for id in outcome.read {
                        state.cloud.remove(&id);
                    }
                    state.cloud.extend(outcome.cloud);
                    state.unreadable.extend(outcome.unreadable);

                    // Passed on when files were read, since each may now
                    // sort somewhere else, but not more often than the
                    // window can use.
                    let finished = state.queued == 0 && state.in_flight == 0;
                    if (background || any_read)
                        && (finished || state.last_progress.elapsed() >= PROGRESS_INTERVAL)
                    {
                        state.last_progress = Instant::now();
                        let progress = progress(&state);
                        drop(state);
                        (self.listener)(progress);
                        state = self.lock();
                    }
                }
                Next::Plan(version) => {
                    drop(state);
                    let plan = self.plan();
                    state = self.lock();
                    if let Ok(mut plan) = plan {
                        // What is being read now is still unread in the
                        // index, and so is in the new plan as well. Reading
                        // it twice does no harm.
                        let State {
                            cloud, unreadable, ..
                        } = &*state;
                        if !cloud.is_empty() || !unreadable.is_empty() {
                            for folder in &mut plan.background {
                                folder
                                    .ids
                                    .retain(|id| !cloud.contains(id) && !unreadable.contains(id));
                            }
                        }
                        state.queued = plan
                            .background
                            .iter()
                            .map(|folder| folder.ids.len() as u64)
                            .sum();
                        state.background = plan.background;
                        state.total = plan.total;
                        bring_current_folder_first(&mut state);
                    }
                    // Even if planning failed, so it is not tried in a loop.
                    state.planned_version = version;
                    state.planning = false;
                    state.busy -= 1;
                    state.last_planned = Some(Instant::now());
                    state.last_progress = Instant::now();
                    let progress = progress(&state);
                    drop(state);
                    self.work.notify_all();
                    (self.listener)(progress);
                    state = self.lock();
                }
                Next::Wait(how_long) => {
                    if self.is_idle(&state) {
                        self.idle.notify_all();
                    }
                    state = match how_long {
                        Some(how_long) => self.work.wait_timeout(state, how_long).unwrap().0,
                        None => self.work.wait(state).unwrap(),
                    };
                }
            }
        }
    }

    /// Picks what a free worker should do: tiles on screen, else the
    /// background work.
    fn next_job(&self, state: &mut State) -> Next {
        if !state.on_screen.is_empty() {
            let batch = self.options.batch.max(1);
            let count = state.on_screen.len().min(batch);
            state.busy += 1;
            return Next::Items {
                ids: state.on_screen.drain(..count).collect(),
                background: false,
            };
        }
        if !self.options.background {
            return Next::Wait(None);
        }

        let mut wait = None;
        if state.planned_version != state.library_version && !state.planning {
            let due_in = state.last_planned.map_or(Duration::ZERO, |at| {
                self.options.replan_after.saturating_sub(at.elapsed())
            });
            if due_in.is_zero() {
                state.planning = true;
                state.busy += 1;
                return Next::Plan(state.library_version);
            }
            wait = Some(due_in);
        }

        let batch = self.options.batch.max(1);
        let mut ids = Vec::new();
        while ids.len() < batch {
            let Some(folder) = state.background.front_mut() else {
                break;
            };
            let count = folder.ids.len().min(batch - ids.len());
            ids.extend(folder.ids.drain(..count));
            if folder.ids.is_empty() {
                state.background.pop_front();
            }
        }
        if ids.is_empty() {
            return Next::Wait(wait);
        }
        state.queued = state.queued.saturating_sub(ids.len() as u64);
        state.in_flight += ids.len() as u64;
        state.busy += 1;
        Next::Items {
            ids,
            background: true,
        }
    }

    fn screen_waiting(&self) -> bool {
        !self.lock().on_screen.is_empty()
    }

    /// Reads the files of the given items that have not been read, and
    /// writes what was found to the index in one step. A backlog batch
    /// stops at the first file once the window has tiles waiting, and
    /// those files are returned in `deferred` to be put back.
    fn read_items(&self, ids: &[u32], files: &mut Reader, background: bool) -> Outcome {
        let mut outcome = Outcome::default();
        let Ok(rows) = self.rows(ids) else {
            outcome.unreadable.extend(ids);
            return outcome;
        };
        let mut found = Vec::with_capacity(rows.len());
        let mut rest = rows.iter().filter(|row| !row.read).peekable();
        while let Some(row) = rest.next() {
            if background && self.screen_waiting() {
                outcome.deferred.push(row.id);
                outcome.deferred.extend(rest.map(|row| row.id));
                break;
            }
            match self.attempt(row, files) {
                Attempt::Read(details) => found.push(self.found(row, *details)),
                Attempt::Cloud => outcome.cloud.push(row.id),
                Attempt::Unreadable => outcome.unreadable.push(row.id),
            }
        }
        let read: Vec<u32> = found.iter().map(|found| found.id).collect();
        match self.save(found) {
            Ok(()) => outcome.read = read,
            Err(_) => outcome.unreadable.extend(read),
        }
        outcome
    }

    /// Opens one item's file, through the door that keeps cloud-only files
    /// shut, and reads its details.
    fn attempt(&self, row: &Row, files: &mut Reader) -> Attempt {
        let file = match self.options.disk.open(&row.path()) {
            Ok(Opened::File(file)) => file,
            Ok(Opened::CloudOnly) => return Attempt::Cloud,
            Err(_) => return Attempt::Unreadable,
        };
        // A damaged file must not be able to take the app down with it.
        let read = panic::catch_unwind(AssertUnwindSafe(|| {
            files.read(&file, &row.name, self.options.zone)
        }));
        match read {
            Ok(Ok(details)) => Attempt::Read(Box::new(details)),
            Ok(Err(error)) if disk::download_was_refused(&error) => Attempt::Cloud,
            Ok(Err(_)) => Attempt::Unreadable,
            Err(_) => {
                *files = Reader::default();
                Attempt::Read(Box::default())
            }
        }
    }

    fn found(&self, row: &Row, details: FileDetails) -> Found {
        Found {
            id: row.id,
            size: row.size,
            modified_ns: row.modified_ns,
            date: details.date.unwrap_or_else(|| self.modified_date(row)),
            details,
        }
    }

    /// The date for an item whose file holds none: its modified time, as
    /// this computer's clock showed it.
    fn modified_date(&self, row: &Row) -> (i64, DateSource) {
        (
            self.options
                .zone
                .wall_clock_ms(row.modified_ns.div_euclid(1_000_000)),
            DateSource::Modified,
        )
    }

    fn save(&self, found: Vec<Found>) -> Result<()> {
        if found.is_empty() {
            return Ok(());
        }
        self.library.index.write(move |transaction| {
            let mut save = transaction.prepare_cached(
                "UPDATE items SET meta_state = 1, date_ms = ?4, date_source = ?5, width = ?6,
                     height = ?7,
                     orientation = CASE WHEN orientation_kept = 1 THEN orientation ELSE ?8 END,
                     -- A length the video helper found (see `thumbs::video`) stays
                     -- when the file's own details give none.
                     duration_ms = COALESCE(?9, duration_ms), camera_make = ?10,
                     camera_model = ?11, lens = ?12, exposure_s = ?13, f_number = ?14,
                     iso = ?15, focal_length_mm = ?16, latitude = ?17, longitude = ?18
                 WHERE id = ?1 AND size = ?2 AND modified_ns = ?3",
            )?;
            for item in &found {
                let details = &item.details;
                save.execute(params![
                    item.id,
                    item.size,
                    item.modified_ns,
                    item.date.0,
                    item.date.1.as_index_value(),
                    details.width,
                    details.height,
                    details.orientation,
                    details.duration_ms.map(|duration| duration as i64),
                    details.camera_make,
                    details.camera_model,
                    details.lens,
                    details.exposure_s,
                    details.f_number,
                    details.iso,
                    details.focal_length_mm,
                    details.latitude,
                    details.longitude,
                ])?;
            }
            Ok(())
        })
    }

    /// The given items as the index has them. Items that are no longer in
    /// the index are left out.
    fn rows(&self, ids: &[u32]) -> Result<Vec<Row>> {
        self.library.index.read(|connection| {
            let mut find = connection.prepare_cached(&format!(
                "SELECT {ROW_COLUMNS}
                 FROM items
                 JOIN folders ON folders.id = items.folder_id
                 JOIN library_folders ON library_folders.id = folders.library_folder_id
                 WHERE items.id = ?1"
            ))?;
            let mut rows = Vec::with_capacity(ids.len());
            for &id in ids {
                let row = find
                    .query_row([id], |row| {
                        let rel_path: String = row.get(5)?;
                        let mut folder = PathBuf::from(row.get::<_, String>(6)?);
                        folder.extend(rel_path.split('/').filter(|part| !part.is_empty()));
                        let date_ms: Option<i64> = row.get(8)?;
                        let date_source: Option<i64> = row.get(9)?;
                        Ok(Row {
                            id,
                            name: row.get(1)?,
                            kind: MediaKind::from_index_value(row.get(2)?),
                            size: row.get(3)?,
                            modified_ns: row.get(4)?,
                            folder,
                            read: row.get::<_, i64>(7)? != 0,
                            date: date_ms
                                .zip(date_source)
                                .map(|(date, source)| (date, DateSource::from_index_value(source))),
                            details: FileDetails {
                                date: None,
                                width: row.get(10)?,
                                height: row.get(11)?,
                                orientation: row.get(12)?,
                                duration_ms: row
                                    .get::<_, Option<i64>>(13)?
                                    .map(|duration| duration.max(0) as u64),
                                camera_make: row.get(14)?,
                                camera_model: row.get(15)?,
                                lens: row.get(16)?,
                                exposure_s: row.get(17)?,
                                f_number: row.get(18)?,
                                iso: row.get(19)?,
                                focal_length_mm: row.get(20)?,
                                latitude: row.get(21)?,
                                longitude: row.get(22)?,
                            },
                        })
                    })
                    .optional()?;
                rows.extend(row);
            }
            Ok(rows)
        })
    }

    /// Draws up the background work: every item whose file has not been
    /// read, grouped by folder, the folder with the newest such file first.
    fn plan(&self) -> Result<Plan> {
        struct Folder {
            folder_id: i64,
            newest: i64,
            ids: Vec<u32>,
        }
        let (mut folders, total) = self.library.index.read(|connection| {
            let total: i64 = connection
                .prepare_cached("SELECT count(*) FROM items")?
                .query_row([], |row| row.get(0))?;
            let mut not_read = connection.prepare_cached(
                "SELECT id, folder_id, modified_ns FROM items WHERE meta_state = 0
                 ORDER BY folder_id",
            )?;
            let mut folders: Vec<Folder> = Vec::new();
            let mut rows = not_read.query([])?;
            while let Some(row) = rows.next()? {
                let Ok(id) = u32::try_from(row.get::<_, i64>(0)?) else {
                    continue;
                };
                let folder_id: i64 = row.get(1)?;
                let modified_ns: i64 = row.get(2)?;
                match folders.last_mut() {
                    Some(folder) if folder.folder_id == folder_id => {
                        folder.newest = folder.newest.max(modified_ns);
                        folder.ids.push(id);
                    }
                    _ => folders.push(Folder {
                        folder_id,
                        newest: modified_ns,
                        ids: vec![id],
                    }),
                }
            }
            Ok((folders, total.max(0) as u64))
        })?;

        folders.sort_by_key(|folder| (std::cmp::Reverse(folder.newest), folder.folder_id));
        Ok(Plan {
            background: folders
                .into_iter()
                .map(|mut folder| {
                    // The order the files were found in.
                    folder.ids.sort_unstable();
                    FolderJobs {
                        folder_id: folder.folder_id,
                        ids: folder.ids.into(),
                    }
                })
                .collect(),
            total,
        })
    }
}

fn progress(state: &State) -> Progress {
    Progress {
        done: state.total.saturating_sub(state.queued + state.in_flight),
        total: state.total,
    }
}

/// The folder being looked at goes ahead of the rest of the library.
fn bring_current_folder_first(state: &mut State) {
    let Some(current) = state.current_folder else {
        return;
    };
    let found = state
        .background
        .iter()
        .position(|folder| folder.folder_id == current);
    if let Some(position) = found
        && position > 0
        && let Some(folder) = state.background.remove(position)
    {
        state.background.push_front(folder);
    }
}

/// The camera's name as people say it. Makers' names are often repeated at
/// the start of the model ("Canon" and "Canon EOS 5D"), or written out in
/// full ("NIKON CORPORATION" and "NIKON D750").
fn camera_name(make: Option<&str>, model: Option<&str>) -> Option<String> {
    match (make, model) {
        (Some(make), Some(model)) => {
            let first_word = make.split_whitespace().next().unwrap_or(make);
            let repeats = model.to_lowercase().starts_with(&first_word.to_lowercase());
            Some(if repeats {
                model.to_owned()
            } else {
                format!("{make} {model}")
            })
        }
        (Some(only), None) | (None, Some(only)) => Some(only.to_owned()),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests;
