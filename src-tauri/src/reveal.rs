//! Shows a file in the computer's file manager: opens the folder it is in,
//! with the file selected. The file itself is not opened.

use std::io;
use std::path::Path;

/// What the file manager is called on this system.
pub const FILE_MANAGER: &str = if cfg!(windows) {
    "Explorer"
} else if cfg!(target_os = "macos") {
    "Finder"
} else {
    "The file manager"
};

#[cfg(windows)]
pub fn reveal(path: &Path) -> io::Result<()> {
    let plain = plain_windows_path(&path.to_string_lossy());
    // Asked of the Windows shell itself, on a thread of its own because the
    // shell wants its caller set up in a particular way.
    let asked = {
        let plain = plain.clone();
        std::thread::spawn(move || ask_the_shell_to_select(&plain))
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("asking the shell failed")))
    };
    match asked {
        Ok(()) => Ok(()),
        Err(error) => {
            eprintln!("The shell could not show {plain} ({error}); starting Explorer instead.");
            start_explorer_on(&plain)
        }
    }
}

/// The reliable way: the shell opens the folder, or brings forward the
/// window already showing it, and selects the file.
#[cfg(windows)]
fn ask_the_shell_to_select(path: &str) -> io::Result<()> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName};

    let failed = |what: &str, code: i32| {
        Err(io::Error::other(format!(
            "{what} failed with {:#010x}",
            code as u32
        )))
    };
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    // SAFETY: `wide` ends in a zero and outlives the calls; `item` is
    // filled in by the shell and given back to it to free; the shell's
    // set-up of this thread is undone before the thread ends.
    unsafe {
        let set_up = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if set_up < 0 {
            return failed("CoInitializeEx", set_up);
        }
        let mut item = null_mut();
        let found = SHParseDisplayName(wide.as_ptr(), null_mut(), &mut item, 0, null_mut());
        let outcome = if found < 0 || item.is_null() {
            failed("SHParseDisplayName", found)
        } else {
            let shown = SHOpenFolderAndSelectItems(item, 0, null(), 0);
            ILFree(item);
            if shown < 0 {
                failed("SHOpenFolderAndSelectItems", shown)
            } else {
                Ok(())
            }
        };
        CoUninitialize();
        outcome
    }
}

/// The fallback: Explorer started with the file named on its command
/// line. It opens the folder, but does not always select the file.
#[cfg(windows)]
fn start_explorer_on(path: &str) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    // Windows's own Explorer, by its full path, so that no other program
    // of that name can be started instead.
    let explorer = std::env::var_os("SystemRoot")
        .map(|windows| Path::new(&windows).join("explorer.exe"))
        .filter(|explorer| explorer.is_file())
        .unwrap_or_else(|| "explorer.exe".into());
    Command::new(explorer)
        .raw_arg(select_argument(path))
        .spawn()
        .map(drop)
}

/// The path as Explorer understands it: with Windows's own separator, and
/// without the prefix Windows puts on very long paths, which the shell
/// does not take.
#[cfg(any(windows, test))]
fn plain_windows_path(path: &str) -> String {
    let path = path.replace('/', "\\");
    if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{share}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        path
    }
}

/// What Explorer is told. The path is always put in quotation marks, which
/// a name with a comma or a space in it needs; a Windows file name cannot
/// itself contain one.
#[cfg(any(windows, test))]
fn select_argument(path: &str) -> String {
    format!("/select,\"{path}\"")
}

#[cfg(target_os = "macos")]
pub fn reveal(path: &Path) -> io::Result<()> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(path)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("open -R ended with {status}")))
    }
}

/// Lightfolder is not released for Linux; this is for working on it there.
/// The folder is opened, without the file selected.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn reveal(path: &Path) -> io::Result<()> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("the file is in no folder"))?;
    open::that_detached(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_put_the_way_explorer_understands_it() {
        assert_eq!(
            plain_windows_path(r"C:\Users\Andrew\Pictures\IMG 2041.jpg"),
            r"C:\Users\Andrew\Pictures\IMG 2041.jpg"
        );
        assert_eq!(
            plain_windows_path(r"D:\a\_temp/library\2012/IMG_0147.jpg"),
            r"D:\a\_temp\library\2012\IMG_0147.jpg"
        );
        // A very long path, and one on another computer.
        assert_eq!(
            plain_windows_path(r"\\?\C:\Photos\IMG.jpg"),
            r"C:\Photos\IMG.jpg"
        );
        assert_eq!(
            plain_windows_path(r"\\?\UNC\nas\photos\IMG.jpg"),
            r"\\nas\photos\IMG.jpg"
        );
        assert_eq!(
            plain_windows_path(r"\\nas\photos\IMG.jpg"),
            r"\\nas\photos\IMG.jpg"
        );
    }

    #[test]
    fn explorer_is_given_the_whole_path_in_quotation_marks() {
        assert_eq!(
            select_argument(r"C:\Users\Andrew\Pictures\2019, Lisbon\IMG 2041.jpg"),
            r#"/select,"C:\Users\Andrew\Pictures\2019, Lisbon\IMG 2041.jpg""#
        );
    }
}
