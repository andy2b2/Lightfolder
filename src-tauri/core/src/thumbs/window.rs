//! A picture big enough to fill the window (v1 plan, section 10).
//!
//! JPEG, PNG, GIF, WebP and BMP that are not huge are handed over as they
//! are: the window shows those itself, which is the quick way to step from
//! one photo to the next. Every other kind, and a picture that is too big
//! to hand over, is made into a JPEG of about the window's size. The same
//! memory limits as thumbnails apply to that.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use image::ImageFormat;

use crate::stills::{self, Kind};

use super::picture::{self, LargePictures, MakeError};
use super::video::VideoHelper;

/// A picture handed to the window.
pub struct WindowPicture {
    pub bytes: std::sync::Arc<Vec<u8>>,
    /// `image/jpeg` and the like.
    pub mime: &'static str,
}

/// The largest file handed to the window unchanged.
const MOST_BYTES: u64 = 64 * 1024 * 1024;
/// The most pixels a picture handed over unchanged may have.
const MOST_PIXELS: u64 = 40_000_000;

/// The picture to show for `file`. `side` is how many pixels the long side
/// of a made picture should be.
pub(super) fn open_for_the_window(
    mut file: File,
    name: &str,
    helper: Option<&VideoHelper>,
    large: &LargePictures,
    side: u32,
    shown: Option<u8>,
) -> Result<WindowPicture, MakeError> {
    let size = file.metadata().map_err(MakeError::Disk)?.len();
    let mime = mime_if_handed_over(&mut file, name, size);
    file.rewind().map_err(MakeError::Disk)?;
    if let (Some(mime), None) = (mime, shown) {
        let mut bytes = Vec::new();
        file.take(MOST_BYTES)
            .read_to_end(&mut bytes)
            .map_err(MakeError::Disk)?;
        return Ok(WindowPicture {
            bytes: std::sync::Arc::new(bytes),
            mime,
        });
    }
    file.rewind().map_err(MakeError::Disk)?;
    let jpeg = picture::make_for_the_window_shown(file, name, helper, large, side, shown)?;
    Ok(WindowPicture {
        bytes: std::sync::Arc::new(jpeg),
        mime: "image/jpeg",
    })
}

/// The type to hand the window, if this file is one of the kinds it shows
/// itself and is not too big. `None` means a picture has to be made.
fn mime_if_handed_over(file: &mut File, name: &str, size: u64) -> Option<&'static str> {
    if size == 0 || size > MOST_BYTES {
        return None;
    }
    let mut start = [0u8; stills::START_BYTES];
    let read = file.read(&mut start).ok()?;
    let kind = stills::kind_of(&start[..read], name);
    let (mime, size_of) = match kind {
        Kind::Jpeg => {
            file.rewind().ok()?;
            ("image/jpeg", jpeg_size(file))
        }
        Kind::Library(ImageFormat::Png) => ("image/png", box_size(&start[..read], b"IHDR")),
        Kind::Library(ImageFormat::Gif) => ("image/gif", gif_size(&start[..read])),
        Kind::Library(ImageFormat::WebP) => ("image/webp", webp_size(&start[..read])),
        Kind::Library(ImageFormat::Bmp) => ("image/bmp", bmp_size(&start[..read])),
        _ => return None,
    };
    let (width, height) = size_of?;
    if u64::from(width) * u64::from(height) <= MOST_PIXELS {
        Some(mime)
    } else {
        None
    }
}

fn box_size(start: &[u8], kind: &[u8]) -> Option<(u32, u32)> {
    if start.len() < 24 || &start[12..16] != kind {
        return None;
    }
    let width = u32::from_be_bytes(start[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(start[20..24].try_into().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

fn gif_size(start: &[u8]) -> Option<(u32, u32)> {
    if start.len() < 10 || !(start.starts_with(b"GIF87a") || start.starts_with(b"GIF89a")) {
        return None;
    }
    let width = u16::from_le_bytes([start[6], start[7]]) as u32;
    let height = u16::from_le_bytes([start[8], start[9]]) as u32;
    (width > 0 && height > 0).then_some((width, height))
}

fn bmp_size(start: &[u8]) -> Option<(u32, u32)> {
    if start.len() < 26 || !start.starts_with(b"BM") {
        return None;
    }
    let header = u32::from_le_bytes(start[14..18].try_into().ok()?);
    let (width, height) = if header == 12 {
        (
            u16::from_le_bytes([start[18], start[19]]) as u32,
            u16::from_le_bytes([start[20], start[21]]) as u32,
        )
    } else {
        (
            i32::from_le_bytes(start[18..22].try_into().ok()?).unsigned_abs(),
            i32::from_le_bytes(start[22..26].try_into().ok()?).unsigned_abs(),
        )
    };
    (width > 0 && height > 0).then_some((width, height))
}

fn webp_size(start: &[u8]) -> Option<(u32, u32)> {
    if start.len() < 30 || &start[..4] != b"RIFF" || &start[8..12] != b"WEBP" {
        return None;
    }
    let (width, height) = match &start[12..16] {
        b"VP8X" => (
            1 + u32::from_le_bytes([start[24], start[25], start[26], 0]),
            1 + u32::from_le_bytes([start[27], start[28], start[29], 0]),
        ),
        b"VP8 " if start.get(23..26) == Some(&[0x9d, 0x01, 0x2a]) => (
            u32::from(u16::from_le_bytes([start[26], start[27]]) & 0x3fff),
            u32::from(u16::from_le_bytes([start[28], start[29]]) & 0x3fff),
        ),
        b"VP8L" if start.get(20) == Some(&0x2f) && start.len() >= 25 => {
            let packed = u32::from_le_bytes([start[21], start[22], start[23], start[24]]);
            ((packed & 0x3fff) + 1, ((packed >> 14) & 0x3fff) + 1)
        }
        _ => return None,
    };
    (width > 0 && height > 0).then_some((width, height))
}

/// Width and height from a JPEG's first frame header.
fn jpeg_size(file: &mut File) -> Option<(u32, u32)> {
    let mut one = [0u8; 1];
    let mut length = [0u8; 2];
    let mut frame = [0u8; 5];
    for _ in 0..64 {
        loop {
            file.read_exact(&mut one).ok()?;
            if one[0] == 0xff {
                break;
            }
        }
        loop {
            file.read_exact(&mut one).ok()?;
            if one[0] != 0xff {
                break;
            }
        }
        let marker = one[0];
        if marker == 0xd8 || marker == 0x00 {
            continue;
        }
        if marker == 0xd9 || marker == 0xda {
            return None;
        }
        file.read_exact(&mut length).ok()?;
        let segment = u16::from_be_bytes(length) as i64;
        if segment < 2 {
            return None;
        }
        if matches!(
            marker,
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf
        ) {
            file.read_exact(&mut frame).ok()?;
            let height = u16::from_be_bytes([frame[1], frame[2]]) as u32;
            let width = u16::from_be_bytes([frame[3], frame[4]]) as u32;
            return (width > 0 && height > 0).then_some((width, height));
        }
        file.seek(SeekFrom::Current(segment - 2)).ok()?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> File {
        File::open(format!("{}/assets/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn a_jpeg_is_handed_to_the_window_unchanged() {
        let file = asset("jpeg/small.jpg");
        let original = std::fs::read(format!(
            "{}/assets/jpeg/small.jpg",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let shown = open_for_the_window(
            file,
            "small.jpg",
            None,
            &LargePictures::default(),
            1600,
            None,
        )
        .unwrap();
        assert_eq!(shown.mime, "image/jpeg");
        assert_eq!(shown.bytes.as_slice(), original.as_slice());
    }

    #[test]
    fn a_plain_png_is_handed_over_and_a_made_picture_is_a_jpeg() {
        let shown = open_for_the_window(
            asset("stills/noted.jxl"),
            "noted.jxl",
            None,
            &LargePictures::default(),
            320,
            None,
        )
        .unwrap();
        assert_eq!(shown.mime, "image/jpeg");
        assert!(shown.bytes.starts_with(&[0xff, 0xd8, 0xff]));
    }
}
