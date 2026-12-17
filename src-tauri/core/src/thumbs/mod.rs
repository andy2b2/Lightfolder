//! Thumbnails: made in the background, the tiles on screen first, and kept
//! in the thumbnail cache so that none is ever made twice (v1 plan,
//! section 8).
//!
//! Work is done in this order: tiles on screen now, tiles just off screen,
//! the rest of the folder being looked at, then every other folder, newest
//! first. Each time the window says what it is showing, the first two lists
//! are replaced, and a tile that has scrolled away is dropped before a file
//! is opened for it. Background work runs behind the window and gives way
//! when a tile on screen, or the open photo, is waiting. The backlog does
//! not hold the lock the window needs while it reads the index.
//!
//! Videos are worked through in the same order but in a line of their own,
//! two at a time, so that slow ones never hold up the photos (see `video`).

pub mod animation;
pub use animation::Film;
pub mod cache;
mod giant;
pub mod picture;
mod quick_jpeg;
pub mod video;
mod window;

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufReader, Read, Seek};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rusqlite::{OptionalExtension, params_from_iter};
use serde::Serialize;

use crate::Result;
use crate::disk::{self, Disk, Opened, RealDisk};
use crate::library::Library;
use crate::media::{MediaKind, needs_helper};
use crate::metadata::{Reader, Zone};
use crate::pace::{self, Pace};
use cache::{CacheLag, Made, ThumbCache};
use picture::{LargePictures, MakeError, make_thumbnail_shown, urgent_work_pending, with_urgent};
use video::{VideoError, VideoHelper};

/// The window is told about finished thumbnails in batches, this often at
/// most, while there are more on the way.
const SEND_INTERVAL: Duration = Duration::from_millis(150);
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
/// How many videos are worked on at once (v1 plan, section 8).
const VIDEOS_AT_ONCE: usize = 2;

/// What a tile should show in place of, or as, its thumbnail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ThumbState {
    /// The thumbnail is in the cache.
    Ready,
    /// The thumbnail is in the cache, and the file's contents have since
    /// become online only. The tile keeps its thumbnail and gains a small
    /// cloud, so the two can be told apart. Found out from the file's
    /// marks alone; the file is never opened.
    ReadyCloud,
    /// The thumbnail is being made.
    Pending,
    /// The file could not be read as a picture, or no frame could be had
    /// from the video.
    Failed,
    /// The picture is too large to open with the memory this computer
    /// has.
    TooLarge,
    /// The file's contents are online only (OneDrive, iCloud). It is never
    /// opened, because that would download it.
    Cloud,
    /// A file that cannot have a thumbnail as things stand: a video, an
    /// iPhone HEIC photo or another kind that the helper program opens,
    /// when the helper is missing.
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
    /// Whether the file is a moving picture (an animated GIF, WebP or
    /// PNG) small enough for the grid to play in its tile, from
    /// `Thumbnailer::film`. Only ever true when `state` is `Ready`.
    pub animated: bool,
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
    /// Photos and videos that need nothing more done.
    pub done: u64,
    /// Photos and videos of a kind that can have a thumbnail.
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
    /// The program that opens videos. Without it videos have no thumbnails.
    pub(crate) video: Option<Arc<VideoHelper>>,
    pub(crate) disk: Arc<dyn Disk>,
    /// While the library keeps changing (a scan is running), the list of
    /// background work is redrawn this often at most.
    pub(crate) replan_after: Duration,
    /// A file found to be cloud-only, or of a kind without thumbnails, is
    /// not looked at again for this long.
    pub(crate) recheck_after: Duration,
    /// For tests: from what size a picture counts as a giant, and the
    /// most memory one picture may take, both in bytes. Otherwise decided
    /// from this computer's memory.
    pub(crate) picture_limits: Option<(u64, u64)>,
    /// The allowance shared with scans and reading details. Without it,
    /// this pool runs as many workers as `workers` says, which is what the
    /// speed checks measure.
    pub(crate) pace: Option<Arc<Pace>>,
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

    /// Videos get thumbnails, made by the helper program at `program`.
    pub fn with_video_helper(mut self, program: impl Into<PathBuf>) -> Self {
        self.video = Some(Arc::new(VideoHelper::new(program)));
        self
    }

    /// Shares the window's allowance. Background thumbnails then stay
    /// within it, and a picture takes no more memory than it allows.
    /// Tiles on screen keep the one thread they already had.
    pub fn with_pace(mut self, pace: Arc<Pace>) -> Self {
        self.pace = Some(pace);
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
            video: None,
            disk: Arc::new(RealDisk),
            replan_after: Duration::from_secs(1),
            recheck_after: Duration::from_secs(3),
            picture_limits: None,
            pace: None,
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
    films: Films,
    /// The last few pictures made for the full-window view, so that
    /// stepping back to one does not make it again.
    windows: Mutex<VecDeque<KeptWindow>>,
    step_times: StepTimes,
    state: Mutex<State>,
    /// Wakes the worker threads when there is something to do.
    work: Condvar,
    /// Wakes `wait_until_idle` when there is nothing left to do.
    idle: Condvar,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

/// What a kept film is named by: its item, and the file's size and
/// modified time, so that a changed file gets a new film.
type FilmKey = (u32, i64, i64);

/// What the full-window view asked for: the item, the file's size and
/// modified time, and the size of picture asked for.
type WindowKey = (u32, i64, i64, u32, u8);

struct KeptWindow {
    key: WindowKey,
    bytes: Arc<Vec<u8>>,
    mime: &'static str,
}

/// A picture for the full-window view, or why there is not one.
pub enum WindowView {
    /// Bytes the window can show, and their type (`image/jpeg` and so on).
    Picture(window::WindowPicture),
    /// The file is online only. It was not opened.
    Cloud,
    /// Opening it would use more memory than is safe.
    TooLarge,
    /// There is nothing to show: it has gone, or it could not be read.
    Unavailable,
}

/// The films of the moving pictures played last (see `animation`).
#[derive(Default)]
struct Films {
    /// Newest last.
    kept: Mutex<VecDeque<(FilmKey, Arc<Film>)>>,
    /// Held while a film is being made.
    turn: Mutex<()>,
    /// The way to the one thread that makes films, started when the first
    /// is asked for. One thread of its own, so that the memory used on
    /// the way is used again for the next film, instead of being left
    /// with whichever of the app's many threads happened to ask.
    maker: Mutex<Option<mpsc::Sender<FilmJob>>>,
    /// The tiles last said to be playing or about to; see
    /// `Thumbnailer::film_for_tile`.
    wanted: Mutex<Vec<u32>>,
}

impl Films {
    /// About two screenfuls of playing tiles. A film is a JPEG of a few
    /// hundred kilobytes.
    const MOST_KEPT: usize = 24;

    /// More tiles than this are never said to be playing at once; the
    /// grid plays far fewer.
    const MOST_WANTED: usize = 64;

    /// Has the film thread make a film, and waits for it.
    fn make(&self, disk: &Arc<dyn Disk>, path: PathBuf) -> Option<Film> {
        let (reply, made) = mpsc::channel();
        {
            let mut maker = self
                .maker
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let job = (path, reply);
            let job = match maker.as_ref() {
                Some(maker) => match maker.send(job) {
                    Ok(()) => None,
                    // The thread has gone: start another.
                    Err(mpsc::SendError(job)) => Some(job),
                },
                None => Some(job),
            };
            if let Some(job) = job {
                let (jobs, waiting) = mpsc::channel::<FilmJob>();
                let disk = Arc::clone(disk);
                thread::Builder::new()
                    .name("films".to_owned())
                    .spawn(move || {
                        // Ends when the thumbnail maker is dropped.
                        for (path, reply) in waiting {
                            let _ = reply.send(make_film(disk.as_ref(), &path));
                        }
                    })
                    .ok()?;
                jobs.send(job).ok()?;
                *maker = Some(jobs);
            }
        }
        made.recv().ok().flatten()
    }

    fn want(&self, playing: &[u32]) {
        let mut wanted = self
            .wanted
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        wanted.clear();
        wanted.extend(playing.iter().take(Self::MOST_WANTED));
    }

    fn wants(&self, id: u32) -> bool {
        self.wanted
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains(&id)
    }

    fn kept(&self, key: FilmKey) -> Option<Arc<Film>> {
        let mut kept = self
            .kept
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let at = kept.iter().position(|(of, _)| *of == key)?;
        let found = kept.remove(at)?;
        let film = Arc::clone(&found.1);
        kept.push_back(found);
        Some(film)
    }

    fn keep(&self, key: FilmKey, film: Arc<Film>) {
        let mut kept = self
            .kept
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // An older film of the same item is of a file that has changed.
        kept.retain(|(of, _)| of.0 != key.0);
        kept.push_back((key, film));
        while kept.len() > Self::MOST_KEPT {
            kept.pop_front();
        }
    }
}

/// Reads a moving picture's file and makes its film.
fn make_film(disk: &dyn Disk, path: &Path) -> Option<Film> {
    // On a Mac, reading an online-only file on this thread now fails
    // instead of downloading it: a second lock behind the check in `open`.
    disk::forbid_downloads_on_this_thread();
    let Ok(Opened::File(file)) = disk.open(path) else {
        return None;
    };
    // Never more than a playable picture is long, whatever has become of
    // the file since it was looked at.
    let mut contents = Vec::new();
    file.take(animation::MOST_BYTES + 1)
        .read_to_end(&mut contents)
        .ok()?;
    animation::make_film(&contents)
}

/// A film to be made, and where to send it.
type FilmJob = (PathBuf, mpsc::Sender<Option<Film>>);

/// One line of work. There are two: one for videos, and one for photos and
/// everything else.
#[derive(Default)]
struct Queue {
    /// Tiles on screen, then tiles just off screen, still to be worked on.
    visible: VecDeque<u32>,
    /// The new-photo toast. One picture, made after the tiles on screen and
    /// before the rest, and not cleared when the grid asks again.
    preview: VecDeque<u32>,
    nearby: VecDeque<u32>,
    /// The rest of the library, a folder at a time, newest folder first.
    background: VecDeque<FolderJobs>,
}

impl Queue {
    fn has_tiles(&self) -> bool {
        !self.visible.is_empty() || !self.preview.is_empty() || !self.nearby.is_empty()
    }
}

/// What a worker thread takes on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Photos, wherever they are in the line, and drawing up the list of
    /// background work.
    Photos,
    /// Only the photos whose tiles the window is showing.
    PhotoTiles,
    Videos,
}

struct State {
    photos: Queue,
    videos: Queue,
    /// What the window was last told about each tile it is showing.
    shown: HashMap<u32, ThumbInfo>,
    /// Tiles from the latest request: on screen, just off it, and the toast.
    /// A job already taken that is no longer here is dropped before it opens a file.
    foreground: HashSet<u32>,
    /// The `seq` of the last thing the window was told.
    told: u64,
    current_folder: Option<i64>,

    /// Every item still in either line's `background`.
    waiting: HashSet<u32>,
    total: u64,
    /// Goes up each time the library changes; `planned_version` is the
    /// value the background work was last drawn up for.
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
    Item { id: u32, background: bool },
    Plan(u64),
    Wait(Option<Duration>),
}

enum Outcome {
    /// The item has left the index.
    Gone,
    Ready {
        version: u64,
        /// A moving picture small enough to play in its tile.
        animated: bool,
    },
    /// The thumbnail is there, and the file is now online only.
    ReadyCloud(u64),
    Failed,
    /// Too large to open with the memory this computer has.
    TooLarge,
    Cloud,
    Unsupported,
    /// The file could not be read. Nothing is recorded, so it is tried
    /// again after the library next changes.
    Unreadable,
}

struct Plan {
    photos: VecDeque<FolderJobs>,
    videos: VecDeque<FolderJobs>,
    waiting: HashSet<u32>,
    total: u64,
}

struct ItemFile {
    name: String,
    kind: MediaKind,
    size: i64,
    modified_ns: i64,
    /// How long a video lasts, if the index knows.
    length_ms: Option<u64>,
    path: PathBuf,
    /// A turn Lightfolder remembers, when it did not change the file.
    shown: Option<u8>,
}

/// Thumbnails made by versions before this one do not say whether their
/// file is a moving picture. Those of the kinds of file that can be one
/// are dropped, once, and made again in the background.
fn remake_possible_animations_once(library: &Library, cache: &ThumbCache) -> Result<()> {
    const NOTE: &str = "animations_looked_for";
    if cache.has_noted(NOTE)? {
        return Ok(());
    }
    let ids: Vec<u32> = library.index.read(|connection| {
        connection
            .prepare(
                "SELECT id FROM items
                 WHERE kind = 0 AND (name LIKE '%.gif' OR name LIKE '%.webp'
                     OR name LIKE '%.png' OR name LIKE '%.apng')",
            )?
            .query_map([], |row| row.get(0))?
            .collect()
    })?;
    cache.forget(ids)?;
    cache.note(NOTE)
}

fn spawn_thumb_worker(
    thumbnailer: &Arc<Thumbnailer>,
    workers: &mut Vec<JoinHandle<()>>,
    number: &mut usize,
    index: usize,
    role: Role,
) -> Result<()> {
    let thumbnailer = Arc::clone(thumbnailer);
    let name = *number;
    *number += 1;
    workers.push(
        thread::Builder::new()
            .name(format!("thumbnails-{name}"))
            .spawn(move || thumbnailer.run_worker(index, role))?,
    );
    Ok(())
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
        remake_possible_animations_once(&library, &cache)?;
        let now = Instant::now();
        let thumbnailer = Arc::new(Thumbnailer {
            library,
            cache,
            listener,
            large: {
                let large = match options.picture_limits {
                    Some((giant, most_memory)) => LargePictures::with_limits(giant, most_memory),
                    None => LargePictures::default(),
                };
                match &options.pace {
                    Some(pace) => large.limited_by(Arc::clone(pace)),
                    None => large,
                }
            },
            films: Films::default(),
            windows: Mutex::new(VecDeque::new()),
            step_times: StepTimes::default(),
            state: Mutex::new(State {
                photos: Queue::default(),
                videos: Queue::default(),
                shown: HashMap::new(),
                foreground: HashSet::new(),
                told: 0,
                current_folder: None,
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
        // With an allowance, start enough threads that raising it can use
        // them. Without one, start exactly the number asked for.
        let general = match &thumbnailer.options.pace {
            Some(pace) => pace.max_processors(),
            None => thumbnailer.options.workers.max(1),
        };
        let tiles = thumbnailer.options.tile_workers;
        let videos = if thumbnailer.options.video.is_some() {
            VIDEOS_AT_ONCE
        } else {
            0
        };
        let mut number = 0;
        for index in 0..general {
            spawn_thumb_worker(&thumbnailer, &mut workers, &mut number, index, Role::Photos)?;
        }
        for index in 0..tiles {
            spawn_thumb_worker(
                &thumbnailer,
                &mut workers,
                &mut number,
                index,
                Role::PhotoTiles,
            )?;
        }
        for index in 0..videos {
            spawn_thumb_worker(&thumbnailer, &mut workers, &mut number, index, Role::Videos)?;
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
        // in this answer or announced after it. The reads are one query
        // each, not one per tile: a screenful must not keep the workers,
        // or the next scroll, waiting on the index.
        let mut state = self.lock();
        let names = item_facts(&self.library, &ids)?;
        let made = self.cache.lookup(&ids)?;

        let State { photos, videos, .. } = &mut *state;
        for queue in [photos, videos] {
            queue.visible.clear();
            queue.nearby.clear();
        }
        // The toast's picture is not a tile on screen. Keep telling the
        // window about it when it finishes, and leave it in the line.
        let preview_ids: Vec<u32> = state
            .photos
            .preview
            .iter()
            .chain(state.videos.preview.iter())
            .copied()
            .collect();
        let kept: Vec<ThumbInfo> = preview_ids
            .iter()
            .filter_map(|id| state.shown.get(id).copied())
            .collect();
        state.shown.clear();
        for info in kept {
            state.shown.insert(info.id, info);
        }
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
            let Some((name, size, modified_ns, kind)) = names.get(&id) else {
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

            let animated = up_to_date.is_some_and(|made| made.ok && made.animated)
                && !state.cloud.contains(&id);
            let (thumb_state, version, needs_work) = if !self.can_have_thumbnail(name, *kind) {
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
                    // The thumbnail is shown at once. For a tile on screen,
                    // the file's marks are looked at now and then, to say
                    // whether its contents have gone online only.
                    let thumb_state = if state.cloud.contains(&id) {
                        ThumbState::ReadyCloud
                    } else {
                        ThumbState::Ready
                    };
                    let on_screen = position < visible.len();
                    (
                        thumb_state,
                        made.made_at_ms as u64,
                        on_screen && !looked_at_lately,
                    )
                } else if made.too_large_bytes == 0 {
                    (ThumbState::Failed, 0, false)
                } else if self.is_still_too_large(&made) {
                    (ThumbState::TooLarge, 0, false)
                } else {
                    // Too large for the computer that tried it, and not
                    // for this one.
                    (ThumbState::Pending, 0, true)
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
                animated: animated && thumb_state == ThumbState::Ready,
                seq,
            };
            state.shown.insert(id, info);
            answer.push(info);
            if needs_work && !state.in_progress.contains(&id) {
                let queue = if self.is_for_video_workers(*kind) {
                    &mut state.videos
                } else {
                    &mut state.photos
                };
                if position < visible.len() {
                    queue.visible.push_back(id);
                } else {
                    queue.nearby.push_back(id);
                }
            }
        }
        note_foreground(&mut state);
        drop(state);
        self.work.notify_all();
        Ok(answer)
    }

    /// What the new-photo toast should show for one file.
    ///
    /// A file that is online only is never opened, and it is not put in the
    /// line of work: opening it would download it. A thumbnail already in
    /// the cache is used as it is. A photo that is on this computer and has
    /// none yet is made after the tiles on screen, without clearing that line.
    pub fn preview(&self, id: u32) -> Result<ThumbInfo> {
        let Some(item) = self.item_file(id)? else {
            return Ok(self.say(id, ThumbState::Failed, 0, false));
        };
        let found = self.cache.lookup(&[id])?;
        let same = found
            .into_iter()
            .next()
            .flatten()
            .filter(|made| made.size == item.size && made.modified_ns == item.modified_ns);
        // The file's marks only. If that cannot be told, do not open it.
        let cloud = self.options.disk.is_cloud_only(&item.path).unwrap_or(true);
        if cloud {
            return Ok(match same.filter(|made| made.ok) {
                Some(made) => self.say(id, ThumbState::ReadyCloud, made.made_at_ms as u64, false),
                None => self.say(id, ThumbState::Cloud, 0, false),
            });
        }
        if let Some(made) = same {
            if made.ok {
                return Ok(self.say(id, ThumbState::Ready, made.made_at_ms as u64, made.animated));
            }
            if made.too_large_bytes == 0 {
                return Ok(self.say(id, ThumbState::Failed, 0, false));
            }
            if self.is_still_too_large(&made) {
                return Ok(self.say(id, ThumbState::TooLarge, 0, false));
            }
        }
        if !self.can_have_thumbnail(&item.name, item.kind) {
            return Ok(self.say(id, ThumbState::Unsupported, 0, false));
        }
        Ok(self.enqueue_preview(id, self.is_for_video_workers(item.kind)))
    }

    /// Records one answer for the toast and remembers it, so a later finish
    /// can replace it. Does not open the file.
    fn say(&self, id: u32, thumb_state: ThumbState, version: u64, animated: bool) -> ThumbInfo {
        let mut state = self.lock();
        if matches!(thumb_state, ThumbState::Cloud | ThumbState::ReadyCloud) {
            state.cloud.insert(id);
        }
        state.told += 1;
        let info = ThumbInfo {
            id,
            state: thumb_state,
            version,
            animated: animated && thumb_state == ThumbState::Ready,
            seq: state.told,
        };
        state.shown.insert(id, info);
        info
    }

    fn enqueue_preview(&self, id: u32, video: bool) -> ThumbInfo {
        let mut state = self.lock();
        let queued = |queue: &Queue| {
            queue.preview.contains(&id) || queue.visible.contains(&id) || queue.nearby.contains(&id)
        };
        let already =
            state.in_progress.contains(&id) || queued(&state.photos) || queued(&state.videos);
        if !already {
            let queue = if video {
                &mut state.videos
            } else {
                &mut state.photos
            };
            queue.preview.push_back(id);
            state.foreground.insert(id);
        }
        state.told += 1;
        let info = ThumbInfo {
            id,
            state: ThumbState::Pending,
            version: 0,
            animated: false,
            seq: state.told,
        };
        state.shown.insert(id, info);
        drop(state);
        self.work.notify_all();
        info
    }

    /// An item's thumbnail as JPEG bytes, if it has one.
    pub fn picture(&self, id: u32) -> Result<Option<Vec<u8>>> {
        self.cache.picture(id)
    }

    /// The picture to show for one photo in the full-window view.
    ///
    /// A file that is online only is never opened: that would download it.
    /// A video is not opened either; the window shows its thumbnail.
    pub fn for_the_window(&self, id: u32, side: u32) -> Result<WindowView> {
        // Ahead of the backlog, including a picture that is already open.
        with_urgent(|| self.open_for_the_window(id, side))
    }

    fn open_for_the_window(&self, id: u32, side: u32) -> Result<WindowView> {
        let Some(item) = self.item_file(id)? else {
            return Ok(WindowView::Unavailable);
        };
        if item.kind != MediaKind::Photo {
            return Ok(WindowView::Unavailable);
        }
        // The file's marks only. Opening it would download an online-only file.
        if self.options.disk.is_cloud_only(&item.path).unwrap_or(true) {
            return Ok(WindowView::Cloud);
        }
        let side = side.clamp(picture::THUMBNAIL_SIDE, picture::MOST_WINDOW_SIDE);
        let key = (
            id,
            item.size,
            item.modified_ns,
            side,
            item.shown.unwrap_or(0),
        );
        if let Some(kept) = self.kept_window(key) {
            return Ok(WindowView::Picture(kept));
        }
        let file = match self.options.disk.open(&item.path) {
            Ok(Opened::File(file)) => file,
            Ok(Opened::CloudOnly) => return Ok(WindowView::Cloud),
            Err(error) if disk::download_was_refused(&error) => return Ok(WindowView::Cloud),
            Err(_) => return Ok(WindowView::Unavailable),
        };
        let helper = self
            .options
            .video
            .as_deref()
            .filter(|helper| helper.works());
        let made = panic::catch_unwind(AssertUnwindSafe(|| {
            window::open_for_the_window(file, &item.name, helper, &self.large, side, item.shown)
        }));
        match made {
            Ok(Ok(picture)) => {
                self.keep_window(key, &picture);
                Ok(WindowView::Picture(picture))
            }
            Ok(Err(MakeError::TooLarge(_))) => Ok(WindowView::TooLarge),
            Ok(Err(MakeError::Disk(error))) if disk::download_was_refused(&error) => {
                Ok(WindowView::Cloud)
            }
            _ => Ok(WindowView::Unavailable),
        }
    }

    fn kept_window(&self, key: WindowKey) -> Option<window::WindowPicture> {
        let kept = self
            .windows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.iter()
            .rev()
            .find(|item| item.key == key)
            .map(|item| window::WindowPicture {
                bytes: Arc::clone(&item.bytes),
                mime: item.mime,
            })
    }

    fn keep_window(&self, key: WindowKey, picture: &window::WindowPicture) {
        let mut kept = self
            .windows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.retain(|item| item.key != key);
        kept.push_back(KeptWindow {
            key,
            bytes: Arc::clone(&picture.bytes),
            mime: picture.mime,
        });
        while kept.len() > 4 {
            kept.pop_front();
        }
    }

    /// The film of a moving picture, for the grid to play in its tile
    /// (see `animation`). `None` unless the item's thumbnail is up to date
    /// and its file was found to be a moving picture small enough to
    /// play, and the file is on this computer: an online-only file is
    /// never opened. The films of the pictures played last are kept, so
    /// that scrolling back to one costs nothing.
    pub fn film(&self, id: u32) -> Result<Option<Arc<Film>>> {
        self.film_if(id, || true)
    }

    /// The same, asked for by a tile that is about to play. `playing`
    /// names the tiles playing or about to, this one among them. Films are
    /// made one at a time; if by its turn this tile is no longer among the
    /// ones last named, it has scrolled away, and no film is made for it.
    /// Without this, paging through a folder of moving pictures would
    /// leave a long line of films to make for tiles long gone.
    pub fn film_for_tile(&self, id: u32, playing: &[u32]) -> Result<Option<Arc<Film>>> {
        self.films.want(playing);
        self.film_if(id, || self.films.wants(id))
    }

    fn film_if(&self, id: u32, still_wanted: impl Fn() -> bool) -> Result<Option<Arc<Film>>> {
        let Some(item) = self.item_file(id)? else {
            return Ok(None);
        };
        let plays = self.cache.lookup(&[id])?[0].is_some_and(|made| {
            made.ok
                && made.animated
                && made.size == item.size
                && made.modified_ns == item.modified_ns
        });
        if !plays || item.kind != MediaKind::Photo {
            return Ok(None);
        }
        // The file's marks only: has it gone online only since?
        if self.options.disk.is_cloud_only(&item.path).unwrap_or(true) {
            return Ok(None);
        }
        let key = (id, item.size, item.modified_ns);
        if let Some(film) = self.films.kept(key) {
            return Ok(Some(film));
        }
        // One film is made at a time, so that a screenful of moving
        // pictures keeps one processor busy, not all of them.
        let _turn = self
            .films
            .turn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(film) = self.films.kept(key) {
            return Ok(Some(film));
        }
        if !still_wanted() {
            return Ok(None);
        }
        let made = self.films.make(&self.options.disk, item.path);
        let Some(film) = made.map(Arc::new) else {
            return Ok(None);
        };
        self.films.keep(key, Arc::clone(&film));
        Ok(Some(film))
    }

    /// Must be called whenever the library changes: folders added or
    /// removed, or a scan finding more files. The background work is drawn
    /// up again, and thumbnails of items that are gone are dropped.
    /// Forgets these thumbnails so they are made again. A remembered turn
    /// does not change the file, so this is what makes the new turn show.
    /// An upright JPEG for an exported copy. The original is only read.
    /// Online-only files are not opened.
    pub fn export_jpeg(
        &self,
        path: &std::path::Path,
        name: &str,
        side: u32,
        quality: u8,
        shown: Option<u8>,
    ) -> std::result::Result<Vec<u8>, String> {
        if self.options.disk.is_cloud_only(path).unwrap_or(true) {
            return Err("online only".into());
        }
        let file = match self.options.disk.open(path) {
            Ok(crate::disk::Opened::File(file)) => file,
            Ok(crate::disk::Opened::CloudOnly) => return Err("online only".into()),
            Err(error) if crate::disk::download_was_refused(&error) => {
                return Err("online only".into());
            }
            Err(error) => return Err(error.to_string()),
        };
        let helper = self
            .options
            .video
            .as_deref()
            .filter(|helper| helper.works());
        picture::make_jpeg(file, name, helper, &self.large, side, quality, shown)
            .map_err(|_| "The photo could not be read, so no copy was saved.".to_owned())
    }

    /// Whether the file's contents are online only, or that cannot be
    /// told. The file is not opened, so a cloud-only file is not downloaded.
    pub fn cloud_only(&self, path: &std::path::Path) -> bool {
        self.options.disk.is_cloud_only(path).unwrap_or(true)
    }

    /// A JPEG of one frame of a video, `at_ms` from the start, at most
    /// `side` pixels on its long side. The original is only read. An
    /// online-only file is not opened. The length is included when the
    /// helper could tell it.
    pub fn export_video_frame(
        &self,
        path: &std::path::Path,
        at_ms: u64,
        side: u32,
        quality: u8,
    ) -> std::result::Result<(Vec<u8>, Option<u64>), String> {
        if self.cloud_only(path) {
            return Err("online only".into());
        }
        let file = match self.options.disk.open(path) {
            Ok(Opened::File(file)) => file,
            Ok(Opened::CloudOnly) => return Err("online only".into()),
            Err(error) if crate::disk::download_was_refused(&error) => {
                return Err("online only".into());
            }
            Err(error) => return Err(error.to_string()),
        };
        let Some(helper) = self
            .options
            .video
            .as_deref()
            .filter(|helper| helper.works())
        else {
            return Err("The video could not be read, so no copy was saved.".into());
        };
        let (frame, length_ms) = helper
            .frame_at(&file, at_ms, side)
            .map_err(|_| "The video could not be read, so no copy was saved.".to_owned())?;
        let jpeg = picture::encode_jpeg(frame, quality)
            .map_err(|_| "The video could not be read, so no copy was saved.".to_owned())?;
        Ok((jpeg, length_ms))
    }

    pub fn drop_thumbnails(&self, ids: &[u32]) {
        let _ = self.cache.forget(ids.to_vec());
        self.library_changed();
    }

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
        let tiles_done = state.busy == 0 && !state.photos.has_tiles() && !state.videos.has_tiles();
        let background_done = !self.options.background
            || (state.planned_version == state.library_version
                && state.photos.background.is_empty()
                && state.videos.background.is_empty());
        tiles_done && background_done
    }

    /// Whether an item is of a kind that can have a thumbnail: any photo
    /// or video, but those the helper program opens only when the helper
    /// is at hand.
    fn can_have_thumbnail(&self, name: &str, kind: MediaKind) -> bool {
        let helped = match kind {
            MediaKind::Photo => needs_helper(name),
            MediaKind::Video => true,
        };
        !helped
            || self
                .options
                .video
                .as_ref()
                .is_some_and(|helper| helper.works())
    }

    /// Videos go to the threads kept for them, if there are any.
    fn is_for_video_workers(&self, kind: MediaKind) -> bool {
        kind == MediaKind::Video && self.options.video.is_some()
    }

    /// A worker numbered at or past the allowance does no background work.
    /// The thread kept for tiles on screen is never parked.
    fn parked(&self, index: usize, role: Role) -> bool {
        role != Role::PhotoTiles
            && self
                .options
                .pace
                .as_ref()
                .is_some_and(|pace| !pace.unlimited() && index >= pace.processors())
    }

    fn run_worker(&self, index: usize, role: Role) {
        disk::forbid_downloads_on_this_thread();
        // The thread kept for tiles on screen stays beside the window.
        // The others stay behind it, except while they help with a tile.
        if role != Role::PhotoTiles && self.options.pace.is_some() {
            pace::prefer_background();
        }
        let mut state = self.lock();
        loop {
            if state.stop {
                return;
            }
            if self.parked(index, role) {
                drop(state);
                if let Some(pace) = &self.options.pace {
                    pace.wait_until_allowed(index);
                }
                state = self.lock();
                continue;
            }
            match self.next_job(&mut state, role) {
                Next::Item { id, background } => {
                    // A scroll or an opened photo can land between taking
                    // this job and starting it. Drop it, or put a backlog
                    // item back, so the window is not stuck behind it.
                    drop(state);
                    state = self.lock();
                    let preempted = if background {
                        urgent_work_pending()
                            || state.photos.has_tiles()
                            || state.videos.has_tiles()
                    } else {
                        !state.foreground.contains(&id)
                    };
                    if preempted {
                        state.in_progress.remove(&id);
                        state.busy = state.busy.saturating_sub(1);
                        if background {
                            defer_background(&mut state, id, role);
                            // Tiles already queued are taken on the next pass.
                            // A pause only when the window is opening a photo
                            // and nothing is queued yet, so this thread does
                            // not sit in a tight loop while that runs.
                            let tiles_waiting =
                                state.photos.has_tiles() || state.videos.has_tiles();
                            if !tiles_waiting {
                                state = self
                                    .work
                                    .wait_timeout(state, Duration::from_millis(5))
                                    .unwrap()
                                    .0;
                            }
                        }
                        continue;
                    }
                    drop(state);
                    if !background && role != Role::PhotoTiles && self.options.pace.is_some() {
                        pace::prefer_foreground();
                    }
                    // Tiles on screen do not take a place: the one thread
                    // kept for them is how the grid stays quick. Background
                    // thumbnails share the allowance with scans and details.
                    let _permit = if background {
                        self.options.pace.as_deref().map(Pace::enter)
                    } else {
                        None
                    };
                    let outcome = if background {
                        self.make(id)
                    } else {
                        with_urgent(|| self.make(id))
                    };
                    drop(_permit);
                    if background {
                        pace::yield_background(self.options.pace.as_deref());
                    } else if role != Role::PhotoTiles && self.options.pace.is_some() {
                        pace::prefer_background();
                    }
                    state = self.lock();
                    let events = self.finished(&mut state, id, outcome);
                    if !events.is_empty() {
                        // Still busy until the listener has heard, so that
                        // "idle" means nothing is left to be told.
                        state.busy += 1;
                        drop(state);
                        for event in events {
                            (self.listener)(event);
                        }
                        state = self.lock();
                        state.busy -= 1;
                    }
                }
                Next::Plan(version) => {
                    drop(state);
                    let plan = self.plan();
                    state = self.lock();
                    if let Ok(plan) = plan {
                        state.photos.background = plan.photos;
                        state.videos.background = plan.videos;
                        state.waiting = plan.waiting;
                        state.total = plan.total;
                        bring_current_folder_first(&mut state);
                    }
                    // Even if planning failed, so it is not tried in a loop.
                    state.planned_version = version;
                    state.planning = false;
                    state.last_planned = Some(Instant::now());
                    state.last_progress = Instant::now();
                    let progress = progress(&state);
                    drop(state);
                    self.work.notify_all();
                    (self.listener)(ThumbEvent::Progress(progress));
                    state = self.lock();
                    // Only now, so that "idle" means the listener has heard.
                    state.busy -= 1;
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
    fn next_job(&self, state: &mut State, role: Role) -> Next {
        let queue = if role == Role::Videos {
            &mut state.videos
        } else {
            &mut state.photos
        };
        while let Some(id) = queue
            .visible
            .pop_front()
            .or_else(|| queue.preview.pop_front())
            .or_else(|| queue.nearby.pop_front())
        {
            if state.in_progress.insert(id) {
                state.busy += 1;
                return Next::Item {
                    id,
                    background: false,
                };
            }
        }
        if role == Role::PhotoTiles || !self.options.background {
            return Next::Wait(None);
        }

        let mut wait = None;
        if role == Role::Photos && state.planned_version != state.library_version && !state.planning
        {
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
        let queue = if role == Role::Videos {
            &mut state.videos
        } else {
            &mut state.photos
        };
        if !queue.background.is_empty() && self.cache.is_behind() {
            return Next::Wait(Some(wait.map_or(BEHIND_WAIT, |wait| wait.min(BEHIND_WAIT))));
        }

        while let Some(folder) = queue.background.front_mut() {
            match folder.ids.pop_front() {
                None => {
                    queue.background.pop_front();
                }
                // Skipped if a tile request got there first.
                Some(id) => {
                    if state.waiting.contains(&id) && state.in_progress.insert(id) {
                        state.busy += 1;
                        return Next::Item {
                            id,
                            background: true,
                        };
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
            Outcome::Ready { version, .. } => Some((ThumbState::Ready, version)),
            Outcome::ReadyCloud(version) => Some((ThumbState::ReadyCloud, version)),
            Outcome::Failed | Outcome::Unreadable => Some((ThumbState::Failed, 0)),
            Outcome::TooLarge => Some((ThumbState::TooLarge, 0)),
            Outcome::Cloud => Some((ThumbState::Cloud, 0)),
            Outcome::Unsupported => Some((ThumbState::Unsupported, 0)),
        };
        match outcome {
            Outcome::Cloud | Outcome::ReadyCloud(_) => {
                state.cloud.insert(id);
                state.checked.insert(id, now);
            }
            Outcome::Ready { .. } => {
                state.cloud.remove(&id);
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
            Outcome::Gone | Outcome::Failed | Outcome::TooLarge => {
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
                animated: matches!(outcome, Outcome::Ready { animated: true, .. }),
                seq: state.told,
            };
            state.shown.insert(id, info);
            state.outbox.push(info);
        }

        let mut events = Vec::new();
        let no_more_tiles = !state.photos.has_tiles() && !state.videos.has_tiles();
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

    /// Whether a picture remembered as too large to open is too large for
    /// this computer as well. The cache may have come from another, or
    /// this one may have been given more memory since.
    fn is_still_too_large(&self, made: &Made) -> bool {
        u64::try_from(made.too_large_bytes).unwrap_or(u64::MAX) > self.large.most_memory()
    }

    /// Does the work for one item: makes its thumbnail if it can have one
    /// and has none, and otherwise only finds out what its tile should show.
    fn make(&self, id: u32) -> Outcome {
        let mut since = Instant::now();
        let Ok(Some(item)) = self.item_file(id) else {
            return Outcome::Gone;
        };
        // Nothing to make, but the file may be cloud-only, which the tile
        // shows.
        let nothing_to_make = || match self.options.disk.is_cloud_only(&item.path) {
            Ok(true) => Outcome::Cloud,
            _ => Outcome::Unsupported,
        };
        if !self.can_have_thumbnail(&item.name, item.kind) {
            return nothing_to_make();
        }
        let video = match item.kind {
            MediaKind::Photo => None,
            MediaKind::Video => self.options.video.as_deref(),
        };
        if let Ok(found) = self.cache.lookup(&[id])
            && let Some(made) = found[0]
            && made.size == item.size
            && made.modified_ns == item.modified_ns
            && (made.ok || made.too_large_bytes == 0 || self.is_still_too_large(&made))
        {
            return if made.too_large_bytes > 0 {
                Outcome::TooLarge
            } else if !made.ok {
                Outcome::Failed
            } else if let Ok(true) = self.options.disk.is_cloud_only(&item.path) {
                // Only the file's marks are read for this, never the file.
                Outcome::ReadyCloud(made.made_at_ms as u64)
            } else {
                Outcome::Ready {
                    version: made.made_at_ms as u64,
                    animated: made.animated,
                }
            };
        }

        note_step(&self.step_times.finding, &mut since);
        let file = match self.options.disk.open(&item.path) {
            Ok(Opened::File(file)) => file,
            Ok(Opened::CloudOnly) => return Outcome::Cloud,
            Err(_) => return Outcome::Unreadable,
        };
        note_step(&self.step_times.opening, &mut since);
        // Whether the grid can play it: found from the start of the file,
        // while it is open anyway.
        let mut animated = false;
        if item.kind == MediaKind::Photo && animation::may_be_animated(&item.name) {
            animated = u64::try_from(item.size).is_ok_and(|size| {
                animation::plays_cheaply(&mut BufReader::new(&file), size).unwrap_or(false)
            });
            // Back to the start, for the thumbnail to be made from.
            if (&file).rewind().is_err() {
                return Outcome::Unreadable;
            }
        }
        let mut helper_missing = false;
        // A damaged file must not be able to take the app down with it.
        let made = panic::catch_unwind(AssertUnwindSafe(|| match video {
            None => make_thumbnail_shown(
                file,
                &item.name,
                self.options
                    .video
                    .as_deref()
                    .filter(|helper| helper.works()),
                &self.large,
                item.shown,
            ),
            Some(helper) => {
                // The length is usually in the index by now. When the
                // thumbnail is wanted before the file's details were read,
                // the file's own notes are asked here: that is far quicker
                // than having the helper open the video twice, once to
                // learn the length and once for the frame.
                let length_ms = item
                    .length_ms
                    .or_else(|| length_in_notes(&file, &item.name));
                match helper.thumbnail(file, length_ms) {
                    Ok(made) => {
                        self.note_length(id, &item, length_ms.or(made.length_ms));
                        Ok(made.jpeg)
                    }
                    Err(VideoError::Disk(error)) => Err(MakeError::Disk(error)),
                    Err(VideoError::Video(problem)) => Err(MakeError::Picture(problem)),
                    Err(VideoError::TooLarge) => Err(MakeError::Picture(String::new())),
                    Err(VideoError::Helper(_)) => {
                        helper_missing = true;
                        Err(MakeError::Picture(String::new()))
                    }
                }
            }
        }));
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
            // The helper could not be started. That is no fault of the
            // video or picture, so nothing is remembered against it.
            Ok(Err(MakeError::NoHelper)) => return nothing_to_make(),
            Ok(Err(MakeError::Picture(_))) if helper_missing => return nothing_to_make(),
            Ok(Err(MakeError::Picture(_))) | Err(_) => None,
            Ok(Err(MakeError::TooLarge(bytes))) => {
                let saved = self
                    .cache
                    .save_too_large(id, item.size, item.modified_ns, bytes);
                return match saved {
                    Ok(_) => Outcome::TooLarge,
                    Err(_) => Outcome::Unreadable,
                };
            }
        };
        let ok = jpeg.is_some();
        let saved = match jpeg {
            Some(jpeg) if animated => {
                self.cache
                    .save_animated(id, item.size, item.modified_ns, jpeg)
            }
            jpeg => self.cache.save(id, item.size, item.modified_ns, jpeg),
        };
        note_step(&self.step_times.saving, &mut since);
        match saved {
            Ok(made_at_ms) if ok => Outcome::Ready {
                version: made_at_ms as u64,
                animated,
            },
            Ok(_) => Outcome::Failed,
            Err(_) => Outcome::Unreadable,
        }
    }

    /// Keeps the length the helper found for a video, if the index has
    /// none: the file's own details are silent on it for the older kinds
    /// of video. Failing to keep it costs only the tile its length badge.
    fn note_length(&self, id: u32, item: &ItemFile, found_ms: Option<u64>) {
        let (None, Some(found_ms)) = (item.length_ms, found_ms) else {
            return;
        };
        let (size, modified_ns) = (item.size, item.modified_ns);
        let _ = self.library.index.write(move |transaction| {
            transaction
                .prepare_cached(
                    "UPDATE items SET duration_ms = ?1
                     WHERE id = ?2 AND size = ?3 AND modified_ns = ?4 AND duration_ms IS NULL",
                )?
                .execute(rusqlite::params![
                    i64::try_from(found_ms).unwrap_or(i64::MAX),
                    id,
                    size,
                    modified_ns
                ])?;
            Ok(())
        });
    }

    fn item_file(&self, id: u32) -> Result<Option<ItemFile>> {
        self.library.index.read(|connection| {
            connection
                .prepare_cached(
                    "SELECT items.name, items.kind, items.size, items.modified_ns,
                            folders.rel_path, library_folders.path, items.duration_ms,
                            items.orientation, items.orientation_kept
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
                        length_ms: row
                            .get::<_, Option<i64>>(6)?
                            .and_then(|length| u64::try_from(length).ok()),
                        path,
                        shown: if row.get::<_, i64>(8)? == 0 {
                            None
                        } else {
                            row.get::<_, Option<i64>>(7)?
                                .and_then(|value| u8::try_from(value).ok())
                                .filter(|value| (1..=8).contains(value))
                        },
                    })
                })
                .optional()
        })
    }

    /// Draws up the background work: every photo and video that can have a
    /// thumbnail and has none that is up to date, grouped by folder, the
    /// folder with the newest file first. Photos and videos are listed
    /// apart. Thumbnails of items that have left the index are dropped from
    /// the cache.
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
        // Photos under `false`, videos under `true`.
        let mut folders: HashMap<(bool, i64), Folder> = HashMap::new();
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
                if !self.can_have_thumbnail(row.get_ref(2)?.as_str()?, kind) {
                    continue;
                }
                total += 1;
                let size: i64 = row.get(4)?;
                let modified_ns: i64 = row.get(5)?;
                let line = (self.is_for_video_workers(kind), row.get(1)?);
                let folder = folders.entry(line).or_insert(Folder {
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

        let mut folders: Vec<((bool, i64), Folder)> = folders
            .into_iter()
            .filter(|(_, folder)| !folder.ids.is_empty())
            .collect();
        folders
            .sort_by_key(|((_, folder_id), folder)| (std::cmp::Reverse(folder.newest), *folder_id));
        let waiting = folders
            .iter()
            .flat_map(|(_, folder)| folder.ids.iter().copied())
            .collect();
        let (mut photos, mut videos) = (VecDeque::new(), VecDeque::new());
        for ((video, folder_id), folder) in folders {
            let line = if video { &mut videos } else { &mut photos };
            line.push_back(FolderJobs {
                folder_id,
                ids: folder.ids,
            });
        }
        Ok(Plan {
            photos,
            videos,
            waiting,
            total,
        })
    }
}

/// How long a video lasts according to the notes in its own file, which
/// MP4 and MOV videos have. `None` for the other kinds, and for a file
/// that cannot be read: the helper then finds out for itself.
fn length_in_notes(file: &std::fs::File, name: &str) -> Option<u64> {
    Reader::default()
        .read(file, name, Zone::Computer)
        .ok()?
        .duration_ms
        .filter(|length_ms| *length_ms > 0)
}

/// The tiles the window just asked for, so a job taken a moment earlier
/// can be dropped if the window has moved on.
fn note_foreground(state: &mut State) {
    let mut foreground = HashSet::new();
    for queue in [&state.photos, &state.videos] {
        foreground.extend(queue.visible.iter().copied());
        foreground.extend(queue.nearby.iter().copied());
        foreground.extend(queue.preview.iter().copied());
    }
    state.foreground = foreground;
}

/// Puts a backlog item back at the front of its line. It was taken, then
/// the window asked for something else before any file was opened.
fn defer_background(state: &mut State, id: u32, role: Role) {
    let queue = if role == Role::Videos {
        &mut state.videos
    } else {
        &mut state.photos
    };
    if let Some(folder) = queue.background.front_mut() {
        folder.ids.push_front(id);
    } else {
        queue.background.push_front(FolderJobs {
            folder_id: state.current_folder.unwrap_or(0),
            ids: VecDeque::from([id]),
        });
    }
}

/// Name, size, modified time, and kind for each id, in one query per few
/// hundred. Missing ids are left out.
fn item_facts(
    library: &Library,
    ids: &[u32],
) -> Result<HashMap<u32, (String, i64, i64, MediaKind)>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    library.index.read(|connection| {
        let mut found = HashMap::new();
        for chunk in ids.chunks(400) {
            let marks = (1..=chunk.len())
                .map(|number| format!("?{number}"))
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "SELECT id, name, size, modified_ns, kind FROM items WHERE id IN ({marks})"
            );
            let mut statement = connection.prepare(&sql)?;
            let mut rows =
                statement.query(params_from_iter(chunk.iter().map(|id| i64::from(*id))))?;
            while let Some(row) = rows.next()? {
                let Ok(id) = u32::try_from(row.get::<_, i64>(0)?) else {
                    continue;
                };
                found.insert(
                    id,
                    (
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        MediaKind::from_index_value(row.get(4)?),
                    ),
                );
            }
        }
        Ok(found)
    })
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
    let State { photos, videos, .. } = state;
    for queue in [photos, videos] {
        let found = queue
            .background
            .iter()
            .position(|folder| folder.folder_id == current);
        if let Some(position) = found
            && position > 0
            && let Some(folder) = queue.background.remove(position)
        {
            queue.background.push_front(folder);
        }
    }
}

#[cfg(test)]
mod tests;
