//! The one door through which the core opens a photo or video.
//!
//! OneDrive and iCloud can list a file in a folder while keeping its
//! contents online only. Opening or reading such a file makes the system
//! download it. Lightfolder never does that on its own initiative (v1 plan,
//! sections 2, 6, and 8), so every part of the core that wants to look
//! inside a file must come through here, where the file is checked first.
//!
//! Checking reads the file's attributes, which are kept on this computer
//! even when the contents are not, and so downloads nothing.

use std::fs::{self, File, Metadata};
use std::io;
use std::path::Path;

/// What came of asking to look inside a file.
#[derive(Debug)]
pub enum Opened {
    /// The contents are on this computer.
    File(File),
    /// The contents are online only. Nothing was opened.
    CloudOnly,
}

/// How the core reaches files. Tests put their own in its place to act out
/// cloud-only files on a computer that has none.
pub trait Disk: Send + Sync {
    /// Opens a file for reading, unless its contents are online only.
    fn open(&self, path: &Path) -> io::Result<Opened>;

    /// Says whether a file's contents are online only, without opening it.
    fn is_cloud_only(&self, path: &Path) -> io::Result<bool>;
}

/// The real disk.
pub struct RealDisk;

impl Disk for RealDisk {
    fn open(&self, path: &Path) -> io::Result<Opened> {
        // Asking about the path itself, not what a link at that path points
        // to: links are never followed (v1 plan, section 6).
        let before = fs::symlink_metadata(path)?;
        if !before.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not an ordinary file",
            ));
        }
        if cloud_only(&before) {
            return Ok(Opened::CloudOnly);
        }

        let file = platform::open(path)?;
        // Asked again of the open file, in case the sync program took the
        // contents away between the first look and the opening. Nothing has
        // been read yet, so nothing has been downloaded.
        if cloud_only(&file.metadata()?) {
            return Ok(Opened::CloudOnly);
        }
        Ok(Opened::File(file))
    }

    fn is_cloud_only(&self, path: &Path) -> io::Result<bool> {
        Ok(cloud_only(&fs::symlink_metadata(path)?))
    }
}

fn cloud_only(metadata: &Metadata) -> bool {
    platform::marks_cloud_only(platform::marks(metadata))
}

/// Tells the system that this thread must never cause a download. On a Mac
/// this makes reading an online-only file fail instead of fetching it: a
/// second lock behind the check in `RealDisk::open`. Elsewhere there is no
/// such setting and this does nothing.
pub fn forbid_downloads_on_this_thread() {
    platform::forbid_downloads_on_this_thread();
}

/// The same for a helper program about to be started: nothing it reads may
/// cause a download. A third lock, behind the two described in
/// `thumbs::video`. Does nothing except on a Mac.
pub fn forbid_downloads_in(helper: &mut std::process::Command) {
    platform::forbid_downloads_in(helper);
}

/// Whether reading failed because the system refused to download the file,
/// as it does after `forbid_downloads_on_this_thread`.
pub fn download_was_refused(error: &io::Error) -> bool {
    platform::download_was_refused(error)
}

#[cfg(windows)]
mod platform {
    use std::fs::{File, Metadata, OpenOptions};
    use std::io;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::path::Path;

    /// The file's contents are in remote storage.
    const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
    /// Opening the file would fetch it.
    const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
    /// Reading the file would fetch it. OneDrive's "online-only" files.
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    /// Asks storage systems not to bring a file back to this computer.
    const FILE_FLAG_OPEN_NO_RECALL: u32 = 0x0010_0000;

    pub fn marks(metadata: &Metadata) -> u32 {
        metadata.file_attributes()
    }

    pub fn marks_cloud_only(attributes: u32) -> bool {
        attributes
            & (FILE_ATTRIBUTE_OFFLINE
                | FILE_ATTRIBUTE_RECALL_ON_OPEN
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
            != 0
    }

    pub fn open(path: &Path) -> io::Result<File> {
        // The attribute check is what keeps cloud-only files closed. The
        // flag is a second request to the same end, for storage systems
        // that honour it.
        OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_NO_RECALL)
            .open(path)
    }

    pub fn forbid_downloads_on_this_thread() {}

    pub fn forbid_downloads_in(_helper: &mut std::process::Command) {}

    pub fn download_was_refused(_error: &io::Error) -> bool {
        false
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::c_int;
    use std::fs::{File, Metadata};
    use std::io;
    use std::os::macos::fs::MetadataExt;
    use std::path::Path;

    /// Set on a file whose contents iCloud (or another sync program) keeps
    /// online only. From `<sys/stat.h>`.
    const SF_DATALESS: u32 = 0x4000_0000;

    // From `<sys/resource.h>`.
    const IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES: c_int = 3;
    const IOPOL_SCOPE_PROCESS: c_int = 0;
    const IOPOL_SCOPE_THREAD: c_int = 1;
    const IOPOL_MATERIALIZE_DATALESS_FILES_OFF: c_int = 1;
    /// "Resource deadlock avoided": what reading an online-only file fails
    /// with once downloads are forbidden.
    const EDEADLK: i32 = 11;

    unsafe extern "C" {
        fn setiopolicy_np(iotype: c_int, scope: c_int, policy: c_int) -> c_int;
    }

    pub fn marks(metadata: &Metadata) -> u32 {
        metadata.st_flags()
    }

    pub fn marks_cloud_only(flags: u32) -> bool {
        flags & SF_DATALESS != 0
    }

    pub fn open(path: &Path) -> io::Result<File> {
        File::open(path)
    }

    pub fn forbid_downloads_on_this_thread() {
        // SAFETY: a plain system call taking three numbers. It changes a
        // setting of the calling thread only. Older systems that do not
        // know the setting refuse it, which is harmless.
        unsafe {
            setiopolicy_np(
                IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES,
                IOPOL_SCOPE_THREAD,
                IOPOL_MATERIALIZE_DATALESS_FILES_OFF,
            );
        }
    }

    pub fn forbid_downloads_in(helper: &mut std::process::Command) {
        use std::os::unix::process::CommandExt;
        // SAFETY: the closure runs in the new process just before the
        // helper's program takes it over, and makes one plain system call
        // taking three numbers, which is allowed there. The setting covers
        // the whole of the new process and nothing of this one.
        unsafe {
            helper.pre_exec(|| {
                setiopolicy_np(
                    IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES,
                    IOPOL_SCOPE_PROCESS,
                    IOPOL_MATERIALIZE_DATALESS_FILES_OFF,
                );
                Ok(())
            });
        }
    }

    pub fn download_was_refused(error: &io::Error) -> bool {
        error.raw_os_error() == Some(EDEADLK)
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use std::fs::{File, Metadata};
    use std::io;
    use std::path::Path;

    pub fn marks(_metadata: &Metadata) -> u32 {
        0
    }

    pub fn marks_cloud_only(_marks: u32) -> bool {
        false
    }

    pub fn open(path: &Path) -> io::Result<File> {
        File::open(path)
    }

    pub fn forbid_downloads_on_this_thread() {}

    pub fn forbid_downloads_in(_helper: &mut std::process::Command) {}

    pub fn download_was_refused(_error: &io::Error) -> bool {
        false
    }
}

/// A disk for tests, shared by everything that opens photo files.
#[cfg(test)]
pub(crate) mod testing {
    use std::collections::HashSet;
    use std::io;
    use std::path::Path;
    use std::sync::{Condvar, Mutex};

    use super::{Disk, Opened, RealDisk};

    /// The real disk, with three additions: named files can be made to look
    /// cloud-only, every file opened is written down, and opening can be held
    /// up until the test lets it go.
    #[derive(Default)]
    pub(crate) struct TestDisk {
        cloud_only: Mutex<HashSet<String>>,
        opened: Mutex<Vec<String>>,
        held: Mutex<bool>,
        released: Condvar,
    }

    impl TestDisk {
        fn name(path: &Path) -> String {
            path.file_name().unwrap().to_string_lossy().into_owned()
        }

        fn is_marked(&self, path: &Path) -> bool {
            self.cloud_only.lock().unwrap().contains(&Self::name(path))
        }

        pub(crate) fn mark_cloud_only(&self, name: &str) {
            self.cloud_only.lock().unwrap().insert(name.to_owned());
        }

        pub(crate) fn download(&self, name: &str) {
            self.cloud_only.lock().unwrap().remove(name);
        }

        pub(crate) fn opened(&self) -> Vec<String> {
            self.opened.lock().unwrap().clone()
        }

        pub(crate) fn hold(&self) {
            *self.held.lock().unwrap() = true;
        }

        pub(crate) fn release(&self) {
            *self.held.lock().unwrap() = false;
            self.released.notify_all();
        }
    }

    impl Disk for TestDisk {
        fn open(&self, path: &Path) -> io::Result<Opened> {
            if self.is_marked(path) {
                return Ok(Opened::CloudOnly);
            }
            self.opened.lock().unwrap().push(Self::name(path));
            let held = self.held.lock().unwrap();
            drop(self.released.wait_while(held, |held| *held).unwrap());
            RealDisk.open(path)
        }

        fn is_cloud_only(&self, path: &Path) -> io::Result<bool> {
            Ok(self.is_marked(path))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn a_file_on_this_computer_is_opened() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("photo.jpg");
        fs::write(&path, b"picture").unwrap();

        assert!(!RealDisk.is_cloud_only(&path).unwrap());
        let Opened::File(mut file) = RealDisk.open(&path).unwrap() else {
            panic!("an ordinary file was taken for a cloud-only one");
        };
        let mut contents = String::new();
        file.read_to_string(&mut contents).unwrap();
        assert_eq!(contents, "picture");
    }

    #[test]
    fn folders_and_missing_files_are_not_opened() {
        let folder = tempfile::tempdir().unwrap();

        assert!(RealDisk.open(folder.path()).is_err());
        assert!(RealDisk.open(&folder.path().join("gone.jpg")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("real.jpg");
        fs::write(&target, b"picture").unwrap();
        let link = folder.path().join("link.jpg");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        assert!(RealDisk.open(&link).is_err());
    }

    /// Windows lets any program mark a file "offline", which is one of the
    /// marks OneDrive puts on its online-only files. That makes this the one
    /// cloud-only check that can be acted out for real on a test machine.
    #[cfg(windows)]
    #[test]
    fn a_file_windows_marks_offline_is_never_opened() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("photo.jpg");
        fs::write(&path, b"picture").unwrap();
        let marked = std::process::Command::new("attrib")
            .arg("+O")
            .arg(&path)
            .status()
            .unwrap();
        assert!(marked.success());

        assert!(RealDisk.is_cloud_only(&path).unwrap());
        assert!(matches!(RealDisk.open(&path).unwrap(), Opened::CloudOnly));

        let unmarked = std::process::Command::new("attrib")
            .arg("-O")
            .arg(&path)
            .status()
            .unwrap();
        assert!(unmarked.success());
        assert!(matches!(RealDisk.open(&path).unwrap(), Opened::File(_)));
    }

    #[cfg(windows)]
    #[test]
    fn every_windows_cloud_mark_counts() {
        // Offline, recall on open, recall on data access.
        for attributes in [0x1000, 0x4_0000, 0x40_0000, 0x50_1620] {
            assert!(platform::marks_cloud_only(attributes), "{attributes:#x}");
        }
        // Ordinary, archive, read-only, "always keep on this device".
        for attributes in [0x80, 0x20, 0x21, 0x8_0020] {
            assert!(!platform::marks_cloud_only(attributes), "{attributes:#x}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_mac_cloud_mark_counts() {
        assert!(platform::marks_cloud_only(0x4000_0000));
        assert!(platform::marks_cloud_only(0x4000_0020));
        assert!(!platform::marks_cloud_only(0));
        assert!(!platform::marks_cloud_only(0x20));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn forbidding_downloads_leaves_ordinary_files_readable() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("photo.jpg");
        fs::write(&path, b"picture").unwrap();

        std::thread::spawn(move || {
            forbid_downloads_on_this_thread();
            assert_eq!(fs::read(&path).unwrap(), b"picture");
        })
        .join()
        .unwrap();
    }
}
