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
///
/// On Windows, `owner` is the Lightfolder window the dialog belongs to, so
/// it opens in front of that window. Zero means Windows is given no owner.
/// A Mac ignores it.
pub fn open_with_a_chosen_program(path: &Path, owner: isize) -> io::Result<bool> {
    #[cfg(windows)]
    {
        return ask_the_shell_to_open_with(owner, path);
    }
    #[cfg(not(windows))]
    {
        let _ = owner;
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

/// The bit the shell requires before it will show Open with.
/// `SEE_MASK_INVOKEIDLIST`. Without it, asking does nothing.
#[cfg(any(windows, test))]
const OPEN_WITH_INVOKE: u32 = 12;
/// The call waits until Windows has taken the path, so the path is not
/// freed while the shell is still reading it. `SEE_MASK_NOASYNC`.
#[cfg(any(windows, test))]
const OPEN_WITH_WAIT: u32 = 256;
/// A normal window. `SW_SHOWNORMAL`.
#[cfg(any(windows, test))]
const OPEN_WITH_SHOW: i32 = 1;

/// What the Windows shell is asked, so a test can see it without Windows.
/// The verb is the one Explorer uses for Open with. The file is a path,
/// not a command line, and it is not wrapped in quotation marks.
#[cfg(any(windows, test))]
struct OpenWithAsk {
    verb: &'static str,
    file: String,
    mask: u32,
    show: i32,
}

#[cfg(any(windows, test))]
fn open_with_ask(path: &str) -> OpenWithAsk {
    OpenWithAsk {
        verb: "openas",
        file: plain_windows_path(path),
        mask: OPEN_WITH_INVOKE | OPEN_WITH_WAIT,
        show: OPEN_WITH_SHOW,
    }
}

/// Asks the Windows shell to show its Open with dialog for this file, the
/// way Explorer does from a file's own menu. Windows opens the file if a
/// program is picked. Lightfolder does not start a program by name, and it
/// does not change which program usually opens this kind of file.
///
/// Asked on a thread of its own. The shell wants that thread set up in a
/// particular way, and the window's own thread has to stay free: Windows
/// talks to the owner window while the dialog is up, and both would wait
/// forever if the dialog were asked for on that same thread.
#[cfg(windows)]
fn ask_the_shell_to_open_with(owner: isize, path: &Path) -> io::Result<bool> {
    let ask = open_with_ask(&path.to_string_lossy());
    let (tell, heard) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("open-with".into())
        .spawn(move || {
            let _ = tell.send(show_open_with_on_this_thread(owner, &ask));
        })?;
    heard
        .recv()
        .unwrap_or_else(|_| Err(io::Error::other("Open with did not answer")))
}

/// Shows the dialog on the calling thread, which has been set up for the shell.
#[cfg(windows)]
fn show_open_with_on_this_thread(owner: isize, ask: &OpenWithAsk) -> io::Result<bool> {
    use std::ptr::null;
    use windows_sys::Win32::Foundation::{ERROR_CANCELLED, GetLastError, HWND};
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{SHELLEXECUTEINFOW, ShellExecuteExW};

    let verb: Vec<u16> = ask.verb.encode_utf16().chain(Some(0)).collect();
    let file: Vec<u16> = ask.file.encode_utf16().chain(Some(0)).collect();
    // The other fields stay empty. Default leaves them null, which is no
    // parameters, no starting folder, and no program class.
    let mut info = SHELLEXECUTEINFOW::default();
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = ask.mask;
    info.hwnd = owner as HWND;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.nShow = ask.show;
    // SAFETY: this thread has not been set up for the shell yet, and the
    // set-up is undone before the thread ends. `verb` and `file` are
    // zero-terminated and live until the call returns. The mask makes the
    // call wait until Windows has taken them. `hwnd` is the Lightfolder
    // window, or null. The call is not a command line: the shell is given
    // the path as a path.
    unsafe {
        let set_up = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if set_up < 0 {
            return Err(io::Error::other(format!(
                "preparing the thread for Open with failed with {:#010x}",
                set_up as u32
            )));
        }
        let shown = ShellExecuteExW(&mut info);
        let code = if shown == 0 { GetLastError() } else { 0 };
        CoUninitialize();
        if shown != 0 || code == ERROR_CANCELLED {
            Ok(shown != 0)
        } else {
            Err(io::Error::other(format!(
                "Windows did not show Open with ({code:#010x})"
            )))
        }
    }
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
        let ask = open_with_ask(r"\\?\C:\Photos\IMG 1.jpg");
        assert_eq!(ask.verb, "openas");
        assert_eq!(ask.file, r"C:\Photos\IMG 1.jpg");
        // A space stays a space. Quotation marks would be part of the name.
        assert!(!ask.file.contains('"'));
        // Without the first of these the shell shows nothing.
        assert_eq!(ask.mask & OPEN_WITH_INVOKE, OPEN_WITH_INVOKE);
        assert_eq!(ask.mask & OPEN_WITH_WAIT, OPEN_WITH_WAIT);
        assert_eq!(ask.show, 1);
    }

    /// The numbers above are the ones Windows documents, not lookalikes.
    #[cfg(windows)]
    #[test]
    fn the_open_with_mask_is_the_one_windows_documents() {
        use windows_sys::Win32::UI::Shell::{SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC};
        assert_eq!(OPEN_WITH_INVOKE, SEE_MASK_INVOKEIDLIST);
        assert_eq!(OPEN_WITH_WAIT, SEE_MASK_NOASYNC);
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
