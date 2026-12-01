//! Saves an exact copy of a photo or video somewhere the user chose.
//!
//! The original is only ever read. The rules for the place the copy goes
//! are the plan's rules for changing files (v1 plan, section 12):
//!
//! - A file already there is replaced only when the system's save dialog
//!   was told yes (`CopyJob::replace`). A folder, a link, and the original
//!   itself are never replaced. Saving several files into a folder does
//!   not replace.
//! - The copy is written under a temporary name first, compared with the
//!   original byte for byte, and only then given its final name. A copy
//!   that was cut short, or did not come out identical, never carries the
//!   name the user asked for.
//! - A file whose contents are online only is never opened, because that
//!   would download it (v1 plan, sections 2 and 8).

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::disk::{self, Disk, Opened};

/// Read and compared this much at a time.
const CHUNK: usize = 1024 * 1024;

/// Temporary names end with this, so that one left behind (the computer
/// lost power mid-copy) says what it is.
const UNFINISHED: &str = "lightfolder-unfinished";

/// Why no copy was saved. In every case the original is untouched and no
/// file carries the name the user asked for.
#[derive(Debug)]
pub enum SaveError {
    /// The original's contents are online only. It was not opened.
    CloudOnly,
    /// A file with the chosen name is already there. It was left alone.
    AlreadyThere,
    /// The copy was stopped before it was given its name.
    Cancelled,
    /// The original could not be read.
    Read(io::Error),
    /// The copy could not be written.
    Write(io::Error),
    /// The copy did not come out identical, or the original changed while
    /// it was being copied.
    NotIdentical,
}

impl SaveError {
    /// The reason in words for the person using the app. `name` is the
    /// original's file name and `copy` the name the copy was to have.
    pub fn in_words(&self, name: &str, copy: &str) -> String {
        match self {
            SaveError::CloudOnly => format!(
                "{name} is online only: OneDrive or iCloud keeps it, and it is not on this computer. Lightfolder never downloads a file by itself, so no copy was saved. It can be saved once it is on this computer."
            ),
            SaveError::AlreadyThere => format!(
                "A file named {copy} is already in that folder. Lightfolder never replaces a file, so nothing was saved. Save the copy under another name."
            ),
            SaveError::Cancelled => "The copy was stopped. Nothing was saved.".to_owned(),
            SaveError::Read(error) => {
                format!("{name} could not be read, so no copy was saved. ({error})")
            }
            SaveError::Write(error) => match error.kind() {
                io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                    "There is not enough free space on that disk. Nothing was saved.".to_owned()
                }
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                    "Lightfolder is not allowed to write in that folder. Nothing was saved."
                        .to_owned()
                }
                io::ErrorKind::NotFound => {
                    "That folder is no longer there. Nothing was saved.".to_owned()
                }
                _ => format!("The copy could not be written. Nothing was saved. ({error})"),
            },
            SaveError::NotIdentical => format!(
                "The copy of {name} did not come out identical to the original, so it was removed and nothing was saved. Try again."
            ),
        }
    }
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.in_words("The file", "the copy"))
    }
}

impl std::error::Error for SaveError {}

/// How one copy is written. `replace` is set only when the system's save
/// dialog asked about a file that is already there and was told yes.
pub struct CopyJob<'a> {
    pub replace: bool,
    /// Set when the person using the app presses Cancel.
    pub cancelled: Option<&'a AtomicBool>,
    /// Called with bytes written and the original's size, as the copy is
    /// written. Not called while the copy is read back to be checked.
    pub on_bytes: Option<&'a dyn Fn(u64, u64)>,
}

impl CopyJob<'static> {
    pub fn plain() -> Self {
        Self {
            replace: false,
            cancelled: None,
            on_bytes: None,
        }
    }
}

/// Saves an exact copy of `original` as `destination`, never replacing a
/// file that is already there.
///
/// On success `destination` holds the same bytes as the original and
/// carries its modified time, as a copy made in the file manager does. On
/// failure nothing is left behind.
pub fn save_copy(disk: &dyn Disk, original: &Path, destination: &Path) -> Result<(), SaveError> {
    save_with(disk, original, destination, &CopyJob::plain())
}

/// The same, with the choices in `job`.
pub fn save_with(
    disk: &dyn Disk,
    original: &Path,
    destination: &Path,
    job: &CopyJob<'_>,
) -> Result<(), SaveError> {
    // On a Mac, reading an online-only file on this thread now fails
    // instead of downloading it: a second lock behind the check in `open`.
    disk::forbid_downloads_on_this_thread();
    // Saving a file over itself would destroy it. Refused before anything
    // is written, whether or not a replace was asked for.
    if same_file(original, destination) {
        return Err(SaveError::AlreadyThere);
    }
    // Asked without following a link: a link or a folder with that name is
    // never replaced. An ordinary file is replaced only when the save
    // dialog was told yes.
    if let Ok(there) = fs::symlink_metadata(destination) {
        let ordinary = there.file_type().is_file() && !there.file_type().is_symlink();
        if !ordinary || !job.replace {
            return Err(SaveError::AlreadyThere);
        }
    }
    if stopped(job) {
        return Err(SaveError::Cancelled);
    }

    let mut source = match disk.open(original).map_err(SaveError::Read)? {
        Opened::File(file) => file,
        Opened::CloudOnly => return Err(SaveError::CloudOnly),
    };
    let before = source.metadata().map_err(SaveError::Read)?;

    let (unfinished, mut copy) = create_unfinished(destination).map_err(SaveError::Write)?;
    let written = (|| {
        copy_all(&mut source, &mut copy, before.len(), job)?;
        if let Ok(modified) = before.modified() {
            // The date is a nicety. A disk that cannot keep it still gets
            // its copy.
            let _ = copy.set_modified(modified);
        }
        // Asks the system to put the copy on the disk itself, not only in
        // its memory, before the copy is trusted.
        copy.sync_all().map_err(SaveError::Write)?;
        drop(copy);

        let after = source.metadata().map_err(SaveError::Read)?;
        if after.len() != before.len() || after.modified().ok() != before.modified().ok() {
            return Err(SaveError::NotIdentical);
        }
        if !identical(&mut source, &unfinished, job)? {
            return Err(SaveError::NotIdentical);
        }
        give_final_name(&unfinished, destination, job.replace)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&unfinished);
    }
    written
}

fn stopped(job: &CopyJob<'_>) -> bool {
    job.cancelled
        .is_some_and(|flag| flag.load(Ordering::Relaxed))
}

fn same_file(original: &Path, destination: &Path) -> bool {
    match (fs::canonicalize(original), fs::canonicalize(destination)) {
        (Ok(original), Ok(destination)) => original == destination,
        _ => false,
    }
}

/// Creates the file the copy is written into: beside the destination, so
/// that naming it afterwards moves no data, and under a name nothing else
/// has.
fn create_unfinished(destination: &Path) -> io::Result<(PathBuf, File)> {
    let folder = destination.parent().unwrap_or(Path::new(""));
    let name = destination
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name was given"))?
        .to_string_lossy();
    let mut number = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.subsec_nanos())
        ^ std::process::id();
    let mut tries = 0;
    loop {
        let path = folder.join(format!("{name}.{number:08x}.{UNFINISHED}"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && tries < 100 => {
                tries += 1;
                number = number.wrapping_add(1);
            }
            Err(error) => return Err(error),
        }
    }
}

fn copy_all(
    source: &mut File,
    copy: &mut File,
    total: u64,
    job: &CopyJob<'_>,
) -> Result<(), SaveError> {
    let mut chunk = vec![0; CHUNK];
    let mut done = 0u64;
    loop {
        if stopped(job) {
            return Err(SaveError::Cancelled);
        }
        let read = read_chunk(source, &mut chunk).map_err(read_error)?;
        if read == 0 {
            return Ok(());
        }
        copy.write_all(&chunk[..read]).map_err(SaveError::Write)?;
        done += read as u64;
        if let Some(report) = job.on_bytes {
            report(done, total);
        }
    }
}

/// Reads the copy back from the disk and compares it with the original,
/// byte for byte.
fn identical(source: &mut File, copy: &Path, job: &CopyJob<'_>) -> Result<bool, SaveError> {
    source.seek(SeekFrom::Start(0)).map_err(SaveError::Read)?;
    let mut copy = File::open(copy).map_err(SaveError::Write)?;
    let mut ours = vec![0; CHUNK];
    let mut theirs = vec![0; CHUNK];
    loop {
        if stopped(job) {
            return Err(SaveError::Cancelled);
        }
        let read = read_chunk(source, &mut ours).map_err(read_error)?;
        let read_back = read_chunk(&mut copy, &mut theirs).map_err(SaveError::Write)?;
        if read != read_back || ours[..read] != theirs[..read_back] {
            return Ok(false);
        }
        if read == 0 {
            return Ok(true);
        }
    }
}

/// Fills `chunk` unless the file ends first. Returns how much was read.
fn read_chunk(file: &mut File, chunk: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < chunk.len() {
        match file.read(&mut chunk[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

/// A Mac that was told not to download refuses to read a file whose
/// contents went online only after it was opened.
fn read_error(error: io::Error) -> SaveError {
    if disk::download_was_refused(&error) {
        SaveError::CloudOnly
    } else {
        SaveError::Read(error)
    }
}

/// Gives the finished copy the name the user asked for, without ever
/// replacing a file that has appeared under that name meanwhile.
fn give_final_name(unfinished: &Path, destination: &Path, replace: bool) -> Result<(), SaveError> {
    if replace && fs::symlink_metadata(destination).is_ok() {
        return replace_existing(unfinished, destination);
    }
    // A second name for the same file. The system refuses if the name is
    // taken, in one step, so there is no moment at which another file
    // could be replaced. The temporary name is then dropped.
    match fs::hard_link(unfinished, destination) {
        Ok(()) => {
            let _ = fs::remove_file(unfinished);
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(SaveError::AlreadyThere),
        // Some disks cannot give a file a second name: memory cards, USB
        // sticks, and some network folders.
        Err(_) => claim_then_rename(unfinished, destination),
    }
}

/// For disks without second names: the final name is first claimed with an
/// empty file, which the system refuses to create if the name is taken, and
/// the copy is then renamed over that empty file of our own.
fn claim_then_rename(unfinished: &Path, destination: &Path) -> Result<(), SaveError> {
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
    {
        Ok(claimed) => drop(claimed),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            return Err(SaveError::AlreadyThere);
        }
        Err(error) => return Err(SaveError::Write(error)),
    }
    fs::rename(unfinished, destination).map_err(|error| {
        // Take back the claim, but only if it is still our empty file.
        if fs::symlink_metadata(destination).is_ok_and(|claim| claim.is_file() && claim.len() == 0)
        {
            let _ = fs::remove_file(destination);
        }
        SaveError::Write(error)
    })
}

/// Puts the checked copy in the place of an ordinary file that is already
/// there. The file that was there is moved aside first and removed only
/// once the copy has its name, so a failure never leaves neither file.
fn replace_existing(unfinished: &Path, destination: &Path) -> Result<(), SaveError> {
    let aside = unfinished.with_extension("lightfolder-replaced");
    fs::rename(destination, &aside).map_err(SaveError::Write)?;
    if let Err(error) = fs::rename(unfinished, destination) {
        let _ = fs::rename(&aside, destination);
        return Err(SaveError::Write(error));
    }
    let _ = fs::remove_file(&aside);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::RealDisk;
    use crate::disk::testing::TestDisk;
    use std::time::Duration;

    /// Larger than one chunk, and not a whole number of chunks.
    fn contents() -> Vec<u8> {
        (0..CHUNK * 2 + 12_345)
            .map(|at| (at % 251) as u8 ^ (at / 4096) as u8)
            .collect()
    }

    fn names_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    struct Folders {
        _scratch: tempfile::TempDir,
        original: PathBuf,
        elsewhere: PathBuf,
    }

    fn folders() -> Folders {
        let scratch = tempfile::tempdir().unwrap();
        let photos = scratch.path().join("photos");
        let elsewhere = scratch.path().join("elsewhere");
        fs::create_dir(&photos).unwrap();
        fs::create_dir(&elsewhere).unwrap();
        let original = photos.join("IMG_0001.jpg");
        fs::write(&original, contents()).unwrap();
        // An old photo: its date must not become today's.
        let then = SystemTime::now() - Duration::from_secs(400 * 24 * 3600);
        File::options()
            .write(true)
            .open(&original)
            .unwrap()
            .set_modified(then)
            .unwrap();
        Folders {
            _scratch: scratch,
            original,
            elsewhere,
        }
    }

    #[test]
    fn the_copy_is_identical_and_keeps_the_originals_date() {
        let folders = folders();
        let destination = folders.elsewhere.join("holiday.jpg");
        let before = fs::metadata(&folders.original).unwrap();

        save_copy(&RealDisk, &folders.original, &destination).unwrap();

        assert_eq!(fs::read(&destination).unwrap(), contents());
        assert_eq!(
            fs::metadata(&destination).unwrap().modified().unwrap(),
            before.modified().unwrap()
        );
        // Nothing but the copy is left where it was saved.
        assert_eq!(names_in(&folders.elsewhere), ["holiday.jpg"]);
        // The original is as it was.
        let after = fs::metadata(&folders.original).unwrap();
        assert_eq!(fs::read(&folders.original).unwrap(), contents());
        assert_eq!(after.modified().unwrap(), before.modified().unwrap());
        assert_eq!(
            names_in(folders.original.parent().unwrap()),
            ["IMG_0001.jpg"]
        );
    }

    #[test]
    fn an_empty_file_is_copied_too() {
        let folders = folders();
        let original = folders.original.with_file_name("empty.jpg");
        fs::write(&original, b"").unwrap();
        let destination = folders.elsewhere.join("empty.jpg");

        save_copy(&RealDisk, &original, &destination).unwrap();

        assert_eq!(fs::read(&destination).unwrap(), b"");
    }

    #[test]
    fn a_file_already_there_is_never_replaced() {
        let folders = folders();
        let destination = folders.elsewhere.join("holiday.jpg");
        fs::write(&destination, b"someone else's photo").unwrap();

        let error = save_copy(&RealDisk, &folders.original, &destination).unwrap_err();

        assert!(matches!(error, SaveError::AlreadyThere), "{error:?}");
        assert_eq!(fs::read(&destination).unwrap(), b"someone else's photo");
        assert_eq!(names_in(&folders.elsewhere), ["holiday.jpg"]);
        assert!(error.in_words("IMG_0001.jpg", "holiday.jpg").starts_with(
            "A file named holiday.jpg is already in that folder. Lightfolder never replaces a file"
        ));
    }

    #[test]
    fn saving_over_the_original_itself_is_refused_and_leaves_it_alone() {
        let folders = folders();

        let error = save_copy(&RealDisk, &folders.original, &folders.original).unwrap_err();

        assert!(matches!(error, SaveError::AlreadyThere), "{error:?}");
        assert_eq!(fs::read(&folders.original).unwrap(), contents());
        assert_eq!(
            names_in(folders.original.parent().unwrap()),
            ["IMG_0001.jpg"]
        );
    }

    #[test]
    fn a_yes_in_the_save_dialog_replaces_the_ordinary_file_that_was_there() {
        let folders = folders();
        let destination = folders.elsewhere.join("holiday.jpg");
        fs::write(&destination, b"someone else's photo").unwrap();
        let job = CopyJob {
            replace: true,
            ..CopyJob::plain()
        };

        save_with(&RealDisk, &folders.original, &destination, &job).unwrap();

        assert_eq!(fs::read(&destination).unwrap(), contents());
        assert_eq!(names_in(&folders.elsewhere), ["holiday.jpg"]);
        assert_eq!(fs::read(&folders.original).unwrap(), contents());
    }

    #[test]
    fn a_yes_still_refuses_to_replace_the_original_itself_or_a_folder() {
        let folders = folders();
        let job = CopyJob {
            replace: true,
            ..CopyJob::plain()
        };

        let error = save_with(&RealDisk, &folders.original, &folders.original, &job).unwrap_err();
        assert!(matches!(error, SaveError::AlreadyThere), "{error:?}");
        assert_eq!(fs::read(&folders.original).unwrap(), contents());

        let error = save_with(&RealDisk, &folders.original, &folders.elsewhere, &job).unwrap_err();
        assert!(matches!(error, SaveError::AlreadyThere), "{error:?}");
        assert!(folders.elsewhere.is_dir());
    }

    #[test]
    fn stopping_a_copy_leaves_the_file_that_was_there_and_no_unfinished_file() {
        let folders = folders();
        let destination = folders.elsewhere.join("holiday.jpg");
        fs::write(&destination, b"someone else's photo").unwrap();
        let cancel = AtomicBool::new(true);
        let job = CopyJob {
            replace: true,
            cancelled: Some(&cancel),
            on_bytes: None,
        };

        let error = save_with(&RealDisk, &folders.original, &destination, &job).unwrap_err();

        assert!(matches!(error, SaveError::Cancelled), "{error:?}");
        assert_eq!(fs::read(&destination).unwrap(), b"someone else's photo");
        assert_eq!(names_in(&folders.elsewhere), ["holiday.jpg"]);
    }

    // The file appears after the first look and before the copy is named:
    // another program saved there meanwhile.
    #[test]
    fn a_file_that_appears_while_copying_is_not_replaced_either() {
        for give_name in [false, true] {
            let folders = folders();
            let destination = folders.elsewhere.join("holiday.jpg");
            let (unfinished, mut copy) = create_unfinished(&destination).unwrap();
            copy.write_all(b"the copy").unwrap();
            drop(copy);
            fs::write(&destination, b"someone else's photo").unwrap();

            // `give_name` false is the hard-link path; true is the path
            // used on disks that cannot give a file a second name. Neither
            // replaces a file that appeared meanwhile, because this is not
            // a save the dialog was told to replace.
            let error = if give_name {
                claim_then_rename(&unfinished, &destination)
            } else {
                give_final_name(&unfinished, &destination, false)
            }
            .unwrap_err();

            assert!(matches!(error, SaveError::AlreadyThere), "{error:?}");
            assert_eq!(fs::read(&destination).unwrap(), b"someone else's photo");
        }
    }

    #[test]
    fn a_disk_without_second_names_still_gets_its_copy() {
        let folders = folders();
        let destination = folders.elsewhere.join("holiday.jpg");
        let (unfinished, mut copy) = create_unfinished(&destination).unwrap();
        copy.write_all(b"the copy").unwrap();
        drop(copy);

        claim_then_rename(&unfinished, &destination).unwrap();

        assert_eq!(fs::read(&destination).unwrap(), b"the copy");
        assert_eq!(names_in(&folders.elsewhere), ["holiday.jpg"]);
    }

    #[test]
    fn an_online_only_file_is_never_opened() {
        let folders = folders();
        let disk = TestDisk::default();
        disk.mark_cloud_only("IMG_0001.jpg");
        let destination = folders.elsewhere.join("holiday.jpg");

        let error = save_copy(&disk, &folders.original, &destination).unwrap_err();

        assert!(matches!(error, SaveError::CloudOnly), "{error:?}");
        assert!(disk.opened().is_empty());
        assert!(names_in(&folders.elsewhere).is_empty());
        let words = error.in_words("IMG_0001.jpg", "holiday.jpg");
        assert!(words.contains("IMG_0001.jpg is online only"), "{words}");
        assert!(words.contains("never downloads"), "{words}");
    }

    #[test]
    fn a_folder_that_is_not_there_leaves_nothing_behind() {
        let folders = folders();
        let destination = folders.elsewhere.join("gone").join("holiday.jpg");

        let error = save_copy(&RealDisk, &folders.original, &destination).unwrap_err();

        assert!(matches!(error, SaveError::Write(_)), "{error:?}");
        assert!(names_in(&folders.elsewhere).is_empty());
        assert_eq!(
            error.in_words("IMG_0001.jpg", "holiday.jpg"),
            "That folder is no longer there. Nothing was saved."
        );
    }

    #[test]
    fn an_original_that_is_gone_is_an_error() {
        let folders = folders();
        let destination = folders.elsewhere.join("holiday.jpg");

        let error = save_copy(
            &RealDisk,
            &folders.original.with_file_name("IMG_9999.jpg"),
            &destination,
        )
        .unwrap_err();

        assert!(matches!(error, SaveError::Read(_)), "{error:?}");
        assert!(names_in(&folders.elsewhere).is_empty());
    }

    #[test]
    fn a_copy_that_differs_from_the_original_is_noticed() {
        let folders = folders();
        let mut source = File::open(&folders.original).unwrap();
        let other = folders.elsewhere.join("other");

        // The same length, one byte different, in the last chunk.
        let mut changed = contents();
        *changed.last_mut().unwrap() ^= 1;
        fs::write(&other, &changed).unwrap();
        let job = CopyJob::plain();
        assert!(!identical(&mut source, &other, &job).unwrap());

        // Cut short.
        fs::write(&other, &contents()[..CHUNK]).unwrap();
        assert!(!identical(&mut source, &other, &job).unwrap());

        // With something added.
        let mut longer = contents();
        longer.push(0);
        fs::write(&other, &longer).unwrap();
        assert!(!identical(&mut source, &other, &job).unwrap());

        fs::write(&other, contents()).unwrap();
        assert!(identical(&mut source, &other, &job).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_may_not_be_written_to_says_so() {
        use std::os::unix::fs::PermissionsExt;

        let folders = folders();
        let destination = folders.elsewhere.join("holiday.jpg");
        fs::set_permissions(&folders.elsewhere, fs::Permissions::from_mode(0o555)).unwrap();
        // The check means nothing for a user who may write anywhere.
        if File::create(folders.elsewhere.join("probe")).is_ok() {
            return;
        }

        let error = save_copy(&RealDisk, &folders.original, &destination).unwrap_err();
        fs::set_permissions(&folders.elsewhere, fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(
            error.in_words("IMG_0001.jpg", "holiday.jpg"),
            "Lightfolder is not allowed to write in that folder. Nothing was saved."
        );
        assert!(names_in(&folders.elsewhere).is_empty());
    }

    // A full disk, acted out on Linux with the system's device that is
    // always full.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_disk_says_so() {
        let mut full = File::options().write(true).open("/dev/full").unwrap();
        let folders = folders();
        let mut source = File::open(&folders.original).unwrap();

        let error = copy_all(&mut source, &mut full, 1, &CopyJob::plain()).unwrap_err();

        assert_eq!(
            error.in_words("IMG_0001.jpg", "holiday.jpg"),
            "There is not enough free space on that disk. Nothing was saved."
        );
    }

    #[test]
    fn unfinished_names_do_not_collide_and_say_what_they_are() {
        let folders = folders();
        let destination = folders.elsewhere.join("holiday.jpg");

        let (first, _a) = create_unfinished(&destination).unwrap();
        let (second, _b) = create_unfinished(&destination).unwrap();

        assert_ne!(first, second);
        for path in [first, second] {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert!(name.starts_with("holiday.jpg."), "{name}");
            assert!(name.ends_with(".lightfolder-unfinished"), "{name}");
        }
    }
}
