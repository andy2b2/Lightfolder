//! How hard thumbnail making, folder scans, and reading details may work.
//!
//! The three share one allowance, so they cannot each take every processor
//! at the same time. The window remembers the choice; a pool that is
//! already running reads it before the next job. Nothing here opens a photo.

use std::cell::Cell;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use serde::Serialize;

use crate::memory;

/// Background jobs that may run at once, until the window says otherwise.
/// One on a computer with little to spare, otherwise two: enough that a
/// library still fills in, and few enough that the rest of the computer
/// stays usable.
pub fn gentle_processors(max_processors: usize) -> usize {
    let gentle = if max_processors <= 2 { 1 } else { 2 };
    gentle.min(max_processors.max(1))
}

/// The most processors the window may ask for. Eight is as many as a scan
/// or a details pass has ever used, and as many picture jobs as are worth
/// running together.
pub fn machine_processors() -> usize {
    thread::available_parallelism()
        .map_or(2, |count| count.get())
        .clamp(1, MOST_PROCESSORS)
}

const MOST_PROCESSORS: usize = 8;

/// The least memory the window may allow for one picture, in megabytes.
/// An ordinary photo's thumbnail fits in less; this leaves room for a
/// large one.
pub const MIN_MEMORY_MB: u64 = 256;
/// What a new window allows, unless the computer itself allows less.
pub const GENTLE_MEMORY_MB: u64 = 512;
const MB: u64 = 1024 * 1024;

/// The most memory one picture may take on this computer: a quarter of
/// what is installed, and never less than a giant picture was always
/// allowed. The window cannot raise the limit past this.
pub fn picture_ceiling() -> u64 {
    memory::most_for_one_picture()
}

/// One running background job. Dropping it, even if the job fails, gives
/// the allowance back.
#[must_use]
pub struct Permit<'a> {
    pace: &'a Pace,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        self.pace.release();
    }
}

struct Inner {
    processors: usize,
    memory_bytes: u64,
    /// When set, background jobs are not counted against `processors`.
    /// The memory slider is kept, and one picture may use the computer's
    /// own ceiling. The work order does not change.
    unlimited: bool,
    running: usize,
}

/// The allowance the pools share.
pub struct Pace {
    max_processors: usize,
    inner: Mutex<Inner>,
    room: Condvar,
}

impl Pace {
    /// The gentle allowance: two processors (one on a small computer) and
    /// 512 MB for a picture, or less when the computer has less to spare.
    pub fn gentle() -> Arc<Self> {
        let max_processors = machine_processors();
        let ceiling = picture_ceiling();
        let memory_bytes = (GENTLE_MEMORY_MB * MB)
            .min(ceiling)
            .max(MIN_MEMORY_MB.min(ceiling));
        Arc::new(Pace {
            max_processors,
            inner: Mutex::new(Inner {
                processors: gentle_processors(max_processors),
                memory_bytes,
                unlimited: false,
                running: 0,
            }),
            room: Condvar::new(),
        })
    }

    pub fn max_processors(&self) -> usize {
        self.max_processors
    }

    pub fn processors(&self) -> usize {
        self.lock().processors
    }

    /// How much memory one picture may take right now. With no limits,
    /// that is the computer's own ceiling. The number Settings shows is
    /// `memory_mb`, which stays put so it is there when limits return.
    pub fn memory_bytes(&self) -> u64 {
        let inner = self.lock();
        if inner.unlimited {
            picture_ceiling()
        } else {
            inner.memory_bytes
        }
    }

    pub fn memory_mb(&self) -> u64 {
        self.lock().memory_bytes / MB
    }

    pub fn unlimited(&self) -> bool {
        self.lock().unlimited
    }

    pub fn min_memory_mb(&self) -> u64 {
        MIN_MEMORY_MB.min(self.max_memory_mb())
    }

    pub fn max_memory_mb(&self) -> u64 {
        picture_ceiling() / MB
    }

    /// What the window is showing, including the ends of each slider.
    pub fn limits(&self) -> BackgroundLimits {
        BackgroundLimits {
            processors: self.processors() as u32,
            memory_mb: self.memory_mb() as u32,
            max_processors: self.max_processors as u32,
            min_memory_mb: self.min_memory_mb() as u32,
            max_memory_mb: self.max_memory_mb() as u32,
            unlimited: self.unlimited(),
        }
    }

    /// Turns the processor and memory caps off, or back on. The slider
    /// numbers are kept either way. Jobs already running finish.
    pub fn set_unlimited(&self, unlimited: bool) {
        self.lock().unlimited = unlimited;
        self.room.notify_all();
    }

    /// Raises or lowers how many background jobs may run at once. A number
    /// past either end is brought back in. Jobs already running finish.
    pub fn set_processors(&self, processors: usize) {
        let mut inner = self.lock();
        inner.processors = processors.clamp(1, self.max_processors);
        self.room.notify_all();
    }

    /// Raises or lowers how much memory one picture may take. A number past
    /// either end is brought back in. A picture already open is left to finish.
    pub fn set_memory_mb(&self, memory_mb: u64) {
        let bytes = memory_mb.saturating_mul(MB);
        let ceiling = picture_ceiling();
        let least = (MIN_MEMORY_MB * MB).min(ceiling);
        self.lock().memory_bytes = bytes.clamp(least, ceiling);
    }

    /// Reads the two settings the window stores, ignoring anything else and
    /// anything that is not a number.
    pub fn apply_saved(&self, saved: &std::collections::HashMap<String, String>) {
        if let Some(value) = saved.get("workProcessors") {
            self.apply_processors(value);
        }
        if let Some(value) = saved.get("workMemoryMb") {
            self.apply_memory(value);
        }
        if let Some(value) = saved.get("workUnlimited") {
            self.apply_unlimited(value);
        }
    }

    /// Applies one setting the window just wrote, when it is one of these two.
    pub fn apply_one(&self, name: &str, value: &str) {
        match name {
            "workProcessors" => self.apply_processors(value),
            "workMemoryMb" => self.apply_memory(value),
            "workUnlimited" => self.apply_unlimited(value),
            _ => {}
        }
    }

    /// Waits until this worker, numbered from zero, is inside the allowance.
    /// Workers past it do nothing, so a lower number does not leave jobs
    /// checked out and waiting.
    pub fn wait_until_allowed(&self, index: usize) {
        let mut inner = self.lock();
        while !inner.unlimited && index >= inner.processors {
            inner = self
                .room
                .wait(inner)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    /// Waits until fewer background jobs are running than the allowance, then
    /// takes one place. Holds it until the returned permit is dropped.
    pub fn enter(&self) -> Permit<'_> {
        let mut inner = self.lock();
        while !inner.unlimited && inner.running >= inner.processors {
            inner = self
                .room
                .wait(inner)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        inner.running += 1;
        drop(inner);
        Permit { pace: self }
    }

    fn release(&self) {
        let mut inner = self.lock();
        inner.running = inner.running.saturating_sub(1);
        self.room.notify_all();
    }

    fn apply_processors(&self, value: &str) {
        if let Some(number) = parse_count(value) {
            self.set_processors(number as usize);
        }
    }

    fn apply_memory(&self, value: &str) {
        if let Some(number) = parse_count(value) {
            self.set_memory_mb(number);
        }
    }

    fn apply_unlimited(&self, value: &str) {
        match value.trim() {
            "true" => self.set_unlimited(true),
            "false" => self.set_unlimited(false),
            _ => {}
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The numbers the Settings window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundLimits {
    pub processors: u32,
    pub memory_mb: u32,
    pub max_processors: u32,
    pub min_memory_mb: u32,
    pub max_memory_mb: u32,
    /// The processor and memory caps are off. The sliders still say what
    /// they will go back to.
    pub unlimited: bool,
}

thread_local! {
    /// Whether this thread has asked to stay behind the window.
    static AT_BACKGROUND: Cell<bool> = const { Cell::new(false) };
}

/// Asks the system to run this thread behind the window. Background
/// thumbnail, detail, and scan work calls this. A second call does nothing.
pub fn prefer_background() {
    AT_BACKGROUND.with(|flag| {
        if flag.replace(true) {
            return;
        }
        set_thread_background(true);
    });
}

/// Puts this thread back beside the window. Used while a background
/// thread is making a tile that is on screen.
pub fn prefer_foreground() {
    AT_BACKGROUND.with(|flag| {
        if !flag.replace(false) {
            return;
        }
        set_thread_background(false);
    });
}

/// Gives the window a turn between background items. A limited pool also
/// pauses a moment. With no limits, or with no pool (the speed checks),
/// this only yields.
pub fn yield_background(pace: Option<&Pace>) {
    thread::yield_now();
    if pace.is_some_and(|pace| !pace.unlimited()) {
        thread::sleep(Duration::from_millis(1));
    }
}

fn set_thread_background(background: bool) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
            THREAD_MODE_BACKGROUND_END, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL,
        };
        let thread = GetCurrentThread();
        if background {
            // Background mode also lowers disk priority, so a scan does not
            // stall the window's own reads. A lower thread priority covers
            // a thread that is already in that mode.
            if SetThreadPriority(thread, THREAD_MODE_BACKGROUND_BEGIN) == 0 {
                let _ = SetThreadPriority(thread, THREAD_PRIORITY_BELOW_NORMAL);
            }
        } else {
            let _ = SetThreadPriority(thread, THREAD_MODE_BACKGROUND_END);
            let _ = SetThreadPriority(thread, THREAD_PRIORITY_NORMAL);
        }
    }
    #[cfg(unix)]
    unsafe {
        let nice = if background { 10 } else { 0 };
        set_unix_priority(nice);
    }
}

#[cfg(target_os = "linux")]
unsafe fn set_unix_priority(nice: libc::c_int) {
    unsafe {
        let _ = libc::setpriority(libc::PRIO_PROCESS, thread_id(), nice);
    }
}

#[cfg(target_os = "macos")]
unsafe fn set_unix_priority(nice: libc::c_int) {
    // PRIO_DARWIN_THREAD with who = 0 is this thread, not the process.
    unsafe {
        let _ = libc::setpriority(libc::PRIO_DARWIN_THREAD, 0, nice);
    }
}

#[cfg(all(unix, not(target_os = "linux"), not(target_os = "macos")))]
unsafe fn set_unix_priority(nice: libc::c_int) {
    unsafe {
        let _ = libc::setpriority(libc::PRIO_PROCESS as _, 0, nice);
    }
}

#[cfg(target_os = "linux")]
fn thread_id() -> libc::id_t {
    unsafe { libc::syscall(libc::SYS_gettid) as libc::id_t }
}

/// A whole number, as the window stores one: `4`, not a sentence.
fn parse_count(value: &str) -> Option<u64> {
    value.trim().parse().ok()
}

/// For a test that wants every started job to be inside the allowance
/// before it looks. Not used by the pools.
#[cfg(test)]
fn settle() {
    thread::sleep(std::time::Duration::from_millis(20));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    #[test]
    fn a_new_allowance_is_gentle_and_stays_inside_what_this_computer_has() {
        let pace = Pace::gentle();
        assert_eq!(pace.processors(), gentle_processors(pace.max_processors()));
        assert!(pace.processors() <= pace.max_processors());
        assert!(pace.processors() >= 1);
        assert!(pace.processors() <= 2);
        assert_eq!(pace.memory_mb(), GENTLE_MEMORY_MB.min(pace.max_memory_mb()));
        assert!(pace.memory_bytes() <= picture_ceiling());
        assert!(pace.min_memory_mb() <= pace.max_memory_mb());
    }

    #[test]
    fn raising_and_lowering_stops_at_the_ends() {
        let pace = Pace::gentle();
        pace.set_processors(0);
        assert_eq!(pace.processors(), 1);
        pace.set_processors(10_000);
        assert_eq!(pace.processors(), pace.max_processors());
        pace.set_memory_mb(1);
        assert_eq!(pace.memory_mb(), pace.min_memory_mb());
        pace.set_memory_mb(u64::MAX / MB);
        assert_eq!(pace.memory_mb(), pace.max_memory_mb());
    }

    #[test]
    fn a_saved_choice_is_read_and_anything_else_is_ignored() {
        let pace = Pace::gentle();
        let mut saved = std::collections::HashMap::new();
        saved.insert("workProcessors".to_owned(), "4".to_owned());
        saved.insert("workMemoryMb".to_owned(), "768".to_owned());
        saved.insert("tileSize".to_owned(), "200".to_owned());
        pace.apply_saved(&saved);
        assert_eq!(pace.processors(), 4.min(pace.max_processors()));
        let memory = 768.min(pace.max_memory_mb()).max(pace.min_memory_mb());
        assert_eq!(pace.memory_mb(), memory);

        pace.apply_one("workProcessors", "no");
        assert_eq!(pace.processors(), 4.min(pace.max_processors()));
        pace.apply_one("sort", "1");
        assert_eq!(pace.processors(), 4.min(pace.max_processors()));
        assert!(!pace.unlimited());
        pace.apply_one("workUnlimited", "true");
        assert!(pace.unlimited());
        pace.apply_one("workUnlimited", "no");
        assert!(pace.unlimited());
        pace.apply_one("workUnlimited", "false");
        assert!(!pace.unlimited());
    }

    #[test]
    fn no_limits_runs_every_job_and_keeps_the_slider_numbers() {
        let pace = Pace::gentle();
        pace.set_processors(1);
        let chosen = pace.memory_mb();
        pace.set_unlimited(true);
        assert!(pace.unlimited());
        assert_eq!(pace.processors(), 1);
        assert_eq!(pace.memory_mb(), chosen);
        assert_eq!(pace.memory_bytes(), picture_ceiling());

        let running = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let workers = pace.max_processors().clamp(2, 4);
        thread::scope(|scope| {
            for _ in 0..workers {
                let pace = &pace;
                let running = &running;
                let peak = &peak;
                scope.spawn(|| {
                    let _permit = pace.enter();
                    let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    settle();
                    running.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        assert_eq!(peak.load(Ordering::SeqCst), workers);

        pace.set_unlimited(false);
        assert_eq!(pace.processors(), 1);
        assert_eq!(pace.memory_bytes(), chosen * MB);
    }

    #[test]
    fn no_limits_does_not_park_a_worker_past_the_slider() {
        let pace = Pace::gentle();
        if pace.max_processors() < 2 {
            return;
        }
        pace.set_processors(1);
        pace.set_unlimited(true);
        let started = Arc::new(AtomicUsize::new(0));
        let started_for_the_thread = Arc::clone(&started);
        let pace_for_the_thread = Arc::clone(&pace);
        let waiting = thread::spawn(move || {
            pace_for_the_thread.wait_until_allowed(pace_for_the_thread.max_processors() - 1);
            started_for_the_thread.fetch_add(1, Ordering::SeqCst);
        });
        waiting.join().unwrap();
        assert_eq!(started.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn only_the_allowed_number_of_jobs_run_at_once() {
        let pace = Pace::gentle();
        pace.set_processors(2);
        let running = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        thread::scope(|scope| {
            for _ in 0..8 {
                let pace = &pace;
                let running = &running;
                let peak = &peak;
                scope.spawn(|| {
                    let _permit = pace.enter();
                    let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    settle();
                    running.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        assert!(
            peak.load(Ordering::SeqCst) <= 2,
            "peak {}",
            peak.load(Ordering::SeqCst)
        );
    }

    #[test]
    fn a_worker_past_the_allowance_waits_until_it_is_raised() {
        let pace = Pace::gentle();
        if pace.max_processors() < 2 {
            return;
        }
        pace.set_processors(1);
        let started = Arc::new(AtomicUsize::new(0));
        let started_for_the_thread = Arc::clone(&started);
        let pace_for_the_thread = Arc::clone(&pace);
        let waiting = thread::spawn(move || {
            pace_for_the_thread.wait_until_allowed(1);
            started_for_the_thread.fetch_add(1, Ordering::SeqCst);
        });
        settle();
        assert_eq!(started.load(Ordering::SeqCst), 0);
        pace.set_processors(2);
        waiting.join().unwrap();
        assert_eq!(started.load(Ordering::SeqCst), 1);
    }
}
