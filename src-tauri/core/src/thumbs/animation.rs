//! Telling a moving picture from a still one: an animated GIF, an animated
//! WebP, or an animated PNG.
//!
//! The grid plays such a picture in its tile, from the file itself, while
//! the tile is on screen. Only pictures small enough to play cheaply are
//! played; a larger one keeps its still thumbnail, as do all the others.
//! Nothing is opened out here: a few bytes at the start of the file say
//! what it is, and for a GIF its parts are stepped over until a second
//! picture is met.

use std::io::{self, BufRead, Read, Seek, SeekFrom};

/// A file larger than this is not played.
pub const MOST_BYTES: u64 = 4 * 1024 * 1024;
/// A picture with more pixels than this is not played: 800 by 800.
pub const MOST_PIXELS: u64 = 800 * 800;

/// The kinds of file that can hold a moving picture, by the ending of
/// their names.
pub fn may_be_animated(file_name: &str) -> bool {
    file_name.rsplit_once('.').is_some_and(|(_, ending)| {
        ["gif", "webp", "png", "apng"]
            .iter()
            .any(|kind| ending.eq_ignore_ascii_case(kind))
    })
}

/// What the web engine is told a file is, going by how it starts. `None`
/// for anything that is not a GIF, a WebP or a PNG.
pub fn content_type(start: &[u8]) -> Option<&'static str> {
    if start.starts_with(b"GIF87a") || start.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if start.len() >= 12 && start.starts_with(b"RIFF") && &start[8..12] == b"WEBP" {
        Some("image/webp")
    } else if start.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else {
        None
    }
}

/// Whether the file holds a moving picture that is small enough to play:
/// more than one picture, no more than `MOST_BYTES` long and
/// `MOST_PIXELS` in size. A file that cannot be made sense of is not one.
pub fn plays_cheaply(file: &mut (impl BufRead + Seek), file_bytes: u64) -> io::Result<bool> {
    if file_bytes > MOST_BYTES {
        return Ok(false);
    }
    file.rewind()?;
    let mut start = [0u8; 32];
    let read = read_as_much(file, &mut start)?;
    let start = &start[..read];
    let found = match content_type(start) {
        Some("image/gif") => gif(file, start),
        Some("image/webp") => Ok(webp(start)),
        Some("image/png") => png(file, start),
        _ => Ok(None),
    };
    match found {
        Ok(Some((width, height))) => Ok(u64::from(width) * u64::from(height) <= MOST_PIXELS),
        Ok(None) => Ok(false),
        // The file ends where more was expected: damaged, not unreadable.
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

fn read_as_much(file: &mut impl Read, into: &mut [u8]) -> io::Result<usize> {
    let mut read = 0;
    while read < into.len() {
        match file.read(&mut into[read..])? {
            0 => break,
            more => read += more,
        }
    }
    Ok(read)
}

fn byte(file: &mut impl Read) -> io::Result<u8> {
    let mut one = [0u8; 1];
    file.read_exact(&mut one)?;
    Ok(one[0])
}

fn skip(file: &mut (impl BufRead + Seek), bytes: i64) -> io::Result<()> {
    file.seek(SeekFrom::Current(bytes)).map(drop)
}

/// The size of a GIF with at least two pictures in it.
fn gif(file: &mut (impl BufRead + Seek), start: &[u8]) -> io::Result<Option<(u32, u32)>> {
    if start.len() < 13 {
        return Ok(None);
    }
    let width = u32::from(u16::from_le_bytes([start[6], start[7]]));
    let height = u32::from(u16::from_le_bytes([start[8], start[9]]));
    let colours = |flags: u8| -> i64 {
        if flags & 0x80 != 0 {
            3 * (1 << ((flags & 0x07) + 1))
        } else {
            0
        }
    };
    file.seek(SeekFrom::Start(13))?;
    skip(file, colours(start[10]))?;

    // A part made of pieces, each led by its length, ended by a zero.
    fn skip_pieces(file: &mut (impl BufRead + Seek)) -> io::Result<()> {
        loop {
            match byte(file)? {
                0 => return Ok(()),
                length => skip(file, i64::from(length))?,
            }
        }
    }

    let mut pictures = 0;
    loop {
        match byte(file)? {
            // A picture: where it goes, its own colours, then its pixels.
            0x2C => {
                pictures += 1;
                if pictures == 2 {
                    return Ok(Some((width, height)));
                }
                let mut placing = [0u8; 9];
                file.read_exact(&mut placing)?;
                skip(file, colours(placing[8]))?;
                byte(file)?;
                skip_pieces(file)?;
            }
            // Notes for the program showing it: timings, comments.
            0x21 => {
                byte(file)?;
                skip_pieces(file)?;
            }
            // The end, or something that is not a GIF.
            _ => return Ok(None),
        }
    }
}

/// The size of a WebP that says it is animated.
fn webp(start: &[u8]) -> Option<(u32, u32)> {
    // "RIFF", length, "WEBP", "VP8X", length, flags, three unused bytes,
    // then width and height, each less one, in three bytes.
    if start.len() < 30 || &start[12..16] != b"VP8X" || start[20] & 0x02 == 0 {
        return None;
    }
    let three = |at: usize| u32::from_le_bytes([start[at], start[at + 1], start[at + 2], 0]) + 1;
    Some((three(24), three(27)))
}

/// The size of a PNG that says, before its picture, that it is animated
/// and has more than one picture.
fn png(file: &mut (impl BufRead + Seek), start: &[u8]) -> io::Result<Option<(u32, u32)>> {
    // The signature, then the first part: length, "IHDR", width, height.
    if start.len() < 24 || &start[12..16] != b"IHDR" {
        return Ok(None);
    }
    let number = |bytes: &[u8]| u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let (width, height) = (number(&start[16..20]), number(&start[20..24]));
    // Past the first part: its 13 bytes and the 4 that check them.
    file.seek(SeekFrom::Start(8 + 8 + 13 + 4))?;
    loop {
        let mut head = [0u8; 8];
        file.read_exact(&mut head)?;
        let length = number(&head[..4]);
        match &head[4..] {
            b"acTL" => {
                let mut pictures = [0u8; 4];
                file.read_exact(&mut pictures)?;
                return Ok((number(&pictures) > 1).then_some((width, height)));
            }
            // The picture itself, or the end: no word of animation came.
            b"IDAT" | b"IEND" => return Ok(None),
            _ => skip(file, i64::from(length) + 4)?,
        }
    }
}

/// Moving pictures for tests to use.
#[cfg(test)]
pub(crate) mod testing {
    use std::io::Cursor;

    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame, ImageFormat, Rgba, RgbaImage};

    pub(crate) fn gif_of(width: u32, height: u32, pictures: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            for index in 0..pictures {
                let shade = (index * 60 % 256) as u8;
                let picture = RgbaImage::from_pixel(width, height, Rgba([shade, 40, 200, 255]));
                encoder
                    .encode_frame(Frame::from_parts(
                        picture,
                        0,
                        0,
                        Delay::from_numer_denom_ms(100, 1),
                    ))
                    .unwrap();
            }
        }
        bytes
    }

    /// A PNG with the note that says it holds `pictures` pictures.
    pub(crate) fn png_saying_it_is_animated(pictures: u32) -> Vec<u8> {
        let mut still = Cursor::new(Vec::new());
        RgbaImage::from_pixel(40, 30, Rgba([10, 200, 10, 255]))
            .write_to(&mut still, ImageFormat::Png)
            .unwrap();
        let still = still.into_inner();
        // The note goes straight after the first part, which ends at 33.
        let mut out = still[..33].to_vec();
        out.extend_from_slice(&8u32.to_be_bytes());
        out.extend_from_slice(b"acTL");
        out.extend_from_slice(&pictures.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes()); // plays for ever
        out.extend_from_slice(&[0; 4]); // the check, which is not looked at
        out.extend_from_slice(&still[33..]);
        out
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::{ImageFormat, Rgba, RgbaImage};

    use super::testing::{gif_of, png_saying_it_is_animated};
    use super::*;

    /// The start of a WebP, as far as is looked at.
    fn webp_start(animated: bool, width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&1000u32.to_le_bytes());
        out.extend_from_slice(b"WEBPVP8X");
        out.extend_from_slice(&10u32.to_le_bytes());
        out.push(if animated { 0x02 } else { 0x00 });
        out.extend_from_slice(&[0; 3]);
        out.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
        out.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
        out.extend_from_slice(&[0; 64]);
        out
    }

    fn plays(contents: &[u8]) -> bool {
        plays_cheaply(&mut Cursor::new(contents), contents.len() as u64).unwrap()
    }

    #[test]
    fn a_gif_with_several_pictures_plays_and_one_with_a_single_picture_does_not() {
        assert!(plays(&gif_of(120, 90, 3)));
        assert!(plays(&gif_of(120, 90, 2)));
        assert!(!plays(&gif_of(120, 90, 1)));
    }

    #[test]
    fn an_animated_webp_and_an_animated_png_play_and_still_ones_do_not() {
        assert!(plays(&webp_start(true, 400, 300)));
        assert!(!plays(&webp_start(false, 400, 300)));

        assert!(plays(&png_saying_it_is_animated(12)));
        assert!(!plays(&png_saying_it_is_animated(1)));
        let mut still = Cursor::new(Vec::new());
        RgbaImage::from_pixel(40, 30, Rgba([10, 200, 10, 255]))
            .write_to(&mut still, ImageFormat::Png)
            .unwrap();
        assert!(!plays(&still.into_inner()));
    }

    #[test]
    fn a_moving_picture_too_large_to_play_cheaply_does_not_play() {
        // More pixels than are played.
        assert!(plays(&gif_of(800, 800, 2)));
        assert!(!plays(&gif_of(801, 800, 2)));
        assert!(!plays(&webp_start(true, 2000, 1500)));

        // A longer file than is played, whatever is in it.
        let gif = gif_of(120, 90, 3);
        assert!(!plays_cheaply(&mut Cursor::new(&gif), MOST_BYTES + 1).unwrap());
    }

    #[test]
    fn other_files_and_damaged_ones_do_not_play() {
        let gif = gif_of(120, 90, 3);
        for contents in [
            b"".as_slice(),
            b"GIF89a",
            b"this is not a picture at all, whatever its name says",
            &gif[..gif.len() / 3],
            &[0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F'],
        ] {
            assert!(!plays(contents), "{contents:?}");
        }
    }

    #[test]
    fn files_are_told_apart_by_how_they_start_and_by_their_names() {
        assert_eq!(content_type(&gif_of(4, 4, 1)), Some("image/gif"));
        assert_eq!(content_type(&webp_start(true, 4, 4)), Some("image/webp"));
        assert_eq!(
            content_type(&png_saying_it_is_animated(2)),
            Some("image/png")
        );
        assert_eq!(content_type(b"<html>"), None);

        for name in ["a.gif", "a.GIF", "a.webp", "a.png", "a.apng"] {
            assert!(may_be_animated(name), "{name}");
        }
        for name in ["a.jpg", "a.mp4", "gif", "a.tiff"] {
            assert!(!may_be_animated(name), "{name}");
        }
    }
}
