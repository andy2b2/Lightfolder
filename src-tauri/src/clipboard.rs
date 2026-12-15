//! Puts the original files on the clipboard, so a paste into Explorer or
//! Finder gets those files.
//!
//! One path or several. Nothing here reads a file: the caller has already
//! left out anything whose contents are online only. A picture is not put
//! on the clipboard. On Linux the clipboard holds one thing, and a picture
//! would take the place of the files. On Windows and a Mac, a picture next
//! to the files can be what another program pastes instead of the originals.

use std::path::Path;
use std::process::{Command, Stdio};

/// Puts `paths` on the clipboard. Fails, with a sentence, when the
/// clipboard cannot be opened or will not take the files. An empty list is
/// refused: there is nothing to paste.
pub fn place<P: AsRef<Path>>(paths: &[P]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("The files could not be copied.".to_owned());
    }
    #[cfg(windows)]
    {
        place_windows(paths)
    }
    #[cfg(target_os = "macos")]
    {
        place_mac(paths)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        place_linux(paths)
    }
}

/// The file list Windows puts on the clipboard: a 20-byte header, then
/// each path in its wide characters, each ended by a zero, then one more
/// zero after the last path.
#[cfg(any(windows, test))]
fn hdrop_bytes(paths: &[&str]) -> Vec<u8> {
    let mut wide: Vec<u16> = Vec::new();
    for path in paths {
        wide.extend(path.encode_utf16());
        wide.push(0);
    }
    wide.push(0);
    let mut bytes = Vec::with_capacity(20 + wide.len() * 2);
    bytes.extend_from_slice(&20u32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    // The paths are wide characters, not bytes.
    bytes.extend_from_slice(&1i32.to_le_bytes());
    for unit in wide {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

/// Explorer reads this to tell a copy from a cut. Copy, so a paste does
/// not move the originals.
#[cfg(any(windows, test))]
const DROPEFFECT_COPY: u32 = 1;

#[cfg(any(windows, test))]
fn copy_effect_bytes() -> [u8; 4] {
    DROPEFFECT_COPY.to_le_bytes()
}

/// `file:///…` for each path, separated the way a file list asks. Linux
/// pastes this.
#[cfg(any(not(any(windows, target_os = "macos")), test))]
fn uri_list<P: AsRef<Path>>(paths: &[P]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for path in paths {
        bytes.extend_from_slice(file_uri(path.as_ref()).as_bytes());
        bytes.extend_from_slice(b"\r\n");
    }
    bytes
}

/// `file:///…`, with anything that is not a plain part of a path encoded.
#[cfg(any(not(any(windows, target_os = "macos")), test))]
fn file_uri(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut uri = String::from("file://");
    if !text.starts_with('/') {
        uri.push('/');
    }
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                uri.push(byte as char);
            }
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

#[cfg(windows)]
fn place_windows<P: AsRef<Path>>(paths: &[P]) -> Result<(), String> {
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{GlobalFree, HANDLE};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };

    /// A list of files. Explorer pastes this.
    const CF_HDROP: u32 = 15;

    struct Close;
    impl Drop for Close {
        fn drop(&mut self) {
            unsafe { CloseClipboard() };
        }
    }

    fn global(bytes: &[u8]) -> HANDLE {
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) };
        if handle.is_null() {
            return std::ptr::null_mut();
        }
        let pointer = unsafe { GlobalLock(handle) } as *mut u8;
        if pointer.is_null() {
            unsafe { GlobalFree(handle) };
            return std::ptr::null_mut();
        }
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer, bytes.len());
            GlobalUnlock(handle);
        }
        handle
    }

    fn give(format: u32, bytes: &[u8]) -> bool {
        let handle = global(bytes);
        if handle.is_null() {
            return false;
        }
        if unsafe { SetClipboardData(format, handle) }.is_null() {
            unsafe { GlobalFree(handle) };
            return false;
        }
        true
    }

    let mut opened = false;
    for _ in 0..8 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            opened = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    if !opened {
        return Err(
            "The files could not be copied. Another program is using the clipboard.".to_owned(),
        );
    }
    let _close = Close;
    if unsafe { EmptyClipboard() } == 0 {
        return Err("The files could not be copied.".to_owned());
    }

    let effect = {
        static FORMAT: OnceLock<u32> = OnceLock::new();
        *FORMAT.get_or_init(|| {
            let name: Vec<u16> = "Preferred DropEffect"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            unsafe { RegisterClipboardFormatW(name.as_ptr()) }
        })
    };
    let shown: Vec<String> = paths
        .iter()
        .map(|path| crate::reveal::path_to_show(path.as_ref()))
        .collect();
    let listed: Vec<&str> = shown.iter().map(String::as_str).collect();
    // The mark is set whenever the files are. Without it, Explorer can
    // treat the paste as a cut and move the originals.
    let files_ok = give(CF_HDROP, &hdrop_bytes(&listed));
    let effect_ok = effect != 0 && give(effect, &copy_effect_bytes());
    if files_ok && effect_ok {
        return Ok(());
    }
    unsafe { EmptyClipboard() };
    Err("The files could not be copied.".to_owned())
}

#[cfg(target_os = "macos")]
fn place_mac<P: AsRef<Path>>(paths: &[P]) -> Result<(), String> {
    let mut command = Command::new("/usr/bin/osascript");
    command
        .arg("-l")
        .arg("JavaScript")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for path in paths {
        command.arg(crate::reveal::path_to_show(path.as_ref()));
    }
    let output = command.spawn().and_then(|mut child| {
        use std::io::Write;
        if let Some(stdin) = child.stdin.as_mut() {
            stdin.write_all(MAC_SCRIPT.as_bytes())?;
        }
        child.wait_with_output()
    });
    let output = output.map_err(|_| "The files could not be copied.".to_owned())?;
    if !output.status.success() {
        return Err("The files could not be copied.".to_owned());
    }
    let said = String::from_utf8_lossy(&output.stdout);
    if said.contains("file") {
        Ok(())
    } else {
        Err("The files could not be copied.".to_owned())
    }
}

/// Paths arrive as arguments, never written into the script. One file is
/// also offered as a single file address. Several are offered only as the
/// list, so that one address cannot be read as the only file.
#[cfg(any(target_os = "macos", test))]
const MAC_SCRIPT: &str = r#"function run(argv) {
  ObjC.import("AppKit");
  var pasteboard = $.NSPasteboard.generalPasteboard;
  var types = $.NSMutableArray.array;
  var names = $.NSMutableArray.array;
  var count = 0;
  var only = "";
  for (var i = 0; i < argv.length; i++) {
    if (argv[i].length === 0) continue;
    if (count === 0) only = argv[i];
    names.addObject($(argv[i]));
    count++;
  }
  if (count === 0) return "no";
  types.addObject("NSFilenamesPboardType");
  if (count === 1) types.addObject("public.file-url");
  pasteboard.clearContents;
  pasteboard.declareTypesOwner(types, null);
  var listed = false;
  if (pasteboard.setPropertyListForType(names, $("NSFilenamesPboardType"))) listed = true;
  if (!listed) return "no";
  if (count === 1) {
    var url = $.NSURL.fileURLWithPath($(only));
    pasteboard.setStringForType(url.absoluteString, $("public.file-url"));
  }
  return "file";
}
"#;

#[cfg(not(any(windows, target_os = "macos")))]
fn place_linux<P: AsRef<Path>>(paths: &[P]) -> Result<(), String> {
    // One write replaces whatever was there. The list of files is that
    // one thing, so a paste can get every file.
    if write_one("text/uri-list", &uri_list(paths)) {
        Ok(())
    } else {
        Err("The files could not be copied.".to_owned())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn write_one(mime: &str, bytes: &[u8]) -> bool {
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && write_with("wl-copy", &["--type", mime], bytes)
    {
        return true;
    }
    if std::env::var_os("DISPLAY").is_some()
        && write_with("xclip", &["-selection", "clipboard", "-t", mime], bytes)
    {
        return true;
    }
    false
}

#[cfg(not(any(windows, target_os = "macos")))]
fn write_with(program: &str, args: &[&str], bytes: &[u8]) -> bool {
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let Some(stdin) = child.stdin.as_mut() else {
        return false;
    };
    use std::io::Write;
    if stdin.write_all(bytes).is_err() {
        return false;
    }
    drop(child.stdin.take());
    child.wait().is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_file_list_carries_each_path_and_ends_with_an_extra_zero() {
        let bytes = hdrop_bytes(&[r"C:\Pictures\A.jpg", r"C:\Pictures\B.jpg"]);
        assert_eq!(&bytes[0..4], &20u32.to_le_bytes());
        assert_eq!(&bytes[16..20], &1i32.to_le_bytes());
        let (pairs, rest) = bytes[20..].as_chunks::<2>();
        assert!(rest.is_empty());
        let wide: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        assert_eq!(*wide.last().unwrap(), 0);
        let mut paths = Vec::new();
        let mut start = 0;
        for (index, unit) in wide.iter().enumerate() {
            if *unit != 0 {
                continue;
            }
            if index == start {
                assert_eq!(index, wide.len() - 1, "the extra zero ends the list");
                break;
            }
            let path: String = wide[start..index]
                .iter()
                .copied()
                .map(|unit| char::from_u32(u32::from(unit)).unwrap())
                .collect();
            paths.push(path);
            start = index + 1;
        }
        assert_eq!(paths, [r"C:\Pictures\A.jpg", r"C:\Pictures\B.jpg"]);
    }

    #[test]
    fn the_drop_effect_is_a_copy_so_a_paste_does_not_move_the_originals() {
        assert_eq!(copy_effect_bytes(), 1u32.to_le_bytes());
    }

    #[test]
    fn a_file_address_encodes_a_space_and_a_list_holds_every_file() {
        assert_eq!(
            file_uri(Path::new("/home/me/My Photos/a.jpg")),
            "file:///home/me/My%20Photos/a.jpg"
        );
        assert_eq!(
            file_uri(Path::new(r"C:\Pictures\a.jpg")),
            "file:///C:/Pictures/a.jpg"
        );
        let list = uri_list(&[Path::new("/home/me/a.jpg"), Path::new("/home/me/b.jpg")]);
        assert_eq!(
            String::from_utf8(list).unwrap(),
            "file:///home/me/a.jpg\r\nfile:///home/me/b.jpg\r\n"
        );
    }

    #[test]
    fn the_mac_script_takes_its_paths_as_arguments_and_offers_no_picture() {
        assert!(MAC_SCRIPT.contains("NSFilenamesPboardType"));
        assert!(MAC_SCRIPT.contains("public.file-url"));
        assert!(MAC_SCRIPT.contains("count === 1"));
        assert!(MAC_SCRIPT.contains("argv"));
        assert!(!MAC_SCRIPT.contains("public.png"));
        assert!(!MAC_SCRIPT.contains("osascript"));
    }

    /// The clipboard on this computer accepts the files.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn this_computer_takes_the_files() {
        let directory =
            std::env::temp_dir().join(format!("lightfolder-clipboard-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let first = directory.join("a.jpg");
        let second = directory.join("b.jpg");
        std::fs::write(&first, b"lightfolder").unwrap();
        std::fs::write(&second, b"lightfolder").unwrap();
        let placed = place(&[first.as_path(), second.as_path()]);
        let _ = std::fs::remove_dir_all(&directory);
        placed.expect("the files were not copied");
    }
}
