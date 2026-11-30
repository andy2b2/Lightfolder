//! Thumbnails: made in the background, the tiles on screen first, and kept
//! in the thumbnail cache so that none is ever made twice (v1 plan,
//! section 8).
//!
//! Work is done in this order: tiles on screen now, tiles just off screen,
//! the folder being looked at, then every other folder, newest first. Each
//! time the window says what it is showing, the first two lists are
//! replaced, so tiles that have scrolled away stop being worked on.

pub mod cache;
pub mod picture;
mod quick_jpeg;

use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rusqlite::OptionalExtension;
use serde::Serialize;

use crate::Result;
use crate::disk::{self, Disk, Opened, RealDisk};
use crate::library::Library;
use crate::media::{MediaKind, is_common_photo};
use cache::{CacheLag, ThumbCache};
use picture::{LargePictures, MakeError, make_thumbnail};

/// The window is told about finished thumbnails in batches, this often at
/// most, while there are more on the way.
const SEND_INTERVAL: Duration = Duration::from_millis(30);
/// How often the count of thumbnails made is passed on.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// The most tiles one request may name. A full screen of the smallest tiles
/// on a very large display is a few hundred.
const MOST_REQUESTED: usize = 2_000;
/// How many "last looked at" times are kept before the list is emptied.
const MOST_CHECK_TIMES: usize = 20_000;
/// How long background work holds off before looking again whether the
/// cache's disk has caught up.
const BEHIND_WAIT: Duration = Duration::from_millis(20);

/// What a tile should show in place of, or as, its thumbnail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ThumbState {
    /// The thumbnail is in the cache.
    Ready,
    /// The thumbnail is being made.
    Pending,
    /// The file could not be read as a picture.
    Failed,
    /// The file's contents are online only (OneDrive, iCloud). It is never
    /// opened, because that would download it.
    Cloud,
    /// A kind of file that has no thumbnails yet: videos, iPhone HEIC
    /// photos, and camera RAW files.
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThumbInfo {
    pub id: u32,
    pub state: ThumbState,
    /// Different for each thumbnail an item has had, so the window can tell
    /// a remade thumbnail from the old one. 0 unless `state` is `Ready`.
    pub version: u64,
    /// Goes up with every answer and every piece of news. An answer to
    /// `request` and the news that a thumbnail has finished travel to the
    /// window by different routes and can arrive in either order; of two
    /// things said about one item, the one with the higher number is the
    /// newer.
    pub seq: u64,
}

/// How far the background work has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// Photos that need nothing more done.
    pub done: u64,
    /// Photos of a kind that can have a thumbnail.
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThumbEvent {
    /// Tiles the window is showing have something new to show.
    Changed(Vec<ThumbInfo>),
    Progress(Progress),
}

/// Called from the thumbnail threads.
pub type ThumbListener = Arc<dyn Fn(ThumbEvent) + Send + Sync>;

pub struct ThumbnailerOptions {
    /// How many thumbnails are made at once in the background.
    pub workers: usize,
    /// Extra threads that only ever work on the tiles the window is
    /// showing, so that a screenful uses every processor.
    pub(crate) tile_workers: usize,
    /// Whether to work through the whole library when no tile is waiting.
    pub background: bool,
    pub(crate) disk: Arc<dyn Disk>,
    /// While the library keeps changing (a scan is running), the list of
    /// background work is redrawn this often at most.
    pub(crate) replan_after: Duration,
    /// A file found to be cloud-only, or of a kind without thumbnails, is
    /// not looked at again for this long.
    pub(crate) recheck_after: Duration,
}

impl ThumbnailerOptions {
    pub fn with_workers(mut self, workers: usize) -> Self {
        self.workers = workers.max(1);
        self
    }

    /// Only the tiles the window asks for are worked on.
    pub fn without_background(mut self) -> Self {
        self.background = false;
        self
    }
}

impl Default for ThumbnailerOptions {
    fn default() -> Self {
        // Background work leaves one processor for the window, so scrolling
        // stays smooth. Tiles on screen get that one as well: the sooner
        // they are done, the sooner the window has nothing to wait for.
        let processors = thread::available_parallelism().map_or(2, |count| count.get());
        ThumbnailerOptions {
            workers: processors.saturating_sub(1).clamp(1, 16),
            tile_workers: 1,
            background: true,
            disk: Arc::new(RealDisk),
            replan_after: Duration::from_secs(1),
            recheck_after: Duration::from_secs(3),
        }
    }
}

/// The longest that each step of making one thumbnail has taken so far, in
/// milliseconds. When thumbnails come slowly, this says where the time
/// went: the disk the photos are on, the work on the picture, or the disk
/// the cache is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SlowestSteps {
    /// Looking the item up in the index and in the cache.
    pub finding_ms: u64,
    /// Opening the photo's file, which includes checking that it is not
    /// cloud-only.
    pub opening_ms: u64,
    /// Reading the photo and making the small picture from it.
    pub making_ms: u64,
    /// Handing the small picture to the cache. It is written into the
    /// cache's file afterwards, so this is only long when the writing has
    /// fallen far behind.
    pub saving_ms: u64,
}

/// Where `SlowestSteps` is kept, in microseconds.
#[derive(Default)]
struct StepTimes {
    finding: AtomicU64,
    opening: AtomicU64,
    making: AtomicU64,
    saving: AtomicU64,
}

/// Notes how long a step took since `*since`, and starts timing the next.
fn note_step(slowest: &AtomicU64, since: &mut Instant) {
    let now = Instant::now();
    let micros = u64::try_from(now.duration_since(*since).as_micros()).unwrap_or(u64::MAX);
    slowest.fetch_max(micros, Ordering::Relaxed);
    *since = now;
}

pub struct Thumbnailer {
    library: Arc<Library>,
    cache: ThumbCache,
    listener: ThumbListener,
    options: ThumbnailerOptions,
    large: LargePictures,
    step_times: StepTimes,
    state: Mutex<State>,
    /// Wakes the worker threads when there is something to do.
    work: Condvar,
    /// Wakes `wait_until_idle` when there is nothing left to do.
    idle: Condvar,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

struct State {
    /// Tiles on screen, then tiles just off screen, still to be worked on.
    visible: VecDeque<u32>,
    nearby: VecDeque<u32>,
    /// What the window was last told about each tile it is showing.
    shown: HashMap<u32, ThumbInfo>,
    /// The `seq` of the last thing the window was told.
    told: u64,
    current_folder: Option<i64>,

    /// The rest of the library, a folder at a time, newest folder first.
    background: VecDeque<FolderJobs>,
    /// Every item still in `background`.
    waiting: HashSet<u32>,
    total: u64,
    /// Goes up each time the library changes; `planned_version` is the
    /// value `background` was last drawn up for.
    library_version: u64,
    planned_version: u64,
    planning: bool,
    last_planned: Option<Instant>,

    in_progress: HashSet<u32>,
    /// Workers that are busy, whether making a thumbnail or planning.
    busy: usize,
    /// Items found cloud-only since the app started.
    cloud: HashSet<u32>,
    /// Items whose files could not be read since the library last changed.
    unreadable: HashSet<u32>,
    /// When cloud-only items and items without thumbnails were last looked at.
    checked: HashMap<u32, Instant>,

    outbox: Vec<ThumbInfo>,
    last_sent: Instant,
    last_progress: Instant,
    stop: bool,
}

struct FolderJobs {
    folder_id: i64,
    ids: VecDeque<u32>,
}

enum Next {
    Item(u32),
    Plan(u64),
    Wait(Option<Duration>),
}

enum Outcome {
    /// The item has left the index.
    Gone,
    Ready(u64),
    Failed,
    Cloud,
    Unsupported,
    /// The file could not be read. Nothing is recorded, so it is tried
    /// again after the library next changes.
    Unreadable,
}

struct Plan {
    background: VecDeque<FolderJobs>,
    waiting: HashSet<u32>,
    total: u64,
}

struct ItemFile {
    name: String,
    kind: MediaKind,
    size: i64,
    modified_ns: i64,
    path: PathBuf,
}

impl Thumbnailer {
    /// Opens the thumbnail cache at `cache_path` and starts the worker
    /// threads.
    pub fn open(
        library: Arc<Library>,
        cache_path: &Path,
        listener: ThumbListener,
        options: ThumbnailerOptions,
    ) -> Result<Arc<Thumbnailer>> {
        let cache = ThumbCache::open(cache_path, &library.index_id()?)?;
        let now = Instant::now();
        let thumbnailer = Arc::new(Thumbnailer {
            library,
            cache,
            listener,
            large: LargePictures::default(),
            step_times: StepTimes::default(),
            state: Mutex::new(State {
                visible: VecDeque::new(),
                nearby: VecDeque::new(),
                shown: HashMap::new(),
                told: 0,
                current_folder: None,
                background: VecDeque::new(),
                waiting: HashSet::new(),
                total: 0,
                library_version: 1,
                planned_version: 0,
                planning: false,
                last_planned: None,
                in_progress: HashSet::new(),
                busy: 0,
                cloud: HashSet::new(),
                unreadable: HashSet::new(),
                checked: HashMap::new(),
                outbox: Vec::new(),
                last_sent: now,
                last_progress: now,
                stop: false,
            }),
            work: Condvar::new(),
            idle: Condvar::new(),
            workers: Mutex::new(Vec::new()),
            options,
        });

        let mut workers = thumbnailer.workers.lock().unwrap();
        let general = thumbnailer.options.workers.max(1);
        for number in 0..general + thumbnailer.options.tile_workers {
            let thumbnailer = thumbnailer.clone();
            let tiles_only = number >= general;
            workers.push(
                thread::Builder::new()
                    .name(format!("thumbnails-{number}"))
                    .spawn(move || thumbnailer.run_worker(tiles_only))?,
            );
        }
        drop(workers);
        Ok(thumbnailer)
    }

    /// Says which tiles the window is showing (`visible`), which are just
    /// off screen (`nearby`), and which folder is open, if one is. Returns
    /// what each of those tiles should show now. Thumbnails still to be
    /// made are started, the visible ones first, and announced through the
    /// listener as they finish. Whatever was asked for last time and is not
    /// asked for again is dropped.
    ///
    /// Items that are no longer in the index are left out of the answer.
    pub fn request(
        &self,
        visible: &[u32],
        nearby: &[u32],
        folder: Option<i64>,
    ) -> Result<Vec<ThumbInfo>> {
        let ids: Vec<u32> = visible
            .iter()
            .chain(nearby)
            .copied()
            .take(MOST_REQUESTED)
            .collect();

        // Held throughout, so that a thumbnail finishing meanwhile is either
        // in this answer or announced after it.
        let mut state = self.lock();
        let names = self.library.index.read(|connection| {
            let mut find = connection
                .prepare_cached("SELECT name, size, modified_ns FROM items WHERE id = ?1")?;
            ids.iter()
                .map(|id| {
                    find.query_row([id], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, i64>(2)?,
                        ))
                    })
                    .optional()
                })
                .collect::<rusqlite::Result<Vec<_>>>()
        })?;
        let made = self.cache.lookup(&ids)?;

        state.visible.clear();
        state.nearby.clear();
        state.shown.clear();
        state.outbox.clear();
        if state.current_folder != folder {
            state.current_folder = folder;
            bring_current_folder_first(&mut state);
        }
        if state.checked.len() > MOST_CHECK_TIMES {
            state.checked.clear();
        }

        let now = Instant::now();
        let recheck_after = self.options.recheck_after;
        state.told += 1;
        let seq = state.told;
        let mut answer = Vec::with_capacity(ids.len());
        for (position, &id) in ids.iter().enumerate() {
            let Some((name, size, modified_ns)) = &names[position] else {
                continue;
            };
            if state.shown.contains_key(&id) {
                continue;
            }
            let looked_at_lately = state
                .checked
                .get(&id)
                .is_some_and(|at| now.duration_since(*at) < recheck_after);
            let up_to_date = made[position]
                .filter(|made| made.size == *size && made.modified_ns == *modified_ns);

            let (thumb_state, version, needs_work) = if !is_common_photo(name) {
                // Nothing to make, but the file may be cloud-only, which
                // the tile shows.
                let thumb_state = if state.cloud.contains(&id) {
                    ThumbState::Cloud
                } else {
                    ThumbState::Unsupported
                };
                (thumb_state, 0, !looked_at_lately)
            } else if let Some(made) = up_to_date {
                if made.ok {
                    (ThumbState::Ready, made.made_at_ms as u64, false)
                } else {
                    (ThumbState::Failed, 0, false)
                }
            } else if state.cloud.contains(&id) {
                // Looked at again now and then: the thumbnail is made once
                // the file is on this computer.
                (ThumbState::Cloud, 0, !looked_at_lately)
            } else if state.unreadable.contains(&id) {
                (ThumbState::Failed, 0, false)
            } else {
                (ThumbState::Pending, 0, true)
            };

            let info = ThumbInfo {
                id,
                state: thumb_state,
                version,
                seq,
            };
            state.shown.insert(id, info);
            answer.push(info);
            if needs_work && !state.in_progress.contains(&id) {
                if position < visible.len() {
                    state.visible.push_back(id);
                } else {
                    state.nearby.push_back(id);
                }
            }
        }
        drop(state);
        self.work.notify_all();
        Ok(answer)
    }

    /// An item's thumbnail as JPEG bytes, if it has one.
    pub fn picture(&self, id: u32) -> Result<Option<Vec<u8>>> {
        self.cache.picture(id)
    }

    /// Must be called whenever the library changes: folders added or
    /// removed, or a scan finding more files. The background work is drawn
    /// up again, and thumbnails of items that are gone are dropped.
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

    /// For speed measurements.
    pub fn slowest_steps(&self) -> SlowestSteps {
        let ms = |micros: &AtomicU64| micros.load(Ordering::Relaxed) / 1000;
        SlowestSteps {
            finding_ms: ms(&self.step_times.finding),
            opening_ms: ms(&self.step_times.opening),
            making_ms: ms(&self.step_times.making),
            saving_ms: ms(&self.step_times.saving),
        }
    }

    /// For speed measurements.
    pub fn cache_lag(&self) -> CacheLag {
        self.cache.lag()
    }

    /// Waits until every thumbnail that can be made has been made and
    /// written into the cache. For tests and speed measurements.
    pub fn wait_until_idle(&self) {
        let state = self.lock();
        let state = self
            .idle
            .wait_while(state, |state| !self.is_idle(state))
            .unwrap();
        drop(state);
        self.cache.flush();
    }

    /// Stops the worker threads once each has finished the thumbnail it is
    /// on, and waits for them.
    pub fn shutdown(&self) {
        self.lock().stop = true;
        self.work.notify_all();
        let workers = std::mem::take(&mut *self.workers.lock().unwrap());
        for worker in workers {
            let _ = worker.join();
        }
        // What was made must not be lost by closing the app.
        self.cache.flush();
        self.idle.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn is_idle(&self, state: &State) -> bool {
        if state.stop {
            return true;
        }
        let tiles_done = state.busy == 0 && state.visible.is_empty() && state.nearby.is_empty();
        let background_done = !self.options.background
            || (state.planned_version == state.library_version && state.background.is_empty());
        tiles_done && background_done
    }

    fn run_worker(&self, tiles_only: bool) {
        disk::forbid_downloads_on_this_thread();
        let mut state = self.lock();
        loop {
            if state.stop {
                return;
            }
            match self.next_job(&mut state, tiles_only) {
                Next::Item(id) => {
                    drop(state);
                    let outcome = self.make(id);
                    state = self.lock();
                    let events = self.finished(&mut state, id, outcome);
                    if !events.is_empty() {
                        drop(state);
                        for event in events {
                            (self.listener)(event);
                        }
                        state = self.lock();
                    }
                }
                Next::Plan(version) => {
                    drop(state);
                    let plan = self.plan();
                    state = self.lock();
                    if let Ok(plan) = plan {
                        state.background = plan.background;
                        state.waiting = plan.waiting;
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
                    (self.listener)(ThumbEvent::Progress(progress));
                    state = self.lock();
                }
                Next::Wait(how_long) => {
                    picture::release_room();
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

    /// Picks what a free worker should do: a tile on screen, else a tile
    /// just off screen, else the background work.
    fn next_job(&self, state: &mut State, tiles_only: bool) -> Next {
        while let Some(id) = state
            .visible
            .pop_front()
            .or_else(|| state.nearby.pop_front())
        {
            if state.in_progress.insert(id) {
                state.busy += 1;
                return Next::Item(id);
            }
        }
        if tiles_only || !self.options.background {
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

        // When the cache's disk cannot keep up, the background holds off,
        // so that what has been made does not pile up in memory. Tiles on
        // screen were dealt with above and carry on.
        if !state.background.is_empty() && self.cache.is_behind() {
            return Next::Wait(Some(wait.map_or(BEHIND_WAIT, |wait| wait.min(BEHIND_WAIT))));
        }

        while let Some(folder) = state.background.front_mut() {
            match folder.ids.pop_front() {
                None => {
                    state.background.pop_front();
                }
                // Skipped if a tile request got there first.
                Some(id) => {
                    if state.waiting.contains(&id) && state.in_progress.insert(id) {
                        state.busy += 1;
                        return Next::Item(id);
                    }
                }
            }
        }
        Next::Wait(wait)
    }

    /// Records how a job ended and returns what the listener should hear.
    fn finished(&self, state: &mut State, id: u32, outcome: Outcome) -> Vec<ThumbEvent> {
        let now = Instant::now();
        state.in_progress.remove(&id);
        state.busy -= 1;
        let was_waiting = state.waiting.remove(&id);

        let told = match outcome {
            Outcome::Gone => None,
            Outcome::Ready(version) => Some((ThumbState::Ready, version)),
            Outcome::Failed | Outcome::Unreadable => Some((ThumbState::Failed, 0)),
            Outcome::Cloud => Some((ThumbState::Cloud, 0)),
            Outcome::Unsupported => Some((ThumbState::Unsupported, 0)),
        };
        match outcome {
            Outcome::Cloud => {
                state.cloud.insert(id);
                state.checked.insert(id, now);
            }
            Outcome::Unsupported => {
                state.cloud.remove(&id);
                state.checked.insert(id, now);
            }
            Outcome::Unreadable => {
                state.cloud.remove(&id);
                state.unreadable.insert(id);
            }
            Outcome::Gone | Outcome::Ready(_) | Outcome::Failed => {
                state.cloud.remove(&id);
            }
        }

        if let Some((thumb_state, version)) = told
            && let Some(shown) = state.shown.get(&id)
            && (shown.state, shown.version) != (thumb_state, version)
        {
            state.told += 1;
            let info = ThumbInfo {
                id,
                state: thumb_state,
                version,
                seq: state.told,
            };
            state.shown.insert(id, info);
            state.outbox.push(info);
        }

        let mut events = Vec::new();
        let no_more_tiles = state.visible.is_empty() && state.nearby.is_empty();
        if !state.outbox.is_empty()
            && (no_more_tiles || now.duration_since(state.last_sent) >= SEND_INTERVAL)
        {
            events.push(ThumbEvent::Changed(std::mem::take(&mut state.outbox)));
            state.last_sent = now;
        }
        if was_waiting
            && (state.waiting.is_empty()
                || now.duration_since(state.last_progress) >= PROGRESS_INTERVAL)
        {
            events.push(ThumbEvent::Progress(progress(state)));
            state.last_progress = now;
        }
        events
    }

    /// Does the work for one item: makes its thumbnail if it can have one
    /// and has none, and otherwise only finds out what its tile should show.
    fn make(&self, id: u32) -> Outcome {
        let mut since = Instant::now();
        let Ok(Some(item)) = self.item_file(id) else {
            return Outcome::Gone;
        };
        if item.kind != MediaKind::Photo || !is_common_photo(&item.name) {
            return match self.options.disk.is_cloud_only(&item.path) {
                Ok(true) => Outcome::Cloud,
                _ => Outcome::Unsupported,
            };
        }
        if let Ok(found) = self.cache.lookup(&[id])
            && let Some(made) = found[0]
            && made.size == item.size
            && made.modified_ns == item.modified_ns
        {
            return if made.ok {
                Outcome::Ready(made.made_at_ms as u64)
            } else {
                Outcome::Failed
            };
        }

        note_step(&self.step_times.finding, &mut since);
        let file = match self.options.disk.open(&item.path) {
            Ok(Opened::File(file)) => file,
            Ok(Opened::CloudOnly) => return Outcome::Cloud,
            Err(_) => return Outcome::Unreadable,
        };
        note_step(&self.step_times.opening, &mut since);
        // A damaged file must not be able to take the app down with it.
        let made = panic::catch_unwind(AssertUnwindSafe(|| make_thumbnail(file, &self.large)));
        note_step(&self.step_times.making, &mut since);
        let jpeg = match made {
            Ok(Ok(jpeg)) => Some(jpeg),
            Ok(Err(MakeError::Disk(error))) => {
                return if disk::download_was_refused(&error) {
                    Outcome::Cloud
                } else {
                    Outcome::Unreadable
                };
            }
            Ok(Err(MakeError::Picture(_))) | Err(_) => None,
        };
        let ok = jpeg.is_some();
        let saved = self.cache.save(id, item.size, item.modified_ns, jpeg);
        note_step(&self.step_times.saving, &mut since);
        match saved {
            Ok(made_at_ms) if ok => Outcome::Ready(made_at_ms as u64),
            Ok(_) => Outcome::Failed,
            Err(_) => Outcome::Unreadable,
        }
    }

    fn item_file(&self, id: u32) -> Result<Option<ItemFile>> {
        self.library.index.read(|connection| {
            connection
                .prepare_cached(
                    "SELECT items.name, items.kind, items.size, items.modified_ns,
                            folders.rel_path, library_folders.path
                     FROM items
                     JOIN folders ON folders.id = items.folder_id
                     JOIN library_folders ON library_folders.id = folders.library_folder_id
                     WHERE items.id = ?1",
                )?
                .query_row([id], |row| {
                    let name: String = row.get(0)?;
                    let rel_path: String = row.get(4)?;
                    let mut path = PathBuf::from(row.get::<_, String>(5)?);
                    path.extend(rel_path.split('/').filter(|part| !part.is_empty()));
                    path.push(&name);
                    Ok(ItemFile {
                        name,
                        kind: MediaKind::from_index_value(row.get(1)?),
                        size: row.get(2)?,
                        modified_ns: row.get(3)?,
                        path,
                    })
                })
                .optional()
        })
    }

    /// Draws up the background work: every photo that can have a thumbnail
    /// and has none that is up to date, grouped by folder, the folder with
    /// the newest file first. Thumbnails of items that have left the index
    /// are dropped from the cache.
    fn plan(&self) -> Result<Plan> {
        // The cache is read first. An item added in between is then merely
        // planned for; read the other way round, its new thumbnail could be
        // taken for one whose item had gone.
        let made = self.cache.everything()?;
        let mut orphans: HashSet<u32> = made.keys().copied().collect();

        struct Folder {
            newest: i64,
            ids: VecDeque<u32>,
        }
        let mut folders: HashMap<i64, Folder> = HashMap::new();
        let mut total = 0u64;
        self.library.index.read(|connection| {
            let mut all = connection.prepare(
                "SELECT id, folder_id, name, kind, size, modified_ns FROM items ORDER BY id",
            )?;
            let mut rows = all.query([])?;
            while let Some(row) = rows.next()? {
                let Ok(id) = u32::try_from(row.get::<_, i64>(0)?) else {
                    continue;
                };
                orphans.remove(&id);
                let kind = MediaKind::from_index_value(row.get(3)?);
                if kind != MediaKind::Photo || !is_common_photo(row.get_ref(2)?.as_str()?) {
                    continue;
                }
                total += 1;
                let size: i64 = row.get(4)?;
                let modified_ns: i64 = row.get(5)?;
                let folder = folders.entry(row.get(1)?).or_insert(Folder {
                    newest: i64::MIN,
                    ids: VecDeque::new(),
                });
                folder.newest = folder.newest.max(modified_ns);
                if made.get(&id) != Some(&(size, modified_ns)) {
                    folder.ids.push_back(id);
                }
            }
            Ok(())
        })?;
        self.cache.forget(orphans.into_iter().collect())?;

        let mut folders: Vec<(i64, Folder)> = folders
            .into_iter()
            .filter(|(_, folder)| !folder.ids.is_empty())
            .collect();
        folders.sort_by_key(|(folder_id, folder)| (std::cmp::Reverse(folder.newest), *folder_id));
        let waiting = folders
            .iter()
            .flat_map(|(_, folder)| folder.ids.iter().copied())
            .collect();
        Ok(Plan {
            background: folders
                .into_iter()
                .map(|(folder_id, folder)| FolderJobs {
                    folder_id,
                    ids: folder.ids,
                })
                .collect(),
            waiting,
            total,
        })
    }
}

fn progress(state: &State) -> Progress {
    Progress {
        done: state.total.saturating_sub(state.waiting.len() as u64),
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

#[cfg(test)]
mod tests;
