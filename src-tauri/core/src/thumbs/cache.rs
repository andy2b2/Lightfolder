//! The thumbnail cache: one SQLite file, `thumbs.db`, holding a small JPEG
//! for each photo (v1 plan, sections 4 and 8).
//!
//! It is only a cache. Deleting it loses nothing: the thumbnails are made
//! again in the background.
//!
//! A thumbnail can be used the moment it is made. Writing it into the file
//! happens just behind, on a thread of its own, many at a time. A disk that
//! pauses for a few seconds, as a busy or slow one does, then holds up the
//! writing but not the tiles on screen. What is still unwritten when the
//! cache is dropped is written first. The app does not wait for that when
//! it closes: the few thumbnails not yet written are made again next time.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use rusqlite::{OptionalExtension, params, params_from_iter};

use crate::Result;
use crate::index::Index;

/// With this much made and not yet written, the cache is "behind", and
/// background work should wait for the disk. Tiles on screen carry on.
const BEHIND_BYTES: usize = 8 * 1024 * 1024;
/// With this much not yet written, nothing more is taken until some of it
/// has been: the memory used must stay bounded however slow the disk is.
const FULL_BYTES: usize = 64 * 1024 * 1024;
/// How much is written in one go at most.
const BATCH_THUMBS: usize = 256;
const BATCH_BYTES: usize = 4 * 1024 * 1024;
/// What one unwritten thumbnail is counted as, on top of its picture.
const ENTRY_BYTES: usize = 128;

const LAYOUT: &[&str] = &[
    // Version 1. The pictures are kept apart from the facts about them, so
    // that reading the facts for 50,000 thumbnails does not mean reading
    // past 50,000 pictures.
    "
    CREATE TABLE about (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) WITHOUT ROWID;

    CREATE TABLE thumbs (
        -- The item's number in the index.
        item_id INTEGER PRIMARY KEY,
        -- The file's size and modified time when the thumbnail was made.
        -- If the file changes, these no longer match and it is made again.
        size INTEGER NOT NULL,
        modified_ns INTEGER NOT NULL,
        made_at_ms INTEGER NOT NULL,
        -- 0 when the file could not be read as a picture. That is
        -- remembered too, so it is not tried again at every start.
        ok INTEGER NOT NULL
    );

    CREATE TABLE pictures (
        item_id INTEGER PRIMARY KEY,
        jpeg BLOB NOT NULL
    );
    ",
    // Version 2. A picture too large to open on this computer is told
    // apart from one that cannot be read at all. What could not be read
    // before is forgotten once, so that it is tried again: later versions
    // can open more than earlier ones could.
    "
    -- More than 0 when the picture was too large to open: the memory it
    -- would have needed, in bytes.
    ALTER TABLE thumbs ADD COLUMN too_large_bytes INTEGER NOT NULL DEFAULT 0;
    -- 1 when the file is a moving picture (an animated GIF, WebP or PNG)
    -- small enough for the grid to play in its tile.
    ALTER TABLE thumbs ADD COLUMN animated INTEGER NOT NULL DEFAULT 0;
    DELETE FROM thumbs WHERE ok = 0;
    ",
    // Version 3. This version opens many more kinds of picture, and the
    // videos of newer phones that hold finer shades of colour, so what
    // could not be read before is forgotten once more and tried again.
    "
    DELETE FROM thumbs WHERE ok = 0;
    ",
];

/// What the cache knows about one item's thumbnail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Made {
    pub size: i64,
    pub modified_ns: i64,
    pub made_at_ms: i64,
    /// False when the file could not be read as a picture.
    pub ok: bool,
    /// More than 0 when the picture was too large to open on the computer
    /// that tried: the memory it would have needed, in bytes.
    pub too_large_bytes: i64,
    /// Whether the file is a moving picture small enough to play in its
    /// tile.
    pub animated: bool,
}

pub struct ThumbCache {
    store: Arc<Index>,
    unsaved: Arc<Unsaved>,
    /// `Some` until the cache is dropped.
    saver: Option<JoinHandle<()>>,
}

/// How far the writing has fallen behind the making, for speed
/// measurements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CacheLag {
    /// The longest one go at writing took.
    pub slowest_write_ms: u64,
    /// The most that was waiting to be written at any moment.
    pub most_unsaved_bytes: usize,
}

/// Thumbnails that have been made and not yet written into the file.
struct Unsaved {
    state: Mutex<UnsavedState>,
    /// Wakes the saver thread: there is something to write, or it is time
    /// to stop.
    arrived: Condvar,
    /// Wakes whoever waits for room, or for everything to be written.
    written: Condvar,
    /// Held while thumbnails are written and while they are forgotten, so
    /// that a thumbnail being forgotten is not written just afterwards.
    /// Always taken before `state`.
    writing: Mutex<()>,
}

struct UnsavedState {
    thumbs: HashMap<u32, UnsavedThumb>,
    /// The items to write, oldest first. An item saved twice is in here
    /// twice; the second time round there is nothing left to do for it.
    queue: VecDeque<u32>,
    bytes: usize,
    /// Tells one save of an item from the next.
    saves: u64,
    closing: bool,
    lag: CacheLag,
    /// `BEHIND_BYTES` and `FULL_BYTES`, which tests make smaller.
    behind_bytes: usize,
    full_bytes: usize,
}

#[derive(Clone)]
struct UnsavedThumb {
    save: u64,
    made: Made,
    jpeg: Option<Arc<Vec<u8>>>,
}

impl UnsavedThumb {
    fn bytes(&self) -> usize {
        ENTRY_BYTES + self.jpeg.as_ref().map_or(0, |jpeg| jpeg.len())
    }
}

impl Unsaved {
    fn lock(&self) -> MutexGuard<'_, UnsavedState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Takes one item out, if it is there.
    fn remove(state: &mut UnsavedState, id: u32) {
        if let Some(thumb) = state.thumbs.remove(&id) {
            state.bytes -= thumb.bytes();
        }
    }

    /// The saver thread: writes what has been made, oldest first, until
    /// the cache is closed and nothing is left.
    fn run_saver(&self, store: &Index) {
        loop {
            {
                let state = self.lock();
                let state = self
                    .arrived
                    .wait_while(state, |state| state.queue.is_empty() && !state.closing)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if state.queue.is_empty() {
                    return;
                }
            }

            let _writing = self
                .writing
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let batch = {
                let mut state = self.lock();
                let mut batch: Vec<(u32, UnsavedThumb)> = Vec::new();
                let mut taken = HashSet::new();
                let mut bytes = 0;
                while batch.len() < BATCH_THUMBS && bytes < BATCH_BYTES {
                    let Some(id) = state.queue.pop_front() else {
                        break;
                    };
                    if let Some(thumb) = state.thumbs.get(&id)
                        && taken.insert(id)
                    {
                        bytes += thumb.bytes();
                        batch.push((id, thumb.clone()));
                    }
                }
                batch
            };
            if batch.is_empty() {
                continue;
            }

            let started = Instant::now();
            let saves: Vec<(u32, u64)> =
                batch.iter().map(|(id, thumb)| (*id, thumb.save)).collect();
            // If the file cannot be written, these thumbnails are given up:
            // they will be made again when they are next wanted.
            let _ = store.write(move |transaction| {
                let mut facts = transaction.prepare_cached(
                    "INSERT INTO thumbs
                         (item_id, size, modified_ns, made_at_ms, ok, too_large_bytes,
                          animated)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT (item_id) DO UPDATE SET size = excluded.size,
                         modified_ns = excluded.modified_ns,
                         made_at_ms = excluded.made_at_ms, ok = excluded.ok,
                         too_large_bytes = excluded.too_large_bytes,
                         animated = excluded.animated",
                )?;
                let mut picture = transaction.prepare_cached(
                    "INSERT INTO pictures (item_id, jpeg) VALUES (?1, ?2)
                     ON CONFLICT (item_id) DO UPDATE SET jpeg = excluded.jpeg",
                )?;
                let mut no_picture =
                    transaction.prepare_cached("DELETE FROM pictures WHERE item_id = ?1")?;
                for (id, thumb) in &batch {
                    let made = &thumb.made;
                    facts.execute(params![
                        id,
                        made.size,
                        made.modified_ns,
                        made.made_at_ms,
                        made.ok,
                        made.too_large_bytes,
                        made.animated
                    ])?;
                    match &thumb.jpeg {
                        Some(jpeg) => picture.execute(params![id, jpeg.as_slice()])?,
                        None => no_picture.execute([id])?,
                    };
                }
                Ok(())
            });
            let took = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

            let mut state = self.lock();
            state.lag.slowest_write_ms = state.lag.slowest_write_ms.max(took);
            for (id, save) in saves {
                // One that was saved again meanwhile stays, to be written
                // in its turn.
                if state
                    .thumbs
                    .get(&id)
                    .is_some_and(|thumb| thumb.save == save)
                {
                    Unsaved::remove(&mut state, id);
                }
            }
            drop(state);
            self.written.notify_all();
        }
    }
}

impl ThumbCache {
    /// Opens the cache file, creating it if needed. `index_id` names the
    /// index the thumbnails belong to; a cache made for some other index
    /// is emptied, because its item numbers mean different photos.
    ///
    /// A cache file that cannot be opened is deleted and started afresh.
    pub fn open(path: &Path, index_id: &str) -> Result<ThumbCache> {
        let store = match open_store(path) {
            Ok(store) => store,
            Err(_) => {
                for suffix in ["", "-wal", "-shm"] {
                    let mut name = path.as_os_str().to_owned();
                    name.push(suffix);
                    let _ = fs::remove_file(name);
                }
                open_store(path)?
            }
        };

        let index_id = index_id.to_owned();
        store.write(move |transaction| {
            let found: Option<String> = transaction
                .query_row(
                    "SELECT value FROM about WHERE key = 'index_id'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            if found.as_deref() != Some(index_id.as_str()) {
                transaction.execute("DELETE FROM pictures", [])?;
                transaction.execute("DELETE FROM thumbs", [])?;
                transaction.execute(
                    "INSERT INTO about (key, value) VALUES ('index_id', ?1)
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                    [index_id],
                )?;
            }
            Ok(())
        })?;

        let store = Arc::new(store);
        let unsaved = Arc::new(Unsaved {
            state: Mutex::new(UnsavedState {
                thumbs: HashMap::new(),
                queue: VecDeque::new(),
                bytes: 0,
                saves: 0,
                closing: false,
                lag: CacheLag::default(),
                behind_bytes: BEHIND_BYTES,
                full_bytes: FULL_BYTES,
            }),
            arrived: Condvar::new(),
            written: Condvar::new(),
            writing: Mutex::new(()),
        });
        let saver = thread::Builder::new()
            .name("thumbnail-saver".into())
            .spawn({
                let store = Arc::clone(&store);
                let unsaved = Arc::clone(&unsaved);
                move || unsaved.run_saver(&store)
            })?;
        Ok(ThumbCache {
            store,
            unsaved,
            saver: Some(saver),
        })
    }

    /// What is known about each of the given items, in the order asked.
    pub fn lookup(&self, ids: &[u32]) -> Result<Vec<Option<Made>>> {
        // What is not yet written is looked at first. Looked at second, a
        // thumbnail written in between would be missed in both places.
        let mut found: Vec<Option<Made>> = {
            let state = self.unsaved.lock();
            ids.iter()
                .map(|id| state.thumbs.get(id).map(|thumb| thumb.made))
                .collect()
        };
        let missing: Vec<(usize, u32)> = found
            .iter()
            .enumerate()
            .filter_map(|(index, made)| made.is_none().then_some((index, ids[index])))
            .collect();
        if missing.is_empty() {
            return Ok(found);
        }
        // One query for the whole screenful. A query per tile, while the
        // window is waiting, is what made scrolling stall on a large library.
        self.store.read(|connection| {
            for chunk in missing.chunks(400) {
                let marks = (1..=chunk.len())
                    .map(|n| format!("?{n}"))
                    .collect::<Vec<_>>()
                    .join(",");
                let sql = format!(
                    "SELECT item_id, size, modified_ns, made_at_ms, ok, too_large_bytes, animated
                     FROM thumbs WHERE item_id IN ({marks})"
                );
                let mut statement = connection.prepare(&sql)?;
                let mut rows = statement
                    .query(params_from_iter(chunk.iter().map(|(_, id)| i64::from(*id))))?;
                let mut by_id = HashMap::new();
                while let Some(row) = rows.next()? {
                    let Ok(id) = u32::try_from(row.get::<_, i64>(0)?) else {
                        continue;
                    };
                    by_id.insert(
                        id,
                        Made {
                            size: row.get(1)?,
                            modified_ns: row.get(2)?,
                            made_at_ms: row.get(3)?,
                            ok: row.get(4)?,
                            too_large_bytes: row.get(5)?,
                            animated: row.get(6)?,
                        },
                    );
                }
                drop(rows);
                drop(statement);
                for (index, id) in chunk {
                    if let Some(made) = by_id.get(id) {
                        found[*index] = Some(*made);
                    }
                }
            }
            Ok(())
        })?;
        Ok(found)
    }

    /// The size and modified time every thumbnail in the cache was made
    /// from, by item number.
    pub fn everything(&self) -> Result<HashMap<u32, (i64, i64)>> {
        let unsaved: Vec<(u32, (i64, i64))> = {
            let state = self.unsaved.lock();
            state
                .thumbs
                .iter()
                .map(|(id, thumb)| (*id, (thumb.made.size, thumb.made.modified_ns)))
                .collect()
        };
        let mut everything: HashMap<u32, (i64, i64)> = self.store.read(|connection| {
            connection
                .prepare("SELECT item_id, size, modified_ns FROM thumbs")?
                .query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
                .collect()
        })?;
        everything.extend(unsaved);
        Ok(everything)
    }

    /// Records an item's thumbnail, or with `None` that one could not be
    /// made, replacing whatever was there. Returns when it was made, which
    /// tells one thumbnail of an item from the next.
    ///
    /// The thumbnail can be used at once; it is written into the file just
    /// afterwards. This only waits when the writing has fallen so far
    /// behind that there is no room left (see `FULL_BYTES`).
    pub fn save(&self, id: u32, size: i64, modified_ns: i64, jpeg: Option<Vec<u8>>) -> Result<i64> {
        self.save_as(id, size, modified_ns, jpeg, 0, false)
    }

    /// Records the thumbnail of a moving picture that is small enough to
    /// play in its tile.
    pub fn save_animated(
        &self,
        id: u32,
        size: i64,
        modified_ns: i64,
        jpeg: Vec<u8>,
    ) -> Result<i64> {
        self.save_as(id, size, modified_ns, Some(jpeg), 0, true)
    }

    /// Remembers that an item's picture was too large to open on this
    /// computer, and how much memory it would have needed.
    pub fn save_too_large(&self, id: u32, size: i64, modified_ns: i64, bytes: u64) -> Result<i64> {
        let bytes = i64::try_from(bytes).unwrap_or(i64::MAX).max(1);
        self.save_as(id, size, modified_ns, None, bytes, false)
    }

    fn save_as(
        &self,
        id: u32,
        size: i64,
        modified_ns: i64,
        jpeg: Option<Vec<u8>>,
        too_large_bytes: i64,
        animated: bool,
    ) -> Result<i64> {
        let made_at_ms = now_ms();
        let state = self.unsaved.lock();
        let mut state = self
            .unsaved
            .written
            .wait_while(state, |state| state.bytes >= state.full_bytes)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.saves += 1;
        let thumb = UnsavedThumb {
            save: state.saves,
            made: Made {
                size,
                modified_ns,
                made_at_ms,
                ok: jpeg.is_some(),
                too_large_bytes,
                animated,
            },
            jpeg: jpeg.map(Arc::new),
        };
        Unsaved::remove(&mut state, id);
        state.bytes += thumb.bytes();
        state.thumbs.insert(id, thumb);
        state.queue.push_back(id);
        state.lag.most_unsaved_bytes = state.lag.most_unsaved_bytes.max(state.bytes);
        drop(state);
        self.unsaved.arrived.notify_one();
        Ok(made_at_ms)
    }

    /// Whether something has been noted in the cache under this name (see
    /// `note`).
    pub fn has_noted(&self, name: &str) -> Result<bool> {
        let name = name.to_owned();
        self.store.read(move |connection| {
            connection
                .query_row("SELECT 1 FROM about WHERE key = ?1", [name], |_| Ok(()))
                .optional()
                .map(|found| found.is_some())
        })
    }

    /// Notes in the cache that something has been done to it once, so
    /// that it is not done again.
    pub fn note(&self, name: &str) -> Result<()> {
        let name = name.to_owned();
        self.store.write(move |transaction| {
            transaction.execute(
                "INSERT INTO about (key, value) VALUES (?1, 'done')
                 ON CONFLICT (key) DO NOTHING",
                [name],
            )?;
            Ok(())
        })
    }

    /// An item's thumbnail as JPEG bytes, if it has one.
    pub fn picture(&self, id: u32) -> Result<Option<Vec<u8>>> {
        if let Some(thumb) = self.unsaved.lock().thumbs.get(&id) {
            return Ok(thumb.jpeg.as_ref().map(|jpeg| jpeg.to_vec()));
        }
        self.store.read(|connection| {
            connection
                .prepare_cached("SELECT jpeg FROM pictures WHERE item_id = ?1")?
                .query_row([id], |row| row.get(0))
                .optional()
        })
    }

    /// Whether so much is waiting to be written that background work
    /// should hold off until the disk has caught up.
    pub fn is_behind(&self) -> bool {
        let state = self.unsaved.lock();
        state.bytes >= state.behind_bytes
    }

    /// Waits until everything saved so far has been written into the file.
    pub fn flush(&self) {
        let state = self.unsaved.lock();
        let _state = self
            .unsaved
            .written
            .wait_while(state, |state| !state.thumbs.is_empty())
            .unwrap_or_else(|poisoned| poisoned.into_inner());
    }

    /// For speed measurements.
    pub fn lag(&self) -> CacheLag {
        self.unsaved.lock().lag
    }

    /// Drops the thumbnails of items that have left the index.
    pub fn forget(&self, ids: Vec<u32>) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let _writing = self
            .unsaved
            .writing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        {
            let mut state = self.unsaved.lock();
            for id in &ids {
                Unsaved::remove(&mut state, *id);
            }
        }
        self.unsaved.written.notify_all();
        self.store.write(move |transaction| {
            let mut picture =
                transaction.prepare_cached("DELETE FROM pictures WHERE item_id = ?1")?;
            let mut facts = transaction.prepare_cached("DELETE FROM thumbs WHERE item_id = ?1")?;
            for id in ids {
                picture.execute([id])?;
                facts.execute([id])?;
            }
            Ok(())
        })
    }

    /// Stops anything being written until the returned guard is dropped,
    /// as a disk that has stopped answering does.
    #[cfg(test)]
    pub(crate) fn hold_writes(&self) -> MutexGuard<'_, ()> {
        self.unsaved.writing.lock().unwrap()
    }

    /// Makes the cache count as behind, and as full, with less unwritten
    /// than it takes outside tests.
    #[cfg(test)]
    pub(crate) fn set_room(&self, behind_bytes: usize, full_bytes: usize) {
        let mut state = self.unsaved.lock();
        state.behind_bytes = behind_bytes;
        state.full_bytes = full_bytes;
    }

    /// How many thumbnails are in the file itself.
    #[cfg(test)]
    pub(crate) fn written(&self) -> i64 {
        self.store
            .read(|connection| {
                connection.query_row("SELECT count(*) FROM thumbs", [], |row| row.get(0))
            })
            .unwrap()
    }
}

impl Drop for ThumbCache {
    /// Writes what is still unwritten, then closes the file.
    fn drop(&mut self) {
        self.unsaved.lock().closing = true;
        self.unsaved.arrived.notify_all();
        if let Some(saver) = self.saver.take() {
            let _ = saver.join();
        }
    }
}

fn open_store(path: &Path) -> Result<Index> {
    Index::open_with(path, LAYOUT, "thumbnail-writer")
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cache_from_before_keeps_its_thumbnails_and_forgets_what_could_not_be_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("thumbs.db");
        // The cache as each version before this one laid it out.
        for version in 1..LAYOUT.len() {
            let _ = std::fs::remove_file(&path);
            let before = Index::open_with(&path, &LAYOUT[..version], "test-writer").unwrap();
            before
                .write(|transaction| {
                    transaction.execute_batch(
                        "INSERT INTO about (key, value) VALUES ('index_id', 'this-index');
                         INSERT INTO thumbs (item_id, size, modified_ns, made_at_ms, ok)
                             VALUES (7, 1000, 2000, 3000, 1), (8, 10, 20, 30, 0);
                         INSERT INTO pictures (item_id, jpeg) VALUES (7, x'010203');",
                    )?;
                    Ok(())
                })
                .unwrap();
            drop(before);

            let cache = ThumbCache::open(&path, "this-index").unwrap();

            let found = cache.lookup(&[7, 8]).unwrap();
            assert_eq!(
                found[0],
                Some(Made {
                    size: 1_000,
                    modified_ns: 2_000,
                    made_at_ms: 3_000,
                    ok: true,
                    too_large_bytes: 0,
                    animated: false
                }),
                "version {version}"
            );
            assert_eq!(cache.picture(7).unwrap(), Some(vec![1, 2, 3]));
            // Tried again: this version can open more than earlier ones
            // could.
            assert_eq!(found[1], None, "version {version}");
        }
    }

    #[test]
    fn a_picture_too_large_to_open_is_remembered_with_the_memory_it_needs() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("thumbs.db");
        let cache = ThumbCache::open(&path, "this-index").unwrap();
        cache.save_too_large(7, 1_000, 2_000, 5 << 30).unwrap();
        drop(cache);

        let cache = ThumbCache::open(&path, "this-index").unwrap();
        let found = cache.lookup(&[7]).unwrap()[0].unwrap();
        assert!(!found.ok);
        assert_eq!(found.too_large_bytes, 5 << 30);
        assert_eq!(cache.picture(7).unwrap(), None);
    }

    #[test]
    fn a_saved_thumbnail_is_still_there_after_reopening() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("thumbs.db");

        let cache = ThumbCache::open(&path, "index one").unwrap();
        let made_at_ms = cache.save(7, 1_000, 2_000, Some(vec![1, 2, 3])).unwrap();
        cache.save(8, 10, 20, None).unwrap();
        drop(cache);

        let cache = ThumbCache::open(&path, "index one").unwrap();
        assert_eq!(cache.picture(7).unwrap(), Some(vec![1, 2, 3]));
        assert_eq!(cache.picture(8).unwrap(), None);
        let found = cache.lookup(&[8, 7, 9]).unwrap();
        assert_eq!(
            found[1],
            Some(Made {
                size: 1_000,
                modified_ns: 2_000,
                made_at_ms,
                ok: true,
                too_large_bytes: 0,
                animated: false
            })
        );
        assert!(found[0].is_some_and(|made| !made.ok));
        assert_eq!(found[2], None);
        assert_eq!(
            cache.everything().unwrap(),
            HashMap::from([(7, (1_000, 2_000)), (8, (10, 20))])
        );
    }

    #[test]
    fn a_thumbnail_can_be_used_before_it_is_written() {
        let folder = tempfile::tempdir().unwrap();
        let cache = ThumbCache::open(&folder.path().join("thumbs.db"), "index").unwrap();

        // The disk has stopped answering.
        let held = cache.hold_writes();
        let made_at_ms = cache.save(7, 1_000, 2_000, Some(vec![1, 2, 3])).unwrap();
        cache.save(8, 10, 20, None).unwrap();

        assert_eq!(cache.written(), 0);
        assert_eq!(cache.picture(7).unwrap(), Some(vec![1, 2, 3]));
        assert_eq!(cache.picture(8).unwrap(), None);
        let found = cache.lookup(&[8, 7, 9]).unwrap();
        assert_eq!(
            found[1],
            Some(Made {
                size: 1_000,
                modified_ns: 2_000,
                made_at_ms,
                ok: true,
                too_large_bytes: 0,
                animated: false
            })
        );
        assert!(found[0].is_some_and(|made| !made.ok));
        assert_eq!(found[2], None);
        assert_eq!(
            cache.everything().unwrap(),
            HashMap::from([(7, (1_000, 2_000)), (8, (10, 20))])
        );

        // The disk answers again, and nothing looks different.
        drop(held);
        cache.flush();
        assert_eq!(cache.written(), 2);
        assert_eq!(cache.picture(7).unwrap(), Some(vec![1, 2, 3]));
        assert_eq!(cache.lookup(&[8, 7, 9]).unwrap(), found);
        assert_eq!(cache.lag().most_unsaved_bytes, 2 * ENTRY_BYTES + 3);
    }

    #[test]
    fn a_thumbnail_saved_twice_before_it_is_written_ends_as_the_second() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("thumbs.db");
        let cache = ThumbCache::open(&path, "index").unwrap();

        let held = cache.hold_writes();
        cache.save(7, 1, 1, Some(vec![1])).unwrap();
        cache.save(7, 2, 2, Some(vec![2, 2])).unwrap();
        assert_eq!(cache.picture(7).unwrap(), Some(vec![2, 2]));
        drop(held);
        drop(cache);

        let cache = ThumbCache::open(&path, "index").unwrap();
        assert_eq!(cache.picture(7).unwrap(), Some(vec![2, 2]));
        assert_eq!(cache.everything().unwrap(), HashMap::from([(7, (2, 2))]));
    }

    #[test]
    fn a_thumbnail_forgotten_straight_after_it_is_saved_stays_forgotten() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("thumbs.db");
        let cache = ThumbCache::open(&path, "index").unwrap();

        // Whether each had been written yet when it was forgotten is a
        // matter of timing. Either way it must be gone.
        for id in 0..200 {
            cache.save(id, 1, 1, Some(vec![id as u8; 100])).unwrap();
            if id % 2 == 0 {
                cache.forget(vec![id]).unwrap();
            }
        }
        cache.flush();

        assert_eq!(cache.written(), 100);
        assert_eq!(cache.picture(0).unwrap(), None);
        assert_eq!(cache.picture(1).unwrap(), Some(vec![1; 100]));
        drop(cache);
        let cache = ThumbCache::open(&path, "index").unwrap();
        let kept = cache.everything().unwrap();
        assert_eq!(kept.len(), 100);
        assert!(kept.keys().all(|id| id % 2 == 1));
    }

    #[test]
    fn the_cache_says_when_the_writing_has_fallen_behind() {
        let folder = tempfile::tempdir().unwrap();
        let cache = ThumbCache::open(&folder.path().join("thumbs.db"), "index").unwrap();
        let megabyte = vec![0u8; 1024 * 1024];

        let held = cache.hold_writes();
        for id in 0..7 {
            cache.save(id, 1, 1, Some(megabyte.clone())).unwrap();
        }
        assert!(!cache.is_behind());
        cache.save(7, 1, 1, Some(megabyte.clone())).unwrap();
        assert!(cache.is_behind());

        drop(held);
        cache.flush();
        assert!(!cache.is_behind());
        assert_eq!(cache.written(), 8);
    }

    #[test]
    fn saving_waits_for_room_when_far_too_much_is_unwritten() {
        let folder = tempfile::tempdir().unwrap();
        let cache = ThumbCache::open(&folder.path().join("thumbs.db"), "index").unwrap();
        cache.set_room(1_000, 3_000);

        let held = cache.hold_writes();
        for id in 0..3 {
            cache.save(id, 1, 1, Some(vec![0; 1_000])).unwrap();
        }
        thread::scope(|scope| {
            let (done, finished) = std::sync::mpsc::channel();
            let cache = &cache;
            scope.spawn(move || {
                cache.save(3, 1, 1, Some(vec![3; 10])).unwrap();
                done.send(()).unwrap();
            });
            // No room: it waits, and what is there stays usable meanwhile.
            assert!(
                finished
                    .recv_timeout(std::time::Duration::from_millis(100))
                    .is_err()
            );
            assert_eq!(cache.picture(3).unwrap(), None);
            assert_eq!(cache.picture(0).unwrap(), Some(vec![0; 1_000]));

            drop(held);
            finished
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("saving should go on once there is room");
        });
        cache.flush();
        assert_eq!(cache.written(), 4);
        assert_eq!(cache.picture(3).unwrap(), Some(vec![3; 10]));
    }

    #[test]
    fn saving_again_replaces_the_thumbnail() {
        let folder = tempfile::tempdir().unwrap();
        let cache = ThumbCache::open(&folder.path().join("thumbs.db"), "index").unwrap();

        cache.save(7, 1, 1, Some(vec![1])).unwrap();
        cache.save(7, 2, 2, Some(vec![2, 2])).unwrap();
        assert_eq!(cache.picture(7).unwrap(), Some(vec![2, 2]));

        // A picture that has stopped being readable loses its thumbnail.
        cache.save(7, 3, 3, None).unwrap();
        assert_eq!(cache.picture(7).unwrap(), None);
        assert_eq!(cache.everything().unwrap(), HashMap::from([(7, (3, 3))]));
    }

    #[test]
    fn forgetting_removes_only_the_items_named() {
        let folder = tempfile::tempdir().unwrap();
        let cache = ThumbCache::open(&folder.path().join("thumbs.db"), "index").unwrap();
        for id in 1..=3 {
            cache.save(id, 1, 1, Some(vec![id as u8])).unwrap();
        }

        cache.forget(vec![1, 3, 99]).unwrap();

        assert_eq!(cache.picture(1).unwrap(), None);
        assert_eq!(cache.picture(2).unwrap(), Some(vec![2]));
        assert_eq!(cache.everything().unwrap().len(), 1);
    }

    #[test]
    fn a_cache_made_for_another_index_is_emptied() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("thumbs.db");
        let cache = ThumbCache::open(&path, "index one").unwrap();
        cache.save(7, 1, 1, Some(vec![1])).unwrap();
        drop(cache);

        let cache = ThumbCache::open(&path, "index two").unwrap();

        assert_eq!(cache.picture(7).unwrap(), None);
        assert!(cache.everything().unwrap().is_empty());
    }

    #[test]
    fn a_damaged_cache_file_is_started_afresh() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("thumbs.db");
        fs::write(&path, b"this is not a thumbnail cache").unwrap();

        let cache = ThumbCache::open(&path, "index").unwrap();

        cache.save(7, 1, 1, Some(vec![1])).unwrap();
        assert_eq!(cache.picture(7).unwrap(), Some(vec![1]));
    }
}
