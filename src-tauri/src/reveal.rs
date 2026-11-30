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
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    // Windows's own Explorer, by its full path, so that no other program
    // of that name can be started instead.
    let explorer = std::env::var_os("SystemRoot")
        .map(|windows| Path::new(&windows).join("explorer.exe"))
        .filter(|explorer| explorer.is_file())
        .unwrap_or_else(|| "explorer.exe".into());
    Command::new(explorer)
        .raw_arg(select_argument(&path.to_string_lossy()))
        .spawn()
        .map(drop)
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
    fn explorer_is_given_the_whole_path_in_quotation_marks() {
        assert_eq!(
            select_argument(r"C:\Users\Andrew\Pictures\2019, Lisbon\IMG 2041.jpg"),
            r#"/select,"C:\Users\Andrew\Pictures\2019, Lisbon\IMG 2041.jpg""#
        );
    }
}
