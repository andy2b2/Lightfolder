//! Telling one kind of still picture from another, and reading what the
//! less common kinds say about themselves (v1 plan, section 8).
//!
//! A file's kind is told from its contents. Its name is only asked where
//! the contents cannot say: a camera RAW file and a TIFF open with the
//! same bytes, and a TGA file has no mark at all.

pub(crate) mod heif;
pub(crate) mod psd;
pub(crate) mod raw;

use std::io::{Read, Seek, SeekFrom};

use image::ImageFormat;

use crate::media;

/// How much of a file's start `kind_of` wants to see.
pub(crate) const START_BYTES: usize = 64;

/// The kinds of still picture, by how they are opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Jpeg,
    /// Opened by the picture library the core is built with.
    Library(ImageFormat),
    /// An iPhone photo (HEIC), a camera's HEIF, or AVIF: opened by the
    /// helper program.
    Heif,
    JpegXl,
    /// Photoshop's own file.
    Photoshop,
    /// A camera RAW file: the picture the camera stored inside is shown.
    Raw,
    /// A PDF. The first page is drawn.
    Pdf,
    /// An SVG drawing.
    Svg,
    /// Anything else. The helper program knows many more kinds of
    /// picture than are named here, and is asked.
    Other,
}

/// Says what kind of picture a file is, from its first bytes and its
/// name.
pub(crate) fn kind_of(start: &[u8], name: &str) -> Kind {
    if start.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Kind::Jpeg;
    }
    if start.starts_with(&[0xFF, 0x0A])
        || start.starts_with(&[
            0, 0, 0, 0x0C, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A,
        ])
    {
        return Kind::JpegXl;
    }
    if start.starts_with(b"8BPS") {
        return Kind::Photoshop;
    }
    let raw_by_name = media::is_camera_raw(name);
    if start.get(4..8) == Some(b"ftyp") {
        return if start.get(8..12) == Some(b"crx ") {
            Kind::Raw
        } else if heif::is_heif(start) {
            Kind::Heif
        } else {
            Kind::Other
        };
    }
    let raw_by_contents = start.starts_with(b"FUJIFILMCCD-RAW")
        || start.starts_with(b"FOVb")
        || start.starts_with(b"\0MRM")
        || start.get(6..14) == Some(b"HEAPCCDR")
        // Olympus, and Panasonic and Leica: TIFF under another name.
        || matches!(start.get(..4), Some(b"IIRO" | b"IIRS" | b"MMOR" | b"IIU\0"));
    if raw_by_contents {
        return Kind::Raw;
    }
    // A drawing is recognised from its opening, and from its name when
    // the opening is a long note that pushes the real start past the
    // bytes looked at here.
    if is_pdf_start(start) {
        return Kind::Pdf;
    }
    if is_svg_start(start) {
        return Kind::Svg;
    }
    match image::guess_format(start) {
        // Most RAW files open with the same bytes as a TIFF.
        Ok(ImageFormat::Tiff) if raw_by_name => Kind::Raw,
        Ok(format) if format.reading_enabled() => Kind::Library(format),
        _ if raw_by_name => Kind::Raw,
        // A TGA file has nothing to be known by but its name.
        _ if media::is_targa(name) => Kind::Library(ImageFormat::Tga),
        _ if media::is_pdf(name) => Kind::Pdf,
        _ if media::is_svg(name) => Kind::Svg,
        _ => Kind::Other,
    }
}

/// Whether these opening bytes are a PDF. The marker is usually the first
/// bytes, and is allowed a little way in.
fn is_pdf_start(start: &[u8]) -> bool {
    start.windows(5).any(|window| window == b"%PDF-")
}

/// Whether these opening bytes are an SVG drawing: an `<svg` tag, or a
/// doctype that names one, after a byte-order mark and any space.
fn is_svg_start(start: &[u8]) -> bool {
    let start = start.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(start);
    let Ok(text) = std::str::from_utf8(start) else {
        return false;
    };
    let trimmed = text.trim_start();
    let head = |prefix: &[u8]| {
        trimmed.len() >= prefix.len()
            && trimmed.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix)
    };
    head(b"<svg") || head(b"<!DOCTYPE svg")
}

/// A picture's size as its file gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Size {
    /// Width and height as stored, before any turning.
    pub width: u32,
    pub height: u32,
    /// Which way up the picture is to be shown, 1 to 8 as cameras write
    /// it, where the same lines of the file say so.
    pub turned: Option<u8>,
}

/// The name and contents of the box that starts at `at` in a file laid
/// out as a row of named boxes, as JPEG XL and JPEG 2000 files are:
/// the name, where the contents start, and where the box ends.
fn box_at<R: Read + Seek>(file: &mut R, at: u64, end: u64) -> Option<([u8; 4], u64, u64)> {
    let mut head = [0u8; 16];
    file.seek(SeekFrom::Start(at)).ok()?;
    file.read_exact(&mut head[..8]).ok()?;
    let name = [head[4], head[5], head[6], head[7]];
    let (contents, length) = match u32::from_be_bytes([head[0], head[1], head[2], head[3]]) {
        // To the end of the file.
        0 => (at + 8, end.checked_sub(at)?),
        1 => {
            file.read_exact(&mut head[8..]).ok()?;
            let length = u64::from_be_bytes(head[8..].try_into().ok()?);
            (at + 16, length)
        }
        length => (at + 8, u64::from(length)),
    };
    let box_end = at.checked_add(length)?;
    (box_end >= contents && box_end <= end).then_some((name, contents, box_end))
}

/// Finds the first box named one of `names` among those from `at` to
/// `end`.
fn find_box<R: Read + Seek>(
    file: &mut R,
    mut at: u64,
    end: u64,
    names: &[&[u8; 4]],
) -> Option<([u8; 4], u64, u64)> {
    // A file has a handful of boxes. One with thousands is not in order.
    for _ in 0..1000 {
        let (name, contents, box_end) = box_at(file, at, end)?;
        if names.contains(&&name) {
            return Some((name, contents, box_end));
        }
        at = box_end;
    }
    None
}

/// The size of a JPEG XL picture, `length` bytes long, and which way up
/// it is to be shown: both are in its first dozen bytes.
pub(crate) fn jpeg_xl_size<R: Read + Seek>(file: &mut R, length: u64) -> Option<Size> {
    let mut start = [0u8; 2];
    file.seek(SeekFrom::Start(0)).ok()?;
    file.read_exact(&mut start).ok()?;
    let picture_starts = if start == [0xFF, 0x0A] {
        0
    } else {
        // Wrapped in boxes. The picture is in the one named "jxlc", or
        // in several named "jxlp", each of which starts with its number.
        let (name, contents, _) = find_box(file, 0, length, &[b"jxlc", b"jxlp"])?;
        if &name == b"jxlp" {
            contents + 4
        } else {
            contents
        }
    };
    let mut bytes = [0u8; 16];
    file.seek(SeekFrom::Start(picture_starts)).ok()?;
    file.read_exact(&mut bytes).ok()?;
    if bytes[..2] != [0xFF, 0x0A] {
        return None;
    }

    // Numbers here are packed bit by bit, lowest first.
    let mut at = 16;
    let mut bits = |count: u32| {
        let mut value = 0u32;
        for bit in 0..count {
            let byte = bytes.get(at / 8).copied().unwrap_or(0);
            value |= u32::from(byte >> (at % 8) & 1) << bit;
            at += 1;
        }
        value
    };
    let side = |bits: &mut dyn FnMut(u32) -> u32| {
        let long = [9, 13, 18, 30][bits(2) as usize];
        bits(long) + 1
    };
    let small = bits(1) == 1;
    let height = if small {
        (bits(5) + 1) * 8
    } else {
        side(&mut bits)
    };
    let width = match bits(3) {
        0 if small => (bits(5) + 1) * 8,
        0 => side(&mut bits),
        // The width as a common shape of picture, worked out from the
        // height.
        shape => {
            let (across, down) =
                [(1, 1), (12, 10), (4, 3), (3, 2), (16, 9), (5, 4), (2, 1)][shape as usize - 1];
            u32::try_from(u64::from(height) * across / down).ok()?
        }
    };
    let everything_usual = bits(1) == 1;
    let turned = (!everything_usual && bits(1) == 1).then(|| bits(3) as u8 + 1);
    Some(Size {
        width,
        height,
        turned,
    })
}

/// Where the camera's notes start in a JPEG XL file, `length` bytes
/// long, if it carries any. They sit in a box of their own beside the
/// picture, behind four bytes saying how far in they begin. (Notes that
/// were packed to save space are in a box of another name and are not
/// looked for.)
pub(crate) fn jpeg_xl_notes_place<R: Read + Seek>(file: &mut R, length: u64) -> Option<u64> {
    let (_, contents, end) = find_box(file, 0, length, &[b"Exif"])?;
    let mut skip = [0u8; 4];
    file.seek(SeekFrom::Start(contents)).ok()?;
    file.read_exact(&mut skip).ok()?;
    let place = contents
        .checked_add(4)?
        .checked_add(u64::from(u32::from_be_bytes(skip)))?;
    (place < end).then_some(place)
}

/// An icon file holds the same picture at several sizes. This gives the
/// largest of them, if it is stored as a PNG, as large icons are. (The
/// picture library opens such a PNG only if it has a see-through layer,
/// which programs other than Windows's own do not always write.)
pub(crate) fn png_in_icon<R: Read + Seek>(file: &mut R) -> Option<Vec<u8>> {
    // Far more than the largest icon, 256 pixels square, can take.
    const MOST: u32 = 4 * 1024 * 1024;

    let mut heading = [0u8; 6];
    file.seek(SeekFrom::Start(0)).ok()?;
    file.read_exact(&mut heading).ok()?;
    if heading[..4] != [0, 0, 1, 0] {
        return None;
    }
    let count = u16::from_le_bytes([heading[4], heading[5]]);
    // (Width, colour depth), then where the picture is and how long.
    let mut best: Option<((u16, u16), u32, u32)> = None;
    for _ in 0..count {
        let mut entry = [0u8; 16];
        file.read_exact(&mut entry).ok()?;
        // A width of nought stands for 256.
        let width = match entry[0] {
            0 => 256,
            width => u16::from(width),
        };
        let depth = u16::from_le_bytes([entry[6], entry[7]]);
        let length = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
        let place = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);
        if best.is_none_or(|(size, _, _)| (width, depth) > size) {
            best = Some(((width, depth), place, length));
        }
    }
    let (_, place, length) = best?;
    if !(8..=MOST).contains(&length) {
        return None;
    }
    let mut picture = Vec::new();
    file.seek(SeekFrom::Start(u64::from(place))).ok()?;
    file.take(u64::from(length))
        .read_to_end(&mut picture)
        .ok()?;
    (picture.len() == length as usize && picture.starts_with(b"\x89PNG\r\n\x1a\n"))
        .then_some(picture)
}

/// The size of a JPEG 2000 picture, `length` bytes long.
pub(crate) fn jpeg_2000_size<R: Read + Seek>(file: &mut R, length: u64) -> Option<(u32, u32)> {
    let mut start = [0u8; 24];
    file.seek(SeekFrom::Start(0)).ok()?;
    file.read_exact(&mut start).ok()?;
    let long = |bytes: &[u8], at: usize| {
        u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };
    // The bare picture, with no boxes around it: the right and bottom
    // edges, then how far in the picture starts.
    if start[..4] == [0xFF, 0x4F, 0xFF, 0x51] {
        let width = long(&start, 8).checked_sub(long(&start, 16))?;
        let height = long(&start, 12).checked_sub(long(&start, 20))?;
        return (width > 0 && height > 0).then_some((width, height));
    }
    if start[..12]
        != [
            0, 0, 0, 0x0C, b'j', b'P', b' ', b' ', 0x0D, 0x0A, 0x87, 0x0A,
        ]
    {
        return None;
    }
    let (_, contents, end) = find_box(file, 12, length, &[b"jp2h"])?;
    let (_, contents, end) = find_box(file, contents, end, &[b"ihdr"])?;
    if end - contents < 8 {
        return None;
    }
    let mut sides = [0u8; 8];
    file.seek(SeekFrom::Start(contents)).ok()?;
    file.read_exact(&mut sides).ok()?;
    let (height, width) = (long(&sides, 0), long(&sides, 4));
    (width > 0 && height > 0).then_some((width, height))
}

/// The size of a picture of one of the older kinds the helper program
/// opens, where the file's heading gives it in a fixed place.
pub(crate) fn size_in_heading<R: Read + Seek>(
    file: &mut R,
    start: &[u8],
    name: &str,
) -> Option<(u32, u32)> {
    let short = |at: usize, little: bool| {
        let bytes = [*start.get(at)?, *start.get(at + 1)?];
        Some(u32::from(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        }))
    };
    let long = |bytes: &[u8], at: usize, little: bool| {
        let bytes: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    };
    let named = |extension: &str| {
        name.rsplit_once('.')
            .is_some_and(|(_, end)| end.eq_ignore_ascii_case(extension))
    };
    let (width, height) = if start.starts_with(b"DDS ") {
        (long(start, 16, true)?, long(start, 12, true)?)
    } else if start.starts_with(&[0x01, 0xDA]) {
        // Silicon Graphics.
        (short(6, false)?, short(8, false)?)
    } else if start.starts_with(&[0x59, 0xA6, 0x6A, 0x95]) {
        // Sun.
        (long(start, 4, false)?, long(start, 8, false)?)
    } else if start.starts_with(b"SDPX") || start.starts_with(b"XPDS") {
        let little = start.starts_with(b"XPDS");
        let mut sides = [0u8; 8];
        file.seek(SeekFrom::Start(772)).ok()?;
        file.read_exact(&mut sides).ok()?;
        (long(&sides, 0, little)?, long(&sides, 4, little)?)
    } else if named("pcx") && start.first() == Some(&0x0A) {
        // The left, top, right and bottom edges, counted from nought.
        (
            (short(8, true)? + 1).checked_sub(short(4, true)?)?,
            (short(10, true)? + 1).checked_sub(short(6, true)?)?,
        )
    } else if named("xwd") && long(start, 4, false) == Some(7) {
        (long(start, 16, false)?, long(start, 20, false)?)
    } else {
        return None;
    };
    (width > 0 && height > 0).then_some((width, height))
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[test]
    fn the_kind_is_told_from_the_contents_and_the_name_only_where_it_must_be() {
        let tiff = b"II*\0\x08\0\0\0 and the rest of the file, whatever it is";
        for (start, name, kind) in [
            (&b"\xFF\xD8\xFF\xE1 a photo"[..], "a.jpg", Kind::Jpeg),
            // Named as something else: the contents win.
            (&b"\xFF\xD8\xFF\xE1 a photo"[..], "a.png", Kind::Jpeg),
            (&b"\xFF\xD8\xFF\xE1 a photo"[..], "a.nef", Kind::Jpeg),
            (
                &b"\x89PNG\r\n\x1a\n...."[..],
                "a.jpg",
                Kind::Library(ImageFormat::Png),
            ),
            (&tiff[..], "scan.tif", Kind::Library(ImageFormat::Tiff)),
            (&tiff[..], "IMG_0001.CR2", Kind::Raw),
            (&tiff[..], "IMG_0001.dng", Kind::Raw),
            (&b"IIRO\x08\0\0\0 Olympus"[..], "a.orf", Kind::Raw),
            (&b"IIU\0\x18\0\0\0 Panasonic"[..], "a.rw2", Kind::Raw),
            (&b"FUJIFILMCCD-RAW 0201"[..], "a.raf", Kind::Raw),
            (&b"FOVb\0\0\x02\0 Sigma"[..], "a.x3f", Kind::Raw),
            (&b"II\x1a\0\0\0HEAPCCDR"[..], "a.crw", Kind::Raw),
            (&b"\0MRM\0\0\0\0 Minolta"[..], "a.mrw", Kind::Raw),
            (
                &b"\0\0\0\x18ftypcrx \0\0\0\x01crx isom"[..],
                "a.cr3",
                Kind::Raw,
            ),
            (
                &b"\0\0\0\x18ftypheic\0\0\0\0mif1heic"[..],
                "a.heic",
                Kind::Heif,
            ),
            (
                &b"\0\0\0\x18ftypheic\0\0\0\0mif1heic"[..],
                "a.jpg",
                Kind::Heif,
            ),
            (
                &b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf"[..],
                "a.avif",
                Kind::Heif,
            ),
            (
                &b"\0\0\0\x18ftypmif1\0\0\0\0mif1heix"[..],
                "a.hif",
                Kind::Heif,
            ),
            // A video named as a photo is left to the helper.
            (
                &b"\0\0\0\x18ftypisom\0\0\x02\0isommp41"[..],
                "a.heic",
                Kind::Other,
            ),
            (&b"\xFF\x0A a bare JPEG XL"[..], "a.jxl", Kind::JpegXl),
            (
                &b"\0\0\0\x0cJXL \r\n\x87\n in a box"[..],
                "a.jxl",
                Kind::JpegXl,
            ),
            (
                &b"8BPS\0\x01\0\0\0\0\0\0\0\x03"[..],
                "a.psd",
                Kind::Photoshop,
            ),
            (
                &b"\0\0\x02\0\0\0\0\0\0\0\0\0\x10\0\x10\0\x18\0"[..],
                "a.tga",
                Kind::Library(ImageFormat::Tga),
            ),
            (
                &b"\0\0\0\x0cjP  \r\n\x87\n JPEG 2000"[..],
                "a.jp2",
                Kind::Other,
            ),
            (
                &b"\0\0\x01\0\x01\0\x10\x10\0\0\x01\0\x20\0 an icon"[..],
                "a.ico",
                Kind::Library(ImageFormat::Ico),
            ),
            (
                &b"qoif\0\0\0\x10\0\0\0\x10\x03\0"[..],
                "a.qoi",
                Kind::Library(ImageFormat::Qoi),
            ),
            (
                &b"P6\n16 16\n255\n"[..],
                "a.ppm",
                Kind::Library(ImageFormat::Pnm),
            ),
            (
                &b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n"[..],
                "a.hdr",
                Kind::Library(ImageFormat::Hdr),
            ),
            (
                &b"\x76\x2f\x31\x01\x02\0\0\0 OpenEXR"[..],
                "a.exr",
                Kind::Library(ImageFormat::OpenExr),
            ),
            // The picture library knows this kind but cannot read it.
            (
                &b"DDS \x7c\0\0\0 a game's picture"[..],
                "a.dds",
                Kind::Other,
            ),
            (&b"nothing anyone knows"[..], "a.jpg", Kind::Other),
            (&b"nothing anyone knows"[..], "a.nef", Kind::Raw),
            (&b""[..], "a.jpg", Kind::Other),
            (&b"%PDF-1.4 a document"[..], "a.pdf", Kind::Pdf),
            // Named as a photo: the contents win.
            (&b"%PDF-1.4 a document"[..], "a.jpg", Kind::Pdf),
            (&b"  \n%PDF-1.7 later"[..], "notes.pdf", Kind::Pdf),
            (
                &b"<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\">"[..],
                "a.svg",
                Kind::Svg,
            ),
            (
                &b"\xEF\xBB\xBF<svg xmlns=\"http://www.w3.org/2000/svg\">"[..],
                "a.png",
                Kind::Svg,
            ),
            // The tag is past the opening that is looked at. The name says.
            (
                &b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>\n"[..],
                "a.svg",
                Kind::Svg,
            ),
            (&b"<?xml version=\"1.0\"?>"[..], "a.jpg", Kind::Other),
            (&b"%PDF-1.4 a document"[..], "a.tga", Kind::Pdf),
        ] {
            assert_eq!(kind_of(start, name), kind, "{name}: {start:?}");
        }
    }

    fn still(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/stills")
            .join(name);
        std::fs::read(path).unwrap()
    }

    #[test]
    fn a_jpeg_xl_picture_gives_its_size_and_which_way_up_it_goes() {
        // Both files were written by another program (see
        // `assets/stills/make-stills.sh`).
        for name in ["bare.jxl", "boxed.jxl"] {
            let bytes = still(name);
            let size = jpeg_xl_size(&mut io::Cursor::new(&bytes), bytes.len() as u64);
            assert_eq!(
                size,
                Some(Size {
                    width: 400,
                    height: 300,
                    turned: None
                }),
                "{name}"
            );
        }

        let bytes = still("turned.jxl");
        assert_eq!(
            jpeg_xl_size(&mut io::Cursor::new(&bytes), bytes.len() as u64),
            Some(Size {
                width: 400,
                height: 300,
                turned: Some(6)
            })
        );

        // A small picture, 64 by 24, written the short way: height and
        // width in eighths, and then "not everything is as usual: the
        // picture is to be shown turned (way 6)".
        let mut bits = Bits::default();
        bits.put(1, 1);
        bits.put(5, 24 / 8 - 1);
        bits.put(3, 0);
        bits.put(5, 64 / 8 - 1);
        bits.put(1, 0);
        bits.put(1, 1);
        bits.put(3, 6 - 1);
        let bytes = [&[0xFF, 0x0A][..], &bits.bytes, &[0; 16]].concat();
        assert_eq!(
            jpeg_xl_size(&mut io::Cursor::new(&bytes), bytes.len() as u64),
            Some(Size {
                width: 64,
                height: 24,
                turned: Some(6)
            })
        );

        // A large one, 3334 down, written in full, whose width is given
        // as a shape, "three to two": 5001 across.
        let mut bits = Bits::default();
        bits.put(1, 0);
        bits.put(2, 1);
        bits.put(13, 3334 - 1);
        bits.put(3, 4);
        bits.put(1, 1);
        let bytes = [&[0xFF, 0x0A][..], &bits.bytes, &[0; 16]].concat();
        assert_eq!(
            jpeg_xl_size(&mut io::Cursor::new(&bytes), bytes.len() as u64),
            Some(Size {
                width: 5001,
                height: 3334,
                turned: None
            })
        );

        for bytes in [&b""[..], b"\xFF", b"\xFF\x0A", b"\0\0\0\x0cJXL \r\n\x87\n"] {
            assert_eq!(
                jpeg_xl_size(&mut io::Cursor::new(bytes), bytes.len() as u64),
                None,
                "{bytes:?}"
            );
        }
    }

    /// Numbers packed bit by bit, lowest first.
    #[derive(Default)]
    struct Bits {
        bytes: Vec<u8>,
        count: usize,
    }

    impl Bits {
        fn put(&mut self, bits: u32, value: u32) {
            for bit in 0..bits {
                if self.count.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                let last = self.bytes.last_mut().unwrap();
                *last |= ((value >> bit & 1) as u8) << (self.count % 8);
                self.count += 1;
            }
        }
    }

    #[test]
    fn the_older_kinds_of_picture_give_their_size_from_their_heading() {
        for name in ["other.jp2", "other.j2k"] {
            let bytes = still(name);
            assert_eq!(
                jpeg_2000_size(&mut io::Cursor::new(&bytes), bytes.len() as u64),
                Some((64, 48)),
                "{name}"
            );
        }
        for name in [
            "picture.dds",
            "other.sgi",
            "other.ras",
            "other.dpx",
            "other.pcx",
            "other.xwd",
        ] {
            let bytes = still(name);
            let start = &bytes[..bytes.len().min(START_BYTES)];
            assert_eq!(
                size_in_heading(&mut io::Cursor::new(&bytes), start, name),
                Some((64, 48)),
                "{name}"
            );
            // A file cut off in its heading gives none, and no trouble.
            for length in [0, 1, 4, 7, 11, 17] {
                let cut = &bytes[..length];
                size_in_heading(&mut io::Cursor::new(cut), cut, name);
                jpeg_2000_size(&mut io::Cursor::new(cut), cut.len() as u64);
            }
        }
        // Kinds whose size is not in a fixed place, and files that are
        // something else altogether.
        for name in ["other.xbm", "other.xpm", "other.pict", "phone.heic"] {
            let bytes = still(name);
            let start = &bytes[..bytes.len().min(START_BYTES)];
            assert_eq!(
                size_in_heading(&mut io::Cursor::new(&bytes), start, name),
                None,
                "{name}"
            );
        }
        // These two kinds are known by their names alone.
        let bytes = still("other.pcx");
        assert_eq!(
            size_in_heading(&mut io::Cursor::new(&bytes), &bytes[..64], "other.jpg"),
            None
        );
    }
}
