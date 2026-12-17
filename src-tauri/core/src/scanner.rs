//! Walks a library folder and all its subfolders on several threads, listing
//! each one (v1 plan, section 6, "Listing").

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Condvar, Mutex};
use std::thread;

use crate::listing::{FileEntry, list_folder};
use crate::pace::Pace;

/// The photos and videos found directly inside one folder.
#[derive(Debug)]
pub struct ScannedFolder {
    /// Path below the scanned folder, with '/' between names. Empty for the
    /// scanned folder itself.
    pub rel_path: String,
    /// Survives a rename of this folder on the same disk. Empty for the
    /// library folder itself.
    pub file_id: Option<u64>,
    pub files: Vec<FileEntry>,
}

/// A folder that was listed, including one with no photos or videos of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedFolder {
    pub rel_path: String,
    pub file_id: Option<u64>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ScanSummary {
    /// Subfolders that could not be listed, for example for lack of permission.
    pub unreadable_folders: u64,
    pub cancelled: bool,
    /// Every folder that was listed, including ones with nothing in them.
    pub listed: Vec<ListedFolder>,
    /// Folders that could not be listed, as paths below the library folder.
    /// Their contents are left untouched.
    pub failed: Vec<String>,
}

struct Pending {
    rel_path: String,
    file_id: Option<u64>,
}

struct Queue {
    waiting: VecDeque<Pending>,
    /// Folders waiting plus folders being listed right now.
    unfinished: usize,
}

/// Lists `root` and everything below it, calling `on_folder` on the calling
/// thread for each folder that has photos or videos directly inside.
///
/// `skip` names a folder, by its path below `root`, that is left out along
/// with everything inside it. That folder is not listed: listing is the
/// only look this walk takes, and a skipped folder is not even listed.
/// Fails only when `root` itself cannot be listed. Setting `cancel` stops
/// the walk early.
///
/// `pace`, when there is one, is the allowance this walk shares with
/// thumbnail making and reading details. Without one, the walk uses as
/// many threads as it always has, which is what the speed check measures.
pub fn scan(
    root: &Path,
    cancel: &AtomicBool,
    skip: &(dyn Fn(&str) -> bool + Sync),
    pace: Option<&Pace>,
    mut on_folder: impl FnMut(ScannedFolder),
) -> io::Result<ScanSummary> {
    let root_listing = list_folder(root)?;
    let waiting: VecDeque<Pending> = root_listing
        .subfolders
        .into_iter()
        .filter(|folder| !skip(&folder.name))
        .map(|folder| Pending {
            rel_path: folder.name,
            file_id: folder.file_id,
        })
        .collect();

    let walk = Walk {
        queue: Mutex::new(Queue {
            unfinished: waiting.len(),
            waiting,
        }),
        work_available: Condvar::new(),
        unreadable: Mutex::new(0),
        listed: Mutex::new(vec![ListedFolder {
            rel_path: String::new(),
            file_id: None,
        }]),
        failed: Mutex::new(Vec::new()),
    };

    if !root_listing.files.is_empty() {
        on_folder(ScannedFolder {
            rel_path: String::new(),
            file_id: None,
            files: root_listing.files,
        });
    }

    let workers = listing_threads(pace);
    // A small buffer, so listing waits when the index cannot keep up.
    let (found, results) = mpsc::sync_channel::<ScannedFolder>(64);

    thread::scope(|scope| {
        let walk = &walk;
        for _ in 0..workers {
            let found = found.clone();
            scope.spawn(move || worker(root, cancel, skip, pace, walk, found));
        }
        drop(found);
        for folder in results {
            on_folder(folder);
        }
    });

    Ok(ScanSummary {
        unreadable_folders: walk.unreadable.into_inner().unwrap(),
        cancelled: cancel.load(Ordering::Relaxed),
        listed: walk.listed.into_inner().unwrap(),
        failed: walk.failed.into_inner().unwrap(),
    })
}

struct Walk {
    queue: Mutex<Queue>,
    work_available: Condvar,
    unreadable: Mutex<u64>,
    listed: Mutex<Vec<ListedFolder>>,
    failed: Mutex<Vec<String>>,
}

/// Threads that list folders. With a pace, enough that raising the allowance
/// during a long scan can use them, and never more than the walk has ever used.
fn listing_threads(pace: Option<&Pace>) -> usize {
    let usual = thread::available_parallelism()
        .map_or(4, |count| count.get())
        .clamp(2, 8);
    match pace {
        Some(pace) => pace.max_processors().clamp(1, usual),
        None => usual,
    }
}

fn worker(
    root: &Path,
    cancel: &AtomicBool,
    skip: &(dyn Fn(&str) -> bool + Sync),
    pace: Option<&Pace>,
    walk: &Walk,
    found: SyncSender<ScannedFolder>,
) {
    if pace.is_some() {
        crate::pace::prefer_background();
    }
    loop {
        let Pending { rel_path, file_id } = {
            let mut queue = walk.queue.lock().unwrap();
            loop {
                if cancel.load(Ordering::Relaxed) {
                    queue.waiting.clear();
                    queue.unfinished = 0;
                    walk.work_available.notify_all();
                    return;
                }
                if let Some(pending) = queue.waiting.pop_front() {
                    break pending;
                }
                if queue.unfinished == 0 {
                    return;
                }
                queue = walk.work_available.wait(queue).unwrap();
            }
        };

        // The folder may have been excluded after it was queued. Leave it
        // unlisted, so nothing inside it is opened or even named.
        let mut subfolders = Vec::new();
        if !skip(&rel_path) {
            // Held only while this folder is listed, then given back so a
            // thumbnail or a details read can use the same allowance.
            let _permit = pace.map(Pace::enter);
            match list_folder(&absolute(root, &rel_path)) {
                Ok(listing) => {
                    subfolders = listing.subfolders;
                    walk.listed.lock().unwrap().push(ListedFolder {
                        rel_path: rel_path.clone(),
                        file_id,
                    });
                    if !listing.files.is_empty() {
                        let scanned = ScannedFolder {
                            rel_path: rel_path.clone(),
                            file_id,
                            files: listing.files,
                        };
                        if found.send(scanned).is_err() {
                            cancel.store(true, Ordering::Relaxed);
                        }
                    }
                }
                Err(_) => {
                    *walk.unreadable.lock().unwrap() += 1;
                    walk.failed.lock().unwrap().push(rel_path.clone());
                }
            }
        }

        let children: Vec<Pending> = subfolders
            .into_iter()
            .filter_map(|folder| {
                let rel_path = format!("{rel_path}/{}", folder.name);
                if skip(&rel_path) {
                    None
                } else {
                    Some(Pending {
                        rel_path,
                        file_id: folder.file_id,
                    })
                }
            })
            .collect();
        let mut queue = walk.queue.lock().unwrap();
        queue.unfinished = queue.unfinished.saturating_sub(1) + children.len();
        queue.waiting.extend(children);
        walk.work_available.notify_all();
    }
}

/// Turns a path below the root, written with '/', back into a real path.
pub fn absolute(root: &Path, rel_path: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    path.extend(rel_path.split('/').filter(|name| !name.is_empty()));
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::fs;

    fn scan_all(root: &Path) -> (BTreeMap<String, Vec<String>>, ScanSummary) {
        let mut folders = BTreeMap::new();
        let summary = scan(root, &AtomicBool::new(false), &|_| false, None, |folder| {
            let mut names: Vec<_> = folder.files.into_iter().map(|file| file.name).collect();
            names.sort();
            assert!(folders.insert(folder.rel_path, names).is_none());
        })
        .unwrap();
        (folders, summary)
    }

    fn touch(path: PathBuf) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }

    #[test]
    fn finds_photos_and_videos_at_every_depth() {
        let root = tempfile::tempdir().unwrap();
        touch(root.path().join("top.jpg"));
        touch(root.path().join("2019/Lisbon/IMG_1.JPG"));
        touch(root.path().join("2019/Lisbon/clip.mov"));
        touch(root.path().join("2019/Lisbon/notes.txt"));
        touch(root.path().join("2019/Birthday/cake.heic"));
        touch(root.path().join("2018/a/b/c/d/deep.png"));
        fs::create_dir_all(root.path().join("empty/also empty")).unwrap();

        let (folders, summary) = scan_all(root.path());

        let expected: BTreeMap<String, Vec<String>> = [
            ("", vec!["top.jpg"]),
            ("2018/a/b/c/d", vec!["deep.png"]),
            ("2019/Birthday", vec!["cake.heic"]),
            ("2019/Lisbon", vec!["IMG_1.JPG", "clip.mov"]),
        ]
        .into_iter()
        .map(|(path, names)| {
            (
                path.to_string(),
                names.into_iter().map(String::from).collect(),
            )
        })
        .collect();
        assert_eq!(folders, expected);
        assert_eq!(summary.unreadable_folders, 0);
        assert!(!summary.cancelled);
        assert!(summary.failed.is_empty());
        assert!(
            summary
                .listed
                .iter()
                .any(|folder| folder.rel_path == "2019/Lisbon")
        );
    }

    #[test]
    fn skips_dot_folders_and_dot_files() {
        let root = tempfile::tempdir().unwrap();
        touch(root.path().join("seen.jpg"));
        touch(root.path().join("._seen.jpg"));
        touch(root.path().join(".thumbnails/hidden.jpg"));
        touch(root.path().join("album/.cache/deeper/hidden.jpg"));

        let (folders, _) = scan_all(root.path());

        assert_eq!(folders.len(), 1);
        assert_eq!(folders[""], vec!["seen.jpg"]);
    }

    #[test]
    fn handles_a_folder_with_many_files_and_many_subfolders() {
        let root = tempfile::tempdir().unwrap();
        for folder in 0..40 {
            for file in 0..25 {
                touch(root.path().join(format!("f{folder}/img{file}.jpg")));
            }
        }
        for file in 0..3_000 {
            touch(root.path().join(format!("big/img{file}.jpg")));
        }

        let (folders, _) = scan_all(root.path());

        assert_eq!(folders.len(), 41);
        assert_eq!(folders["big"].len(), 3_000);
        assert_eq!(folders.values().map(Vec::len).sum::<usize>(), 4_000);
    }

    #[test]
    fn fails_when_the_folder_itself_cannot_be_listed() {
        let root = tempfile::tempdir().unwrap();
        let outcome = scan(
            &root.path().join("not there"),
            &AtomicBool::new(false),
            &|_| false,
            None,
            |_| {},
        );
        assert!(outcome.is_err());
    }

    #[test]
    fn stops_early_when_cancelled() {
        let root = tempfile::tempdir().unwrap();
        for folder in 0..500 {
            touch(root.path().join(format!("f{folder}/img.jpg")));
        }
        let cancel = AtomicBool::new(false);
        let mut seen = 0;

        let summary = scan(root.path(), &cancel, &|_| false, None, |_| {
            seen += 1;
            cancel.store(true, Ordering::Relaxed);
        })
        .unwrap();

        assert!(summary.cancelled);
        assert!(seen < 500, "saw all {seen} folders despite cancelling");
    }

    #[test]
    fn leaves_out_an_excluded_folder_and_everything_inside_it() {
        let root = tempfile::tempdir().unwrap();
        touch(root.path().join("keep/a.jpg"));
        touch(root.path().join("drop/b.jpg"));
        touch(root.path().join("drop/nested/c.jpg"));

        let mut folders = BTreeMap::new();
        let summary = scan(
            root.path(),
            &AtomicBool::new(false),
            &|rel| rel == "drop" || rel.starts_with("drop/"),
            None,
            |folder| {
                let mut names: Vec<_> = folder.files.into_iter().map(|file| file.name).collect();
                names.sort();
                folders.insert(folder.rel_path, names);
            },
        )
        .unwrap();

        assert_eq!(folders.keys().cloned().collect::<Vec<_>>(), vec!["keep"]);
        assert!(
            summary
                .listed
                .iter()
                .all(|folder| folder.rel_path != "drop" && !folder.rel_path.starts_with("drop/"))
        );
    }
}
