//! Hands a file to the system, as the file manager would: shows it there,
//! in its folder and selected, or opens it in the program for its kind.
//! Lightfolder itself does not open the file either way.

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

/// Opens the file in the program this computer uses for its kind, which
/// is what double-clicking it in the file manager does. The system is
/// given the file's name and does the rest.
pub fn open_with_its_program(path: &Path) -> io::Result<()> {
    // Windows is given the path as Explorer would write it.
    #[cfg(windows)]
    let path = std::path::PathBuf::from(plain_windows_path(&path.to_string_lossy()));
    open::that_detached(path)
}

/// Opens the system's own Open With dialog, then opens the file in the
/// program that was picked. `Ok(false)` means the person closed the dialog.
/// Lightfolder does not list programs itself, and it does not open the file.
pub fn open_with_a_chosen_program(path: &Path) -> io::Result<bool> {
    #[cfg(windows)]
    {
        let plain = plain_windows_path(&path.to_string_lossy());
        let rundll = std::env::var_os("SystemRoot")
            .map(|windows| Path::new(&windows).join("System32").join("rundll32.exe"))
            .filter(|rundll| rundll.is_file())
            .unwrap_or_else(|| "rundll32.exe".into());
        std::process::Command::new(rundll)
            .args(open_as_arguments(&plain))
            .spawn()
            .map(|_| true)
    }
    #[cfg(target_os = "macos")]
    {
        let chosen = std::process::Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg("POSIX path of (choose application with prompt \"Open with\")")
            .output()?;
        if !chosen.status.success() {
            return Ok(false);
        }
        let app = String::from_utf8_lossy(&chosen.stdout);
        let app = app.trim();
        if app.is_empty() {
            return Ok(false);
        }
        let status = std::process::Command::new("/usr/bin/open")
            .arg("-a")
            .arg(app)
            .arg(path)
            .status()?;
        if status.success() {
            Ok(true)
        } else {
            Err(io::Error::other(format!("open -a ended with {status}")))
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        open::that_detached(path)?;
        Ok(true)
    }
}

/// What Windows is told to show its Open With dialog for this path.
#[cfg(any(windows, test))]
fn open_as_arguments(path: &str) -> [String; 2] {
    [
        "shell32.dll,OpenAs_RunDLL".to_owned(),
        plain_windows_path(path),
    ]
}

/// Shows the file in the file manager: opens the folder it is in, with
/// the file selected.
#[cfg(windows)]
pub fn reveal(path: &Path) -> io::Result<()> {
    let plain = plain_windows_path(&path.to_string_lossy());
    // Asked of the Windows shell itself, on a thread of its own because the
    // shell wants its caller set up in a particular way, and because the
    // asking goes on for a moment after this returns.
    let (tell, heard) = std::sync::mpsc::channel();
    {
        let plain = plain.clone();
        std::thread::Builder::new()
            .name("show-in-explorer".into())
            .spawn(move || ask_the_shell_to_select(&plain, &tell))?;
    }
    let asked = heard
        .recv()
        .unwrap_or_else(|_| Err(io::Error::other("asking the shell failed")));
    match asked {
        Ok(()) => Ok(()),
        Err(error) => {
            eprintln!("The shell could not show {plain} ({error}); starting Explorer instead.");
            start_explorer_on(&plain)
        }
    }
}

/// How long after Explorer was first asked it is asked again.
#[cfg(windows)]
const ASK_AGAIN_AFTER: std::time::Duration = std::time::Duration::from_millis(1500);

/// The shell opens the folder, or brings forward the window already
/// showing it, and selects the file. `tell` hears how the asking went.
///
/// It is asked twice. An Explorer window that has only just opened does
/// not always select the file it was opened for: the folder appears with
/// nothing selected. Asked again once the window is there, Explorer
/// selects the file in that same window.
#[cfg(windows)]
fn ask_the_shell_to_select(path: &str, tell: &std::sync::mpsc::Sender<io::Result<()>>) {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{
        ILClone, ILFindLastID, ILFree, ILRemoveLastID, SHOpenFolderAndSelectItems,
        SHParseDisplayName,
    };

    let failed = |what: &str, code: i32| {
        Err(io::Error::other(format!(
            "{what} failed with {:#010x}",
            code as u32
        )))
    };
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    // SAFETY: `wide` ends in a zero and outlives the calls. `item` and
    // `folder` are made by the shell, used only while they live, and given
    // back to it to free; `file` points into `item`. The shell's set-up of
    // this thread is undone before the thread ends.
    unsafe {
        let set_up = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if set_up < 0 {
            let _ = tell.send(failed("CoInitializeEx", set_up));
            return;
        }
        let mut item = null_mut();
        let found = SHParseDisplayName(wide.as_ptr(), null_mut(), &mut item, 0, null_mut());
        if found < 0 || item.is_null() {
            let _ = tell.send(failed("SHParseDisplayName", found));
            CoUninitialize();
            return;
        }
        // The folder, and the file as it is named within that folder.
        let folder = ILClone(item);
        let split = !folder.is_null() && ILRemoveLastID(folder) != 0;
        let file = ILFindLastID(item).cast_const();
        let select = || {
            if split && !file.is_null() {
                SHOpenFolderAndSelectItems(folder, 1, &file, 0)
            } else {
                SHOpenFolderAndSelectItems(item, 0, null(), 0)
            }
        };

        let shown = select();
        let _ = tell.send(if shown < 0 {
            failed("SHOpenFolderAndSelectItems", shown)
        } else {
            Ok(())
        });
        if shown >= 0 {
            std::thread::sleep(ASK_AGAIN_AFTER);
            let again = select();
            if again < 0 {
                eprintln!(
                    "Asking Explorer a second time to select {path} failed with {:#010x}.",
                    again as u32
                );
            }
        }
        if !folder.is_null() {
            ILFree(folder);
        }
        ILFree(item);
        CoUninitialize();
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

/// Opens the folder itself in the file manager, so its contents are what
/// you see. The folder is not read by Lightfolder.
#[cfg(windows)]
pub fn open_folder(path: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let plain = plain_windows_path(&path.to_string_lossy());
    let explorer = std::env::var_os("SystemRoot")
        .map(|windows| Path::new(&windows).join("explorer.exe"))
        .filter(|explorer| explorer.is_file())
        .unwrap_or_else(|| "explorer.exe".into());
    Command::new(explorer)
        .raw_arg(explorer_folder_argument(&plain))
        .spawn()
        .map(drop)
}

/// Opens the folder in Finder.
#[cfg(target_os = "macos")]
pub fn open_folder(path: &Path) -> io::Result<()> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg(path)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("open ended with {status}")))
    }
}

/// Lightfolder is not released for Linux; this is for working on it there.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn open_folder(path: &Path) -> io::Result<()> {
    open::that_detached(path)
}

/// What Explorer is given to open a folder: the path in quotation marks,
/// and not `/select`, which would show the parent with the folder selected.
#[cfg(any(windows, test))]
fn explorer_folder_argument(path: &str) -> String {
    format!("\"{}\"", plain_windows_path(path))
}

/// The path as the file manager would show it, for copying.
pub fn path_to_show(path: &Path) -> String {
    #[cfg(windows)]
    {
        plain_windows_path(&path.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        path.to_string_lossy().into_owned()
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
    fn windows_is_asked_for_its_own_open_with_dialog() {
        assert_eq!(
            open_as_arguments(r"\\?\C:\Photos\IMG 1.jpg"),
            [
                "shell32.dll,OpenAs_RunDLL".to_owned(),
                r"C:\Photos\IMG 1.jpg".to_owned(),
            ]
        );
    }

    #[test]
    fn explorer_is_given_the_whole_path_in_quotation_marks() {
        assert_eq!(
            select_argument(r"C:\Users\Andrew\Pictures\2019, Lisbon\IMG 2041.jpg"),
            r#"/select,"C:\Users\Andrew\Pictures\2019, Lisbon\IMG 2041.jpg""#
        );
    }

    #[test]
    fn opening_a_folder_does_not_ask_explorer_to_select_it() {
        assert_eq!(
            explorer_folder_argument(r"\\?\C:\Users\Andrew\Pictures\2019, Lisbon"),
            r#""C:\Users\Andrew\Pictures\2019, Lisbon""#
        );
    }
}
