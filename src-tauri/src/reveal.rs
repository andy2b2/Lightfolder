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

/// Opens the system's own list of programs, then opens the file in the one
/// that was picked. `Ok(false)` means the person closed the list.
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

/// What Windows is told to show its Open With list for this path.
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

/// A program offered for this kind of file. `token` is sent back by the
/// window and checked against a fresh list before that program is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    pub token: String,
}

/// Programs that open this kind of file, from the extension alone. The file
/// is not opened, so an online-only file is not downloaded.
pub fn programs_for(path: &Path) -> Vec<Program> {
    let Some(extension) = plain_extension(path) else {
        return Vec::new();
    };
    programs_for_extension(&extension)
}

/// Starts `token` on `file` only when `token` is one of the programs just
/// offered for that kind of file. `Ok(false)` means it was not offered.
pub fn open_with_listed_program(file: &Path, token: &str) -> io::Result<bool> {
    if !programs_for(file)
        .iter()
        .any(|program| program.token == token)
    {
        return Ok(false);
    }
    start_listed_program(token, file)?;
    Ok(true)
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

/// The file's ending, when it is a short plain word. Anything else is
/// refused, so it cannot be used to build a registry path or a script.
fn plain_extension(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?;
    if (1..=16).contains(&extension.len())
        && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
    {
        Some(extension.to_ascii_lowercase())
    } else {
        None
    }
}

/// The program named at the start of a shell open command, when it is an
/// `.exe` path and not a Windows helper such as rundll32.
#[cfg(any(windows, test))]
fn exe_from_command(command: &str) -> Option<String> {
    let command = command.trim();
    let exe = if let Some(rest) = command.strip_prefix('"') {
        rest.get(..rest.find('"')?)?.to_owned()
    } else {
        command.split_whitespace().next()?.to_owned()
    };
    let lower = exe.to_ascii_lowercase();
    if !lower.ends_with(".exe") {
        return None;
    }
    // `\` is a separator only on Windows, and this text is a Windows path
    // even when the tests run on Linux.
    let name = exe
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(&exe)
        .to_ascii_lowercase();
    if matches!(
        name.as_str(),
        "rundll32.exe" | "dllhost.exe" | "openwith.exe"
    ) {
        return None;
    }
    Some(exe)
}

/// The value names on each `reg query` line, including ones with no data.
#[cfg(any(windows, test))]
fn reg_value_names(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let (left, _) = line.split_once("REG_")?;
            let name = left.trim();
            if name.is_empty() || name == "(Default)" {
                None
            } else {
                Some(name.to_owned())
            }
        })
        .collect()
}

/// `name` and `data` from each REG_SZ line of `reg query`.
#[cfg(any(windows, test))]
fn reg_sz_lines(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (left, data) = line.split_once("REG_SZ")?;
            let name = left.trim();
            let data = data.trim();
            if name.is_empty() || data.is_empty() {
                return None;
            }
            Some((name.to_owned(), data.to_owned()))
        })
        .collect()
}

#[cfg(windows)]
fn programs_for_extension(extension: &str) -> Vec<Program> {
    use std::collections::HashSet;
    let mut programs = Vec::new();
    let mut seen = HashSet::new();
    let list = format!(
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.{extension}\OpenWithList"
    );
    let mut exes = Vec::new();
    if let Some(text) = reg_query(&list) {
        let rows = reg_sz_lines(&text);
        let order = rows
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("MRUList"))
            .map(|(_, data)| data.clone())
            .unwrap_or_default();
        let mut named: Vec<(String, String)> = rows
            .into_iter()
            .filter(|(name, data)| {
                !name.eq_ignore_ascii_case("MRUList") && !data.contains(['\\', '/'])
            })
            .collect();
        named.sort_by_key(|(name, _)| {
            order
                .find(name.chars().next().unwrap_or('\0'))
                .unwrap_or(usize::MAX)
        });
        exes.extend(named.into_iter().map(|(_, data)| data));
    }
    let progids = format!(
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.{extension}\OpenWithProgids"
    );
    if let Some(text) = reg_query(&progids) {
        for progid in reg_value_names(&text) {
            if let Some(exe) = command_exe_for_progid(&progid) {
                exes.push(exe);
            }
        }
    }
    for exe in exes {
        let Some(program) = program_from_exe(&exe) else {
            continue;
        };
        if seen.insert(program.token.to_ascii_lowercase()) {
            programs.push(program);
        }
        if programs.len() == 12 {
            break;
        }
    }
    programs
}

#[cfg(windows)]
fn command_exe_for_progid(progid: &str) -> Option<String> {
    if progid.is_empty()
        || progid.len() > 200
        || progid.contains(['\\', '/', '\n', '\r'])
        || progid.contains("..")
    {
        return None;
    }
    let key = format!(r"HKLM\SOFTWARE\Classes\{progid}\shell\open\command");
    let text = reg_query(&key)?;
    let command = reg_sz_lines(&text)
        .into_iter()
        .find(|(name, _)| name == "(Default)")
        .map(|(_, data)| data)?;
    exe_from_command(&command)
}

#[cfg(windows)]
fn program_from_exe(exe: &str) -> Option<Program> {
    let file_name = Path::new(exe).file_name()?.to_str()?;
    if file_name.contains(['\\', '/']) || !file_name.to_ascii_lowercase().ends_with(".exe") {
        return None;
    }
    let paths = format!(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{file_name}");
    let full = reg_query(&paths).and_then(|text| {
        reg_sz_lines(&text)
            .into_iter()
            .find(|(name, _)| name == "(Default)")
            .map(|(_, data)| data)
    })?;
    if !Path::new(&full).is_file() {
        return None;
    }
    let friendly_key = format!(r"HKLM\SOFTWARE\Classes\Applications\{file_name}");
    let name = reg_query(&friendly_key)
        .and_then(|text| {
            reg_sz_lines(&text).into_iter().find_map(|(name, data)| {
                (name.eq_ignore_ascii_case("FriendlyAppName") && !data.starts_with('@'))
                    .then_some(data)
            })
        })
        .unwrap_or_else(|| {
            Path::new(file_name)
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| file_name.to_owned())
        });
    Some(Program { name, token: full })
}

#[cfg(windows)]
fn reg_query(key: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;

    let reg = std::env::var_os("SystemRoot")
        .map(|windows| Path::new(&windows).join("System32").join("reg.exe"))
        .filter(|reg| reg.is_file())
        .unwrap_or_else(|| "reg.exe".into());
    // No console window. One flashing up would take the focus from
    // Lightfolder, and the menu that asked for this list would close.
    let output = std::process::Command::new(reg)
        .args(["query", key])
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

#[cfg(windows)]
fn start_listed_program(token: &str, file: &Path) -> io::Result<()> {
    let plain = plain_windows_path(&file.to_string_lossy());
    std::process::Command::new(token)
        .arg(plain)
        .spawn()
        .map(drop)
}

#[cfg(target_os = "macos")]
fn programs_for_extension(extension: &str) -> Vec<Program> {
    let output = std::process::Command::new("/usr/bin/osascript")
        .arg("-l")
        .arg("JavaScript")
        .env("LIGHTFOLDER_EXT", extension)
        .arg("-e")
        .arg(MAC_PROGRAMS_SCRIPT)
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut programs = Vec::new();
    for line in text.lines() {
        let Some((name, path)) = line.split_once('\t') else {
            continue;
        };
        let name = name.trim();
        let path = path.trim();
        if name.is_empty() || !path.ends_with(".app") || path.contains('\n') || path.contains('\0')
        {
            continue;
        }
        programs.push(Program {
            name: name.to_owned(),
            token: path.to_owned(),
        });
        if programs.len() == 12 {
            break;
        }
    }
    programs
}

#[cfg(target_os = "macos")]
const MAC_PROGRAMS_SCRIPT: &str = r#"
ObjC.import("CoreServices");
ObjC.import("AppKit");
var ext = $.NSProcessInfo.processInfo.environment.objectForKey("LIGHTFOLDER_EXT");
if (ext.isNil()) { "" } else {
  var uti = $.UTTypeCreatePreferredIdentifierForTag($.kUTTagClassFilenameExtension, ext, null);
  var handlers = uti.isNil() ? null : $.LSCopyAllRoleHandlersForContentType(uti, $.kLSRolesAll);
  var lines = [];
  if (!handlers.isNil()) {
    for (var i = 0; i < handlers.count && lines.length < 12; i++) {
      var bid = handlers.objectAtIndex(i);
      var url = $.NSWorkspace.sharedWorkspace.URLForApplicationWithBundleIdentifier(bid);
      if (url.isNil()) continue;
      var path = url.path.js;
      var name = $.NSFileManager.defaultManager.displayNameAtPath(path).js;
      if (name && path) lines.push(name + "\t" + path);
    }
  }
  lines.join("\n");
}
"#;

#[cfg(target_os = "macos")]
fn start_listed_program(token: &str, file: &Path) -> io::Result<()> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg("-a")
        .arg(token)
        .arg(file)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("open -a ended with {status}")))
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn programs_for_extension(_extension: &str) -> Vec<Program> {
    Vec::new()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn start_listed_program(_token: &str, _file: &Path) -> io::Result<()> {
    Err(io::Error::other(
        "choosing a program from the list is for Windows and Mac",
    ))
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
    fn windows_is_asked_for_its_own_open_with_list() {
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
    fn a_program_command_yields_its_exe_and_not_a_windows_helper() {
        assert_eq!(
            exe_from_command(r#""C:\Program Files\Paint\mspaint.exe" "%1""#).as_deref(),
            Some(r"C:\Program Files\Paint\mspaint.exe")
        );
        assert_eq!(
            exe_from_command(r"C:\Windows\system32\rundll32.exe shell32.dll,OpenAs_RunDLL %1"),
            None
        );
        assert_eq!(exe_from_command("notepad"), None);
    }

    #[test]
    fn reg_query_text_is_read_as_names_and_values() {
        let text = "\
HKEY_CURRENT_USER\\Software\\Example\n\
    a    REG_SZ    mspaint.exe\n\
    MRUList    REG_SZ    a\n\
    jpegfile    REG_NONE\n\
    (Default)    REG_SZ    C:\\Windows\\system32\\mspaint.exe\n";
        assert_eq!(
            reg_sz_lines(text),
            [
                ("a".to_owned(), "mspaint.exe".to_owned()),
                ("MRUList".to_owned(), "a".to_owned()),
                (
                    "(Default)".to_owned(),
                    r"C:\Windows\system32\mspaint.exe".to_owned()
                ),
            ]
        );
        assert_eq!(
            reg_value_names(text),
            ["a".to_owned(), "MRUList".to_owned(), "jpegfile".to_owned()]
        );
    }

    #[test]
    fn only_a_plain_extension_is_used_to_look_up_programs() {
        assert!(
            programs_for(Path::new("photo.jpg")).is_empty()
                || cfg!(windows)
                || cfg!(target_os = "macos")
        );
        assert!(programs_for(Path::new("photo")).is_empty());
        assert!(programs_for(Path::new("photo.jpg;rm")).is_empty());
        assert!(programs_for(Path::new("photo.j pg")).is_empty());
    }

    #[test]
    fn opening_a_folder_does_not_ask_explorer_to_select_it() {
        assert_eq!(
            explorer_folder_argument(r"\\?\C:\Users\Andrew\Pictures\2019, Lisbon"),
            r#""C:\Users\Andrew\Pictures\2019, Lisbon""#
        );
    }
}
