//! The index: one SQLite file listing every photo and video the app knows
//! about (v1 plan, section 5).
//!
//! One background thread owns all writes. Reads use their own connections and
//! run in parallel with it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::{Error, Result};

/// Each entry upgrades the index layout by one version. Never edit an entry
/// that has shipped; add a new one.
const MIGRATIONS: &[&str] = &[
    // Version 1: library folders, the folders inside them, and their items.
    "
    CREATE TABLE library_folders (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        path TEXT NOT NULL UNIQUE,
        added_at_ms INTEGER NOT NULL,
        -- Empty until the first scan has finished.
        last_full_check_ms INTEGER
    );

    CREATE TABLE folders (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        library_folder_id INTEGER NOT NULL REFERENCES library_folders (id) ON DELETE CASCADE,
        -- Path below the library folder, with '/' between names. Empty for
        -- the library folder itself.
        rel_path TEXT NOT NULL,
        item_count INTEGER NOT NULL,
        UNIQUE (library_folder_id, rel_path)
    );

    CREATE TABLE items (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        folder_id INTEGER NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        -- 0 = photo, 1 = video
        kind INTEGER NOT NULL,
        size INTEGER NOT NULL,
        modified_ns INTEGER NOT NULL,
        file_id INTEGER,
        UNIQUE (folder_id, name)
    );
    ",
    // Version 2: a random name for this index. The thumbnail cache records
    // the name of the index it belongs to, so thumbnails made for one index
    // can never be shown for the items of another.
    "
    CREATE TABLE about (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) WITHOUT ROWID;

    INSERT INTO about (key, value) VALUES ('index_id', lower(hex(randomblob(16))));
    ",
    // Version 3: the details read from inside each file (v1 plan, section
    // 15). All empty until the file has been read.
    "
    -- 0 = not read yet, 1 = read
    ALTER TABLE items ADD COLUMN meta_state INTEGER NOT NULL DEFAULT 0;
    -- The date the item is sorted by, as the clock on the wall showed it:
    -- milliseconds from the start of 1970 to that date and time of day.
    ALTER TABLE items ADD COLUMN date_ms INTEGER;
    -- Where that date came from: 1 = the date taken written by the camera,
    -- 2 = a video's recording date, 3 = the file's modified time.
    ALTER TABLE items ADD COLUMN date_source INTEGER;
    -- As stored in the file, before any turning.
    ALTER TABLE items ADD COLUMN width INTEGER;
    ALTER TABLE items ADD COLUMN height INTEGER;
    -- The camera's note of which way up it was held, 1 to 8.
    ALTER TABLE items ADD COLUMN orientation INTEGER;
    ALTER TABLE items ADD COLUMN duration_ms INTEGER;
    ALTER TABLE items ADD COLUMN camera_make TEXT;
    ALTER TABLE items ADD COLUMN camera_model TEXT;
    ALTER TABLE items ADD COLUMN lens TEXT;
    ALTER TABLE items ADD COLUMN exposure_s REAL;
    ALTER TABLE items ADD COLUMN f_number REAL;
    ALTER TABLE items ADD COLUMN iso INTEGER;
    ALTER TABLE items ADD COLUMN focal_length_mm REAL;
    ALTER TABLE items ADD COLUMN latitude REAL;
    ALTER TABLE items ADD COLUMN longitude REAL;

    -- Lists the items still to be read without looking through the rest.
    CREATE INDEX items_not_read ON items (folder_id, modified_ns) WHERE meta_state = 0;
    ",
    // Version 4: how the window was left, to open the same way next time
    // (v1 plan, section 5).
    "
    CREATE TABLE settings (
        name TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) WITHOUT ROWID;
    ",
    // Version 5: far more is read from camera RAW files, iPhone photos,
    // Photoshop files and the less common kinds of picture than before, so
    // those already read are read once more. What is known of them stays
    // until then. The common kinds, read as they always were, are left.
    "
    UPDATE items SET meta_state = 0
    WHERE kind = 0
        AND lower(substr(name, -4)) NOT IN ('.jpg', '.png', '.gif', '.bmp', '.tif')
        AND lower(substr(name, -5)) NOT IN ('.jpeg', '.webp', '.tiff');
    ",
    // Version 6: a folder is watched and caught up at each start, unless it
    // is set to scan once. A folder that cannot be listed is marked offline
    // and nothing is removed from it. A folder's file id joins a rename.
    "
    ALTER TABLE library_folders ADD COLUMN watch INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE library_folders ADD COLUMN offline INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE folders ADD COLUMN file_id INTEGER;
    ",
    // Version 7: a star and a hidden mark. Hiding a folder hides everything
    // inside it. The folder file that keeps these marks is a later milestone.
    "
    ALTER TABLE items ADD COLUMN starred INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE items ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE folders ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;
    -- Empty unless something is hidden, so asking whether anything is hidden
    -- does not read the whole library.
    CREATE INDEX items_marked_hidden ON items (id) WHERE hidden = 1;
    CREATE INDEX folders_marked_hidden ON folders (id) WHERE hidden = 1;
    ",
    // Version 8: a folder whose marks could not be written beside it. The
    // marks stay in the index, and the folder list says so.
    "
    ALTER TABLE folders ADD COLUMN marks_unwritten INTEGER NOT NULL DEFAULT 0;
    ",
    // Version 9: a file change is written down before the first file moves,
    // so a crash can be finished or undone. Nothing on screen uses this yet.
    "
    CREATE TABLE operations (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        kind TEXT NOT NULL,
        state TEXT NOT NULL,
        created_ms INTEGER NOT NULL
    );

    CREATE TABLE operation_steps (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        operation_id INTEGER NOT NULL REFERENCES operations (id),
        position INTEGER NOT NULL,
        state TEXT NOT NULL,
        from_path TEXT NOT NULL,
        to_path TEXT NOT NULL,
        temp_path TEXT,
        size INTEGER NOT NULL,
        modified_ns INTEGER NOT NULL,
        note TEXT
    );
    ",
    // Version 10: a turn Lightfolder remembers when it does not change the
    // file. 1 means `orientation` is that turn, and a later reading of the
    // file must not replace it.
    "
    ALTER TABLE items ADD COLUMN orientation_kept INTEGER NOT NULL DEFAULT 0;
    ",
    // Version 11: fingerprints of file contents, for finding duplicates.
    // A row is reused only while `size` and `modified_ns` still match the
    // item. `sample` is a hash of a piece from the start and the end.
    // `whole` is a hash of the entire file, empty until that step has run.
    "
    CREATE TABLE fingerprints (
        item_id INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
        size INTEGER NOT NULL,
        modified_ns INTEGER NOT NULL,
        sample BLOB NOT NULL,
        whole BLOB
    );
    ",
    // Version 12: a folder inside one you added can be left out. The row is
    // the folder, and everything inside it, that the scan does not enter.
    // Nothing on disk is removed. The folder you added is never in this table.
    "
    CREATE TABLE folder_exclusions (
        library_folder_id INTEGER NOT NULL REFERENCES library_folders (id) ON DELETE CASCADE,
        rel_path TEXT NOT NULL,
        PRIMARY KEY (library_folder_id, rel_path)
    );
    ",
];

pub const LAYOUT_VERSION: u32 = MIGRATIONS.len() as u32;

type WriteJob = Box<dyn FnOnce(&mut Connection) + Send>;

pub struct Index {
    path: PathBuf,
    /// Both are `Some` until the index is dropped.
    writer: Option<Sender<WriteJob>>,
    writer_thread: Option<JoinHandle<()>>,
    idle_readers: Mutex<Vec<Connection>>,
}

impl Index {
    /// Opens the index file, creating or upgrading it as needed.
    pub fn open(path: &Path) -> Result<Index> {
        Index::open_with(path, MIGRATIONS, "index-writer")
    }

    /// Opens a file with a layout of its own. The thumbnail cache is kept
    /// in a second file that works the same way as the index.
    pub(crate) fn open_with(
        path: &Path,
        migrations: &'static [&'static str],
        writer_name: &str,
    ) -> Result<Index> {
        let mut connection = Connection::open(path)?;
        configure(&connection)?;
        // WAL lets reads carry on while a write is in progress.
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        migrate(&mut connection, migrations)?;

        let (writer, jobs) = mpsc::channel::<WriteJob>();
        let writer_thread = thread::Builder::new()
            .name(writer_name.into())
            .spawn(move || {
                for job in jobs {
                    job(&mut connection);
                }
            })?;

        Ok(Index {
            path: path.to_path_buf(),
            writer: Some(writer),
            writer_thread: Some(writer_thread),
            idle_readers: Mutex::new(Vec::new()),
        })
    }

    /// Runs `work` on the writer thread, inside one all-or-nothing
    /// transaction, and waits for its result.
    pub fn write<T, F>(&self, work: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&rusqlite::Transaction<'_>) -> rusqlite::Result<T> + Send + 'static,
    {
        let (reply, result) = mpsc::sync_channel(1);
        let job: WriteJob = Box::new(move |connection| {
            let outcome = (|| {
                let transaction = connection.transaction()?;
                let value = work(&transaction)?;
                transaction.commit()?;
                Ok(value)
            })();
            let _ = reply.send(outcome);
        });
        self.writer
            .as_ref()
            .ok_or_else(writer_stopped)?
            .send(job)
            .map_err(|_| writer_stopped())
            .and_then(|()| result.recv().map_err(|_| writer_stopped()))?
            .map_err(Error::Index)
    }

    /// Runs `work` on the calling thread with a read-only connection.
    pub fn read<T>(&self, work: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        let idle = self.idle_readers.lock().unwrap().pop();
        let connection = match idle {
            Some(connection) => connection,
            None => {
                let connection =
                    Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
                configure(&connection)?;
                connection
            }
        };
        let outcome = work(&connection);
        self.idle_readers.lock().unwrap().push(connection);
        Ok(outcome?)
    }
}

impl Drop for Index {
    /// Finishes the writes already asked for and closes the index file.
    fn drop(&mut self) {
        // The readers are closed first so that the writer is the last one
        // out. SQLite then folds its side file of recent changes (`-wal`)
        // into the index file, leaving everything in the one file.
        self.idle_readers
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        drop(self.writer.take());
        if let Some(thread) = self.writer_thread.take() {
            let _ = thread.join();
        }
    }
}

fn writer_stopped() -> Error {
    Error::Io(std::io::Error::other("the index writer has stopped"))
}

fn configure(connection: &Connection) -> rusqlite::Result<()> {
    connection.busy_timeout(Duration::from_secs(10))?;
    connection.pragma_update(None, "foreign_keys", true)
}

fn migrate(connection: &mut Connection, migrations: &[&str]) -> Result<()> {
    let supported = migrations.len() as u32;
    let found: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if found > supported {
        return Err(Error::IndexTooNew { found, supported });
    }
    for (step, migration) in migrations.iter().enumerate().skip(found as usize) {
        let transaction = connection.transaction()?;
        transaction.execute_batch(migration)?;
        transaction.pragma_update(None, "user_version", step as u32 + 1)?;
        transaction.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout_version(path: &Path) -> u32 {
        Connection::open(path)
            .unwrap()
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn a_new_index_gets_the_current_layout() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("index.db");

        let index = Index::open(&path).unwrap();

        assert_eq!(layout_version(&path), LAYOUT_VERSION);
        let tables: i64 = index
            .read(|connection| {
                connection.query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type = 'table'
                     AND name IN ('library_folders', 'folders', 'items')",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(tables, 3);
    }

    #[test]
    fn an_index_from_before_has_its_raw_files_and_iphone_photos_read_again() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("index.db");
        // The index as the versions before this one laid it out, with
        // every file read.
        let before = Index::open_with(&path, &MIGRATIONS[..4], "test-writer").unwrap();
        let names = [
            ("a.jpg", 0),
            ("b.JPEG", 0),
            ("c.png", 0),
            ("d.tiff", 0),
            ("e.webp", 0),
            ("f.CR2", 0),
            ("g.heic", 0),
            ("h.psd", 0),
            ("i.dng", 0),
            ("j", 0),
            // A video.
            ("k.mov", 1),
        ];
        before
            .write(move |transaction| {
                transaction.execute_batch(
                    "INSERT INTO library_folders (id, path, added_at_ms) VALUES (1, '/p', 0);
                     INSERT INTO folders (id, library_folder_id, rel_path, item_count)
                         VALUES (1, 1, '', 11);",
                )?;
                for (name, kind) in names {
                    transaction.execute(
                        "INSERT INTO items
                             (folder_id, name, kind, size, modified_ns, meta_state, date_ms, camera_model)
                         VALUES (1, ?1, ?2, 10, 20, 1, 5000, 'A camera')",
                        (name, kind),
                    )?;
                }
                Ok(())
            })
            .unwrap();
        drop(before);

        let index = Index::open(&path).unwrap();

        assert_eq!(layout_version(&path), LAYOUT_VERSION);
        let to_read: Vec<String> = index
            .read(|connection| {
                connection
                    .prepare("SELECT name FROM items WHERE meta_state = 0 ORDER BY name")?
                    .query_map([], |row| row.get(0))?
                    .collect()
            })
            .unwrap();
        assert_eq!(to_read, ["f.CR2", "g.heic", "h.psd", "i.dng", "j"]);
        // What was known is kept until each is read again.
        let known: i64 = index
            .read(|connection| {
                connection.query_row(
                    "SELECT count(*) FROM items WHERE date_ms = 5000 AND camera_model = 'A camera'",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(known, 11);
    }

    #[test]
    fn closing_leaves_everything_in_the_one_index_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("index.db");

        let index = Index::open(&path).unwrap();
        index
            .write(|transaction| {
                transaction.execute(
                    "INSERT INTO library_folders (path, added_at_ms) VALUES ('/photos', 1)",
                    [],
                )
            })
            .unwrap();
        // Reading opens a second connection, which must not hold things up.
        index
            .read(|connection| {
                connection.query_row("SELECT count(*) FROM library_folders", [], |row| {
                    row.get::<_, i64>(0)
                })
            })
            .unwrap();
        drop(index);

        // A copy of the one file, taken alone, has the row.
        let copy = folder.path().join("copy.db");
        std::fs::copy(&path, &copy).unwrap();
        let rows: i64 = Connection::open(&copy)
            .unwrap()
            .query_row("SELECT count(*) FROM library_folders", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 1);
        assert!(!folder.path().join("index.db-wal").exists());
    }

    #[test]
    fn what_is_written_is_still_there_after_reopening() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("index.db");

        let index = Index::open(&path).unwrap();
        index
            .write(|transaction| {
                transaction.execute(
                    "INSERT INTO library_folders (path, added_at_ms) VALUES ('/photos', 1)",
                    [],
                )
            })
            .unwrap();
        drop(index);

        let index = Index::open(&path).unwrap();
        let path_found: String = index
            .read(|connection| {
                connection.query_row("SELECT path FROM library_folders", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(path_found, "/photos");
    }

    #[test]
    fn a_failed_write_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let index = Index::open(&folder.path().join("index.db")).unwrap();

        let outcome = index.write(|transaction| {
            transaction.execute(
                "INSERT INTO library_folders (path, added_at_ms) VALUES ('/photos', 1)",
                [],
            )?;
            transaction.execute("INSERT INTO no_such_table VALUES (1)", [])
        });

        assert!(outcome.is_err());
        let rows: i64 = index
            .read(|connection| {
                connection.query_row("SELECT count(*) FROM library_folders", [], |row| row.get(0))
            })
            .unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn an_index_from_a_newer_version_is_refused_and_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("index.db");
        drop(Index::open(&path).unwrap());
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", LAYOUT_VERSION + 1)
            .unwrap();

        let outcome = Index::open(&path);

        assert!(matches!(outcome, Err(Error::IndexTooNew { .. })));
        assert_eq!(layout_version(&path), LAYOUT_VERSION + 1);
    }
}
