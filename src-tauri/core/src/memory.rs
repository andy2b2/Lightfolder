//! How much memory this computer has, which decides how large a picture
//! may be opened whole (see `thumbs::picture`).

use std::sync::OnceLock;

/// A picture that would need more than this to open whole is a giant:
/// about 80 megapixels for a PNG or TIFF. The background memory limit and
/// the picture reader share this floor, so one place decides it.
pub const PICTURE_GIANT: u64 = 320 * 1024 * 1024;
/// What is taken for the installed memory when the system will not say.
const MEMORY_IF_UNKNOWN: u64 = 4 * 1024 * 1024 * 1024;
/// The most one picture may take, as a share of the memory installed: a quarter.
const SHARE_OF_MEMORY: u64 = 4;

/// The most memory one picture may take on this computer: a quarter of
/// what is installed, and never less than [`PICTURE_GIANT`].
pub fn most_for_one_picture() -> u64 {
    let installed = installed_bytes().unwrap_or(MEMORY_IF_UNKNOWN);
    (installed / SHARE_OF_MEMORY).max(PICTURE_GIANT)
}

/// The memory installed in this computer, in bytes, or `None` if the
/// system would not say.
pub fn installed_bytes() -> Option<u64> {
    static INSTALLED: OnceLock<Option<u64>> = OnceLock::new();
    *INSTALLED.get_or_init(|| ask_the_system().filter(|bytes| *bytes > 0))
}

#[cfg(target_os = "linux")]
fn ask_the_system() -> Option<u64> {
    let about = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = about.lines().find(|line| line.starts_with("MemTotal:"))?;
    let kilobytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    kilobytes.checked_mul(1024)
}

#[cfg(target_os = "macos")]
fn ask_the_system() -> Option<u64> {
    use std::ffi::{c_char, c_int, c_void};

    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            old_length: *mut usize,
            new: *mut c_void,
            new_length: usize,
        ) -> c_int;
    }
    let mut bytes: u64 = 0;
    let mut length = size_of::<u64>();
    // SAFETY: the name ends in a zero byte, and the system is given a
    // number to write into together with that number's size.
    let outcome = unsafe {
        sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut bytes).cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    (outcome == 0 && length == size_of::<u64>()).then_some(bytes)
}

#[cfg(windows)]
fn ask_the_system() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    // SAFETY: the structure is plain numbers, so all zeroes is a valid
    // value, and the call is told its exact size.
    unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut status) != 0).then_some(status.ullTotalPhys)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn ask_the_system() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_says_how_much_memory_it_has() {
        // Anything that can build and test Lightfolder has between a
        // quarter of a gigabyte and a great deal.
        let bytes = installed_bytes().expect("the system says how much memory it has");
        assert!(bytes > 256 * 1024 * 1024, "{bytes}");
        assert!(bytes < 1 << 50, "{bytes}");
    }
}
