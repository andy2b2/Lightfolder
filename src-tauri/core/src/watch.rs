//! Live watching. A notification only names a folder. The folder check
//! decides what was added, renamed, or deleted, so a missed or repeated
//! notice cannot corrupt the index.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

use crate::library::{Checked, Library};

/// Wait this long after the last notice before checking, so a burst of
/// notices becomes one check.
const QUIET: Duration = Duration::from_secs(1);
/// During a long copy, check at least this often.
const BURST: Duration = Duration::from_secs(2);
/// How often to look again at a watched folder that is not there.
const OFFLINE_LOOK: Duration = Duration::from_secs(5);
/// A network share is listed on this timer. Notices are used as well when
/// they arrive, and are never the only way it is checked.
const NETWORK_EVERY: Duration = Duration::from_secs(15 * 60);

pub(super) enum Command {
    /// `ack` is answered once the folder is actually being watched, so a
    /// change made as soon as the add returns is not missed. The stream
    /// reports only what happens after it starts.
    Watch {
        id: i64,
        path: PathBuf,
        ack: Sender<()>,
    },
    /// `ack` is answered once the folder is no longer watched, so a file
    /// removed after that is not treated as a change to the library.
    Unwatch {
        id: i64,
        ack: Sender<()>,
    },
    Shutdown,
}

pub(super) fn spawn(library: Weak<Library>, commands: Receiver<Command>) {
    let (events_tx, events_rx) = mpsc::channel();
    let watcher = match notify::recommended_watcher(move |event: Result<Event, notify::Error>| {
        let _ = events_tx.send(event);
    }) {
        Ok(watcher) => watcher,
        Err(_) => return,
    };
    thread::Builder::new()
        .name("watch".into())
        .spawn(move || run(library, commands, watcher, events_rx))
        .ok();
}

struct Watched {
    path: PathBuf,
    timed: bool,
    paths: HashSet<String>,
    full: bool,
    /// The folder was missing the last time we looked, so its return is a
    /// full check rather than a guess from the notices we dropped.
    was_missing: bool,
    last_event: Instant,
    last_check: Instant,
    last_network: Instant,
    last_look: Instant,
    watcher_on: bool,
}

fn run(
    library: Weak<Library>,
    commands: Receiver<Command>,
    mut watcher: RecommendedWatcher,
    events_rx: Receiver<Result<Event, notify::Error>>,
) {
    let mut watched: HashMap<i64, Watched> = HashMap::new();
    loop {
        match commands.recv_timeout(Duration::from_millis(200)) {
            Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(command) => apply(&mut watcher, &mut watched, command),
            Err(RecvTimeoutError::Timeout) => {}
        }
        while let Ok(command) = commands.try_recv() {
            if matches!(command, Command::Shutdown) {
                return;
            }
            apply(&mut watcher, &mut watched, command);
        }
        let mut incoming = Vec::new();
        while let Ok(event) = events_rx.try_recv() {
            incoming.push(event);
        }
        for event in incoming {
            note(&mut watched, event);
        }

        let Some(library) = library.upgrade() else {
            break;
        };
        let now = Instant::now();
        let ids: Vec<i64> = watched.keys().copied().collect();
        for id in ids {
            service(
                &library,
                &mut watcher,
                watched.get_mut(&id).unwrap(),
                id,
                now,
            );
        }
    }
}

fn service(
    library: &Arc<Library>,
    watcher: &mut RecommendedWatcher,
    folder: &mut Watched,
    id: i64,
    now: Instant,
) {
    if !folder.path.is_dir() {
        folder.was_missing = true;
        folder.paths.clear();
        if now.duration_since(folder.last_look) >= OFFLINE_LOOK {
            folder.last_look = now;
            library.mark_root_offline(id);
        }
        return;
    }
    if folder.was_missing {
        folder.was_missing = false;
        folder.full = true;
        folder.last_event = now - QUIET;
        folder.watcher_on = watcher
            .watch(&folder.path, RecursiveMode::Recursive)
            .is_ok();
    }
    if !folder.watcher_on {
        folder.watcher_on = watcher
            .watch(&folder.path, RecursiveMode::Recursive)
            .is_ok();
    }
    if folder.timed && now.duration_since(folder.last_network) >= NETWORK_EVERY {
        folder.full = true;
        folder.last_network = now;
        folder.last_event = now - QUIET;
    }
    let due = folder.full || !folder.paths.is_empty();
    let waited = now.duration_since(folder.last_event) >= QUIET
        || now.duration_since(folder.last_check) >= BURST;
    if !(due && waited) {
        return;
    }
    if folder.full {
        if library.rescan_when_idle(id) {
            folder.full = false;
            folder.paths.clear();
            folder.last_check = now;
        }
        return;
    }
    let paths: Vec<String> = folder.paths.iter().cloned().collect();
    match library.check_changed(id, &paths) {
        Checked::Busy => {}
        Checked::Done { again } => {
            folder.paths.clear();
            folder.last_check = now;
            if !again.is_empty() {
                folder.paths.extend(again);
                folder.last_event = now;
            }
        }
    }
}

fn apply(watcher: &mut RecommendedWatcher, watched: &mut HashMap<i64, Watched>, command: Command) {
    match command {
        Command::Watch { id, path, ack } => {
            let timed = pace_for(&path) == "timed";
            let was_missing = !path.is_dir();
            let watcher_on = !was_missing && watcher.watch(&path, RecursiveMode::Recursive).is_ok();
            let now = Instant::now();
            watched.insert(
                id,
                Watched {
                    path,
                    timed,
                    paths: HashSet::new(),
                    full: false,
                    was_missing,
                    last_event: now,
                    last_check: now,
                    last_network: now,
                    last_look: now,
                    watcher_on,
                },
            );
            let _ = ack.send(());
        }
        Command::Unwatch { id, ack } => {
            if let Some(folder) = watched.remove(&id) {
                let _ = watcher.unwatch(&folder.path);
            }
            let _ = ack.send(());
        }
        Command::Shutdown => {}
    }
}

fn note(watched: &mut HashMap<i64, Watched>, event: Result<Event, notify::Error>) {
    let Ok(event) = event else {
        let now = Instant::now();
        for folder in watched.values_mut() {
            folder.full = true;
            folder.last_event = now - QUIET;
        }
        return;
    };
    let now = Instant::now();
    for folder in watched.values_mut() {
        let mut names = Vec::new();
        let mut lost = event.need_rescan() && event.paths.is_empty();
        for path in &event.paths {
            if !path.starts_with(&folder.path) {
                continue;
            }
            if event.need_rescan() {
                lost = true;
            }
            names.extend(folders_of(&folder.path, path));
        }
        if !lost && names.is_empty() {
            continue;
        }
        let starting = folder.paths.is_empty() && !folder.full;
        if lost {
            folder.full = true;
        }
        folder.paths.extend(names);
        folder.last_event = now;
        if starting {
            folder.last_check = now;
        }
    }
}

/// The folder a notice is about, and its parent, as paths below the root
/// with '/' in between. A file's notice checks the folder that holds it.
fn folders_of(root: &Path, path: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |candidate: &Path| {
        let Ok(rel) = candidate.strip_prefix(root) else {
            return;
        };
        let text = rel.to_string_lossy().replace('\\', "/");
        if text.contains("..") || out.contains(&text) {
            return;
        }
        out.push(text);
    };
    if path.is_dir() {
        push(path);
    }
    if let Some(parent) = path.parent()
        && parent.starts_with(root)
    {
        push(parent);
    }
    out
}

/// "live" on a disk in this computer, "timed" on a network share.
pub(super) fn pace_for(path: &Path) -> &'static str {
    if is_network(path) { "timed" } else { "live" }
}

pub(super) fn is_network(path: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        let Ok(mounts) = std::fs::read_to_string("/proc/mounts") else {
            return false;
        };
        network_mount(&mounts, path)
    }
    #[cfg(target_os = "macos")]
    {
        return mac_network(path);
    }
    #[cfg(windows)]
    {
        return windows_network(path);
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = path;
        false
    }
}

/// The longest mount point that contains `path` decides. Network file
/// systems are checked on a timer because their notices are not reliable.
pub(super) fn network_mount(mounts: &str, path: &Path) -> bool {
    let path = path.to_string_lossy();
    let mut best = 0;
    let mut network = false;
    for line in mounts.lines() {
        let mut parts = line.split_whitespace();
        let _source = parts.next();
        let Some(mount) = parts.next() else {
            continue;
        };
        let Some(kind) = parts.next() else {
            continue;
        };
        let mount = unescape_mount(mount);
        if mount.len() <= best {
            continue;
        }
        let covers = path.starts_with(&mount)
            && (path.len() == mount.len()
                || mount.ends_with('/')
                || path[mount.len()..].starts_with('/'));
        if covers {
            best = mount.len();
            network = is_network_kind(kind);
        }
    }
    network
}

fn unescape_mount(mount: &str) -> String {
    mount
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

fn is_network_kind(kind: &str) -> bool {
    matches!(
        kind,
        "nfs"
            | "nfs4"
            | "cifs"
            | "smb"
            | "smb3"
            | "smbfs"
            | "fuse.sshfs"
            | "fuse.rclone"
            | "davfs"
            | "9p"
            | "afs"
    ) || kind.starts_with("nfs")
}

#[cfg(target_os = "macos")]
fn mac_network(path: &Path) -> bool {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut stat = unsafe { std::mem::zeroed::<libc::statfs>() };
    let rc = unsafe { libc::statfs(path.as_ptr(), &mut stat) };
    rc == 0 && (stat.f_flags & libc::MNT_LOCAL as u32) == 0
}

#[cfg(windows)]
fn windows_network(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    // 4 is DRIVE_REMOTE: a network drive. The name is not in the windows-sys
    // version this crate uses, so the number is written out.
    const DRIVE_REMOTE: u32 = 4;
    unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(wide.as_ptr()) == DRIVE_REMOTE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_mount_is_timed_and_a_local_disk_is_not() {
        let mounts = "\
/dev/nvme0n1p2 / ext4 rw 0 0
server:/share /mnt/photos nfs4 rw 0 0
//files/media /mnt/archive cifs rw 0 0
";
        assert!(!network_mount(mounts, Path::new("/home/me/Photos")));
        assert!(network_mount(mounts, Path::new("/mnt/photos/2019")));
        assert!(network_mount(mounts, Path::new("/mnt/archive")));
        assert!(!network_mount(mounts, Path::new("/mnt/photo")));
    }

    #[test]
    fn a_mount_point_with_a_space_is_read() {
        let mounts = "disk /mnt/old\\040disk ext4 rw 0 0\n";
        assert!(!network_mount(mounts, Path::new("/mnt/old disk/Scans")));
    }
}
