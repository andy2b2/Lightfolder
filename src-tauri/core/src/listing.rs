//! Listing one folder on disk: the first half of the "folder check".
//!
//! A listing records each photo and video's name, size, modified time, and
//! file ID without opening any file (v1 plan, section 6).

use std::io;
use std::path::Path;

use crate::media::MediaKind;

#[cfg(unix)]
#[path = "listing/unix.rs"]
mod platform;

#[cfg(windows)]
#[path = "listing/windows.rs"]
mod platform;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub kind: MediaKind,
    pub size: u64,
    /// Nanoseconds since 1 January 1970 UTC.
    pub modified_ns: i64,
    /// A number the disk gives each file that survives a rename or a move on
    /// the same disk.
    pub file_id: Option<u64>,
}

/// A subfolder worth looking into. Its file id survives a rename on the same disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subfolder {
    pub name: String,
    pub file_id: Option<u64>,
}

#[derive(Debug, Default)]
pub struct FolderListing {
    /// The photos and videos directly inside the folder.
    pub files: Vec<FileEntry>,
    /// The subfolders worth looking into.
    pub subfolders: Vec<Subfolder>,
}

/// Lists the photos, videos, and subfolders directly inside `folder`.
///
/// Left out: hidden and system folders, files and folders whose names start
/// with a dot, and links (so a link can never lead outside the library or
/// make a file appear twice).
pub fn list_folder(folder: &Path) -> io::Result<FolderListing> {
    platform::list_folder(folder)
}

fn is_dot_name(name: &str) -> bool {
    name.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn names(listing: &FolderListing) -> Vec<&str> {
        let mut names: Vec<_> = listing
            .files
            .iter()
            .map(|file| file.name.as_str())
            .collect();
        names.sort();
        names
    }

    fn file<'a>(listing: &'a FolderListing, name: &str) -> &'a FileEntry {
        listing
            .files
            .iter()
            .find(|file| file.name == name)
            .unwrap_or_else(|| panic!("{name} was not listed"))
    }

    #[test]
    fn reports_kind_size_and_modified_time_without_opening_files() {
        let folder = tempfile::tempdir().unwrap();
        let taken = UNIX_EPOCH + Duration::new(1_552_392_000, 123_456_700);
        fs::write(folder.path().join("photo.jpg"), vec![7u8; 4_321]).unwrap();
        File::options()
            .write(true)
            .open(folder.path().join("photo.jpg"))
            .unwrap()
            .set_modified(taken)
            .unwrap();
        fs::write(folder.path().join("clip.MP4"), b"").unwrap();

        let listing = list_folder(folder.path()).unwrap();

        let photo = file(&listing, "photo.jpg");
        assert_eq!(photo.kind, MediaKind::Photo);
        assert_eq!(photo.size, 4_321);
        assert_eq!(photo.modified_ns, 1_552_392_000_123_456_700);
        let clip = file(&listing, "clip.MP4");
        assert_eq!(clip.kind, MediaKind::Video);
        assert_eq!(clip.size, 0);
        let clip_modified = fs::metadata(folder.path().join("clip.MP4"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(
            clip.modified_ns as u128,
            clip_modified.duration_since(UNIX_EPOCH).unwrap().as_nanos()
        );
        assert!(clip_modified <= SystemTime::now());
    }

    #[test]
    fn lists_media_and_subfolders_but_not_other_files() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["b.png", "a.jpg", "notes.txt", "a.xmp", ".hidden.jpg"] {
            fs::write(folder.path().join(name), b"x").unwrap();
        }
        for name in ["Lisbon", "Empty", ".cache"] {
            fs::create_dir(folder.path().join(name)).unwrap();
        }

        let mut listing = list_folder(folder.path()).unwrap();

        assert_eq!(names(&listing), ["a.jpg", "b.png"]);
        listing.subfolders.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(
            listing
                .subfolders
                .iter()
                .map(|folder| folder.name.as_str())
                .collect::<Vec<_>>(),
            ["Empty", "Lisbon"]
        );
        assert!(
            listing
                .subfolders
                .iter()
                .all(|folder| folder.file_id.is_some())
        );
    }

    #[test]
    fn file_ids_tell_files_apart_and_survive_renames_and_moves() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("sub")).unwrap();
        fs::write(folder.path().join("one.jpg"), b"1").unwrap();
        fs::write(folder.path().join("two.jpg"), b"2").unwrap();

        let before = list_folder(folder.path()).unwrap();
        let one = file(&before, "one.jpg").file_id.unwrap();
        let two = file(&before, "two.jpg").file_id.unwrap();
        assert_ne!(one, two);

        fs::rename(
            folder.path().join("one.jpg"),
            folder.path().join("renamed.jpg"),
        )
        .unwrap();
        fs::rename(
            folder.path().join("two.jpg"),
            folder.path().join("sub").join("moved.jpg"),
        )
        .unwrap();

        let after = list_folder(folder.path()).unwrap();
        assert_eq!(file(&after, "renamed.jpg").file_id, Some(one));
        let sub = list_folder(&folder.path().join("sub")).unwrap();
        assert_eq!(file(&sub, "moved.jpg").file_id, Some(two));
    }

    #[test]
    fn handles_names_in_other_alphabets_and_very_long_paths() {
        let folder = tempfile::tempdir().unwrap();
        let mut deep = folder.path().to_path_buf();
        for _ in 0..8 {
            deep.push("a folder name that is fifty characters long, yes!!");
        }
        fs::create_dir_all(&deep).unwrap();
        assert!(deep.as_os_str().len() > 400);
        for name in [
            "Füße am Strand.jpg",
            "東京タワー.heic",
            "día de playa 🌊.mov",
        ] {
            fs::write(deep.join(name), b"x").unwrap();
        }

        let listing = list_folder(&deep).unwrap();

        assert_eq!(
            names(&listing),
            [
                "Füße am Strand.jpg",
                "día de playa 🌊.mov",
                "東京タワー.heic"
            ]
        );
    }

    #[test]
    fn many_entries_are_all_listed_once() {
        let folder = tempfile::tempdir().unwrap();
        for number in 0..5_000 {
            fs::write(folder.path().join(format!("IMG_{number:05}.jpg")), b"").unwrap();
        }

        let listing = list_folder(folder.path()).unwrap();

        let mut found = names(&listing);
        found.dedup();
        assert_eq!(found.len(), 5_000);
        assert_eq!(found[0], "IMG_00000.jpg");
        assert_eq!(found[4_999], "IMG_04999.jpg");
    }

    #[test]
    fn links_are_not_followed_or_listed() {
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("elsewhere.jpg"), b"x").unwrap();
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("real.jpg"), b"x").unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(outside.path(), folder.path().join("linked folder")).unwrap();
            symlink(
                outside.path().join("elsewhere.jpg"),
                folder.path().join("linked.jpg"),
            )
            .unwrap();
        }
        // Windows only lets some accounts create links. Without one, the test
        // still passes but proves nothing.
        #[cfg(windows)]
        {
            use std::os::windows::fs::{symlink_dir, symlink_file};
            let _ = symlink_dir(outside.path(), folder.path().join("linked folder"));
            let _ = symlink_file(
                outside.path().join("elsewhere.jpg"),
                folder.path().join("linked.jpg"),
            );
        }
        let links_made = ["linked folder", "linked.jpg"].iter().all(|name| {
            fs::symlink_metadata(folder.path().join(name))
                .is_ok_and(|metadata| metadata.file_type().is_symlink())
        });
        if cfg!(unix) || std::env::var_os("CI").is_some_and(|_| cfg!(windows)) {
            assert!(links_made, "the links this test needs could not be made");
        }

        let listing = list_folder(folder.path()).unwrap();

        assert_eq!(names(&listing), ["real.jpg"]);
        assert!(listing.subfolders.is_empty());
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn folders_marked_hidden_by_the_system_are_skipped() {
        use std::process::Command;

        let folder = tempfile::tempdir().unwrap();
        let hidden = folder.path().join("Hidden by the system");
        fs::create_dir(&hidden).unwrap();
        fs::create_dir(folder.path().join("Visible")).unwrap();

        #[cfg(windows)]
        let marked = Command::new("attrib").arg("+h").arg(&hidden).status();
        #[cfg(target_os = "macos")]
        let marked = Command::new("chflags").arg("hidden").arg(&hidden).status();
        assert!(marked.unwrap().success());

        let listing = list_folder(folder.path()).unwrap();

        assert_eq!(
            listing
                .subfolders
                .iter()
                .map(|folder| folder.name.as_str())
                .collect::<Vec<_>>(),
            ["Visible"]
        );
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        assert!(list_folder(&folder.path().join("gone")).is_err());
    }
}
