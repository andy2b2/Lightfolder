//! The thumbnail cache: one SQLite file, `thumbs.db`, holding a small JPEG
//! for each photo (v1 plan, sections 4 and 8).
//!
//! It is only a cache. Deleting it loses nothing: the thumbnails are made
//! again in the background.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{OptionalExtension, params};

use crate::Result;
use crate::index::Index;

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
];

/// What the cache knows about one item's thumbnail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Made {
    pub size: i64,
    pub modified_ns: i64,
    pub made_at_ms: i64,
    /// False when the file could not be read as a picture.
    pub ok: bool,
}

pub struct ThumbCache {
    store: Index,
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
        Ok(ThumbCache { store })
    }

    /// What is known about each of the given items, in the order asked.
    pub fn lookup(&self, ids: &[u32]) -> Result<Vec<Option<Made>>> {
        self.store.read(|connection| {
            let mut find = connection.prepare_cached(
                "SELECT size, modified_ns, made_at_ms, ok FROM thumbs WHERE item_id = ?1",
            )?;
            ids.iter()
                .map(|id| {
                    find.query_row([id], |row| {
                        Ok(Made {
                            size: row.get(0)?,
                            modified_ns: row.get(1)?,
                            made_at_ms: row.get(2)?,
                            ok: row.get(3)?,
                        })
                    })
                    .optional()
                })
                .collect()
        })
    }

    /// The size and modified time every thumbnail in the cache was made
    /// from, by item number.
    pub fn everything(&self) -> Result<HashMap<u32, (i64, i64)>> {
        self.store.read(|connection| {
            connection
                .prepare("SELECT item_id, size, modified_ns FROM thumbs")?
                .query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
                .collect()
        })
    }

    /// Records an item's thumbnail, or with `None` that one could not be
    /// made, replacing whatever was there. Returns when it was made, which
    /// tells one thumbnail of an item from the next.
    pub fn save(&self, id: u32, size: i64, modified_ns: i64, jpeg: Option<Vec<u8>>) -> Result<i64> {
        let made_at_ms = now_ms();
        self.store.write(move |transaction| {
            transaction
                .prepare_cached(
                    "INSERT INTO thumbs (item_id, size, modified_ns, made_at_ms, ok)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (item_id) DO UPDATE SET size = excluded.size,
                         modified_ns = excluded.modified_ns,
                         made_at_ms = excluded.made_at_ms, ok = excluded.ok",
                )?
                .execute(params![id, size, modified_ns, made_at_ms, jpeg.is_some()])?;
            match jpeg {
                Some(jpeg) => transaction
                    .prepare_cached(
                        "INSERT INTO pictures (item_id, jpeg) VALUES (?1, ?2)
                         ON CONFLICT (item_id) DO UPDATE SET jpeg = excluded.jpeg",
                    )?
                    .execute(params![id, jpeg])?,
                None => transaction
                    .prepare_cached("DELETE FROM pictures WHERE item_id = ?1")?
                    .execute([id])?,
            };
            Ok(())
        })?;
        Ok(made_at_ms)
    }

    /// An item's thumbnail as JPEG bytes, if it has one.
    pub fn picture(&self, id: u32) -> Result<Option<Vec<u8>>> {
        self.store.read(|connection| {
            connection
                .prepare_cached("SELECT jpeg FROM pictures WHERE item_id = ?1")?
                .query_row([id], |row| row.get(0))
                .optional()
        })
    }

    /// Drops the thumbnails of items that have left the index.
    pub fn forget(&self, ids: Vec<u32>) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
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
                ok: true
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
