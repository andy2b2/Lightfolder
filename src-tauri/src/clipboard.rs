//! Puts a photo or video on the clipboard.
//!
//! A photo is offered as a picture and as the file itself. A video is
//! offered as the file. Each system gets what it can hold: Windows and a
//! Mac can take both at once, and Linux can take one. Nothing here reads
//! the file. The caller has already decided it is on this computer.

use std::path::Path;
use std::process::{Command, Stdio};

/// Why a photo has no picture to offer. A video is not a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureGap {
    /// A picture was made.
    None,
    /// Opening it would take more memory than is safe.
    TooLarge,
    /// It could not be read as a picture.
    Unreadable,
    /// It is a video.
    NotAPicture,
}

/// What landed on the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub image: bool,
    pub file: bool,
}

/// What to put on the clipboard. `png` and `dib` are the same picture.
pub struct Offer<'a> {
    pub png: Option<&'a [u8]>,
    /// The same picture as a Windows bitmap. Other systems use `png`.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub dib: Option<&'a [u8]>,
    pub file: &'a Path,
}

/// The sentence to show after a copy. An error is a sentence too.
pub fn words(gap: PictureGap, placed: Placed) -> Result<String, String> {
    if !placed.image && !placed.file {
        return Err(match gap {
            PictureGap::NotAPicture => {
                "This computer can copy a picture to the clipboard, and this is a video.".to_owned()
            }
            PictureGap::TooLarge => "This picture is too large to put on the clipboard.".to_owned(),
            PictureGap::Unreadable | PictureGap::None => {
                "The picture could not be copied.".to_owned()
            }
        });
    }
    if placed.image && placed.file {
        return Ok("Copied.".to_owned());
    }
    if placed.image {
        return Ok("Copied the picture.".to_owned());
    }
    Ok(match gap {
        PictureGap::TooLarge => {
            "Copied the file. The picture is too large to put on the clipboard.".to_owned()
        }
        PictureGap::Unreadable => "Copied the file. The picture could not be read.".to_owned(),
        PictureGap::NotAPicture | PictureGap::None => "Copied the file.".to_owned(),
    })
}

/// Puts `offer` on the clipboard. Fails, with a sentence, when the
/// clipboard cannot be opened at all. A clipboard that took nothing still
/// returns, so the caller can say why.
pub fn place(offer: &Offer<'_>) -> Result<Placed, String> {
    #[cfg(windows)]
    {
        place_windows(offer)
    }
    #[cfg(target_os = "macos")]
    {
        place_mac(offer)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        place_linux(offer)
    }
}

/// The file list Windows puts on the clipboard: a 20-byte header, then
/// the path in its wide characters, then two zero characters.
#[cfg(any(windows, test))]
fn hdrop_bytes(path: &str) -> Vec<u8> {
    let mut wide: Vec<u16> = path.encode_utf16().collect();
    wide.push(0);
    wide.push(0);
    let mut bytes = Vec::with_capacity(20 + wide.len() * 2);
    bytes.extend_from_slice(&20u32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&1i32.to_le_bytes());
    for unit in wide {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

/// `file:///…`, with anything that is not a plain part of a path encoded.
/// Linux asks for a file this way.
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
fn place_windows(offer: &Offer<'_>) -> Result<Placed, String> {
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{GlobalFree, HANDLE};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };

    /// A bitmap. Paint pastes this.
    const CF_DIB: u32 = 8;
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
            "The picture could not be copied. Another program is using the clipboard.".to_owned(),
        );
    }
    let _close = Close;
    if unsafe { EmptyClipboard() } == 0 {
        return Err("The picture could not be copied.".to_owned());
    }

    let mut placed = Placed {
        image: false,
        file: false,
    };
    if let Some(dib) = offer.dib {
        placed.image = give(CF_DIB, dib) || placed.image;
    }
    if let Some(png) = offer.png {
        let format = {
            static FORMAT: OnceLock<u32> = OnceLock::new();
            *FORMAT.get_or_init(|| {
                let name: Vec<u16> = "PNG".encode_utf16().chain(std::iter::once(0)).collect();
                unsafe { RegisterClipboardFormatW(name.as_ptr()) }
            })
        };
        if format != 0 {
            placed.image = give(format, png) || placed.image;
        }
    }
    let path = crate::reveal::path_to_show(offer.file);
    placed.file = give(CF_HDROP, &hdrop_bytes(&path));
    Ok(placed)
}

#[cfg(target_os = "macos")]
fn place_mac(offer: &Offer<'_>) -> Result<Placed, String> {
    let png_file = match offer.png {
        Some(png) => Some(write_temp_png(png)?),
        None => None,
    };
    let png_path = png_file
        .as_ref()
        .map(|file| file.0.to_string_lossy().into_owned())
        .unwrap_or_default();
    let file_path = offer.file.to_string_lossy().into_owned();
    let output = Command::new("/usr/bin/osascript")
        .arg("-l")
        .arg("JavaScript")
        .arg("-")
        .arg(&png_path)
        .arg(&file_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            if let Some(stdin) = child.stdin.as_mut() {
                stdin.write_all(MAC_SCRIPT.as_bytes())?;
            }
            child.wait_with_output()
        });
    drop(png_file);
    let output = output.map_err(|_| "The picture could not be copied.".to_owned())?;
    if !output.status.success() {
        return Err("The picture could not be copied.".to_owned());
    }
    let said = String::from_utf8_lossy(&output.stdout);
    Ok(Placed {
        image: said.contains("image"),
        file: said.contains("file"),
    })
}

/// Removed when dropped, so a picture written for the pasteboard does not
/// stay in the temporary folder.
#[cfg(target_os = "macos")]
struct TempPng(std::path::PathBuf);

#[cfg(target_os = "macos")]
impl Drop for TempPng {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(target_os = "macos")]
fn write_temp_png(png: &[u8]) -> Result<TempPng, String> {
    let name = format!(
        "lightfolder-copy-{}-{}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    );
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, png).map_err(|_| "The picture could not be copied.".to_owned())?;
    Ok(TempPng(path))
}

/// Paths arrive as arguments, never written into the script.
#[cfg(any(target_os = "macos", test))]
const MAC_SCRIPT: &str = r#"function run(argv) {
  ObjC.import("AppKit");
  var pngPath = argv[0] || "";
  var filePath = argv[1] || "";
  var pasteboard = $.NSPasteboard.generalPasteboard;
  var types = $.NSMutableArray.array;
  if (pngPath.length > 0) types.addObject("public.png");
  if (filePath.length > 0) {
    types.addObject("public.file-url");
    types.addObject("NSFilenamesPboardType");
  }
  if (types.count === 0) return "no";
  pasteboard.clearContents;
  pasteboard.declareTypesOwner(types, null);
  var image = false;
  var file = false;
  if (pngPath.length > 0) {
    var data = $.NSData.dataWithContentsOfFile($(pngPath));
    if (data && pasteboard.setDataForType(data, $("public.png"))) image = true;
  }
  if (filePath.length > 0) {
    var url = $.NSURL.fileURLWithPath($(filePath));
    if (pasteboard.setStringForType(url.absoluteString, $("public.file-url"))) file = true;
    pasteboard.setPropertyListForType($.NSArray.arrayWithObject($(filePath)), $("NSFilenamesPboardType"));
  }
  if (image && file) return "image file";
  if (image) return "image";
  if (file) return "file";
  return "no";
}
"#;

#[cfg(not(any(windows, target_os = "macos")))]
fn place_linux(offer: &Offer<'_>) -> Result<Placed, String> {
    let mut placed = Placed {
        image: false,
        file: false,
    };
    // One write replaces whatever was there, so a picture is put when we
    // have one, and the file is put only when there is no picture.
    if let Some(png) = offer.png {
        placed.image = write_one("image/png", png);
    }
    if !placed.image {
        let mut list = file_uri(offer.file).into_bytes();
        list.extend_from_slice(b"\r\n");
        placed.file = write_one("text/uri-list", &list);
    }
    Ok(placed)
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
    fn the_sentence_names_what_landed() {
        assert_eq!(
            words(
                PictureGap::None,
                Placed {
                    image: true,
                    file: true
                }
            )
            .unwrap(),
            "Copied."
        );
        assert_eq!(
            words(
                PictureGap::None,
                Placed {
                    image: true,
                    file: false
                }
            )
            .unwrap(),
            "Copied the picture."
        );
        assert_eq!(
            words(
                PictureGap::NotAPicture,
                Placed {
                    image: false,
                    file: true
                }
            )
            .unwrap(),
            "Copied the file."
        );
        assert_eq!(
            words(
                PictureGap::TooLarge,
                Placed {
                    image: false,
                    file: true
                }
            )
            .unwrap(),
            "Copied the file. The picture is too large to put on the clipboard."
        );
        assert!(
            words(
                PictureGap::NotAPicture,
                Placed {
                    image: false,
                    file: false
                }
            )
            .is_err()
        );
        assert!(
            words(
                PictureGap::TooLarge,
                Placed {
                    image: false,
                    file: false
                }
            )
            .is_err()
        );
        assert!(
            words(
                PictureGap::Unreadable,
                Placed {
                    image: false,
                    file: false
                }
            )
            .is_err()
        );
    }

    #[test]
    fn a_file_list_carries_the_path_and_ends_with_two_zeros() {
        let bytes = hdrop_bytes(r"C:\Pictures\A.jpg");
        assert_eq!(&bytes[0..4], &20u32.to_le_bytes());
        assert_eq!(&bytes[16..20], &1i32.to_le_bytes());
        let (pairs, _) = bytes[20..].as_chunks::<2>();
        let wide: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        assert_eq!(wide[wide.len() - 2], 0);
        assert_eq!(wide[wide.len() - 1], 0);
        let path: String = wide[..wide.len() - 2]
            .iter()
            .copied()
            .map(|unit| char::from_u32(u32::from(unit)).unwrap())
            .collect();
        assert_eq!(path, r"C:\Pictures\A.jpg");
    }

    #[test]
    fn a_file_address_encodes_a_space() {
        assert_eq!(
            file_uri(Path::new("/home/me/My Photos/a.jpg")),
            "file:///home/me/My%20Photos/a.jpg"
        );
        assert_eq!(
            file_uri(Path::new(r"C:\Pictures\a.jpg")),
            "file:///C:/Pictures/a.jpg"
        );
    }

    #[test]
    fn the_mac_script_takes_its_paths_as_arguments() {
        assert!(MAC_SCRIPT.contains("public.png"));
        assert!(MAC_SCRIPT.contains("public.file-url"));
        assert!(MAC_SCRIPT.contains("argv"));
        assert!(!MAC_SCRIPT.contains("osascript"));
    }

    /// One red pixel. Enough to prove a picture reached the clipboard.
    #[cfg(any(windows, target_os = "macos"))]
    const ONE_PIXEL_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240,
        31, 0, 5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    /// The clipboard on this computer accepts a picture and a file together.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn this_computer_takes_a_picture_and_a_file() {
        let file =
            std::env::temp_dir().join(format!("lightfolder-clipboard-test-{}", std::process::id()));
        std::fs::write(&file, b"lightfolder").unwrap();
        #[cfg(windows)]
        let dib = {
            let mut dib = vec![0u8; 44];
            dib[0..4].copy_from_slice(&40u32.to_le_bytes());
            dib[4..8].copy_from_slice(&1i32.to_le_bytes());
            dib[8..12].copy_from_slice(&1i32.to_le_bytes());
            dib[12..14].copy_from_slice(&1u16.to_le_bytes());
            dib[14..16].copy_from_slice(&32u16.to_le_bytes());
            dib[40..44].copy_from_slice(&[0, 0, 255, 255]);
            dib
        };
        let placed = place(&Offer {
            png: Some(ONE_PIXEL_PNG),
            #[cfg(windows)]
            dib: Some(&dib),
            #[cfg(not(windows))]
            dib: None,
            file: &file,
        });
        let _ = std::fs::remove_file(&file);
        let placed = placed.unwrap();
        assert!(placed.image, "the picture was not copied");
        assert!(placed.file, "the file was not copied");
    }
}
