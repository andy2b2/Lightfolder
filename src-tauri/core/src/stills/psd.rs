//! Photoshop's own files (PSD, and PSB for very large ones).
//!
//! A Photoshop file keeps its layers and, after them, the finished
//! picture as one flat image, so that other programs need not understand
//! layers. That flat image is what is read here. It is stored one colour
//! at a time (all the red, then all the green, and so on) and a row at a
//! time, so it can be shrunk as it is read: the memory needed is that of
//! the small picture, whatever the size of the file.

use std::io::{self, BufRead, Read, Seek, SeekFrom};

use image::RgbImage;

/// How many times smaller a picture can be made here. The sums kept for
/// one pixel of the small picture must fit in 32 bits.
const MOST_TIMES_SMALLER: u32 = 4096;
/// The longest list of row lengths that is read.
const MOST_LIST_BYTES: u64 = 64 * 1024 * 1024;

/// How the file's numbers stand for colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Colours {
    /// One bit for each pixel: black or white.
    Bitmap,
    Grey,
    /// Each pixel is a number into a list of up to 256 colours.
    Indexed,
    Rgb,
    /// Inks rather than light, as files made for printing have.
    Cmyk,
    /// Lightness and two colour axes.
    Lab,
}

impl Colours {
    /// How many of the file's channels make up the colour.
    fn channels(self) -> usize {
        match self {
            Colours::Bitmap | Colours::Grey | Colours::Indexed => 1,
            Colours::Rgb | Colours::Lab => 3,
            Colours::Cmyk => 4,
        }
    }
}

/// What the first 26 bytes of a Photoshop file say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Header {
    pub width: u32,
    pub height: u32,
    channels: usize,
    /// Bits for each number: 1, 8, 16 or 32.
    depth: u16,
    colours: Colours,
    /// The variety for very large pictures, with longer numbers.
    big: bool,
}

pub(crate) const HEADER_BYTES: usize = 26;

/// Reads the opening of a Photoshop file. `None` if it is not one, or is
/// of a kind not read here.
pub(crate) fn header(start: &[u8]) -> Option<Header> {
    let start = start.get(..HEADER_BYTES)?;
    if &start[..4] != b"8BPS" {
        return None;
    }
    let short = |at: usize| u16::from_be_bytes([start[at], start[at + 1]]);
    let long =
        |at: usize| u32::from_be_bytes([start[at], start[at + 1], start[at + 2], start[at + 3]]);
    let big = match short(4) {
        1 => false,
        2 => true,
        _ => return None,
    };
    let channels = usize::from(short(12));
    let (height, width) = (long(14), long(18));
    let depth = short(22);
    let colours = match short(24) {
        0 => Colours::Bitmap,
        // Grey, and grey printed in tinted inks.
        1 | 8 => Colours::Grey,
        2 => Colours::Indexed,
        3 => Colours::Rgb,
        4 => Colours::Cmyk,
        9 => Colours::Lab,
        _ => return None,
    };
    let depth_fits = match colours {
        Colours::Bitmap => depth == 1,
        Colours::Indexed => depth == 8,
        _ => matches!(depth, 8 | 16 | 32),
    };
    (width > 0 && height > 0 && depth_fits && (colours.channels()..=56).contains(&channels))
        .then_some(Header {
            width,
            height,
            channels,
            depth,
            colours,
            big,
        })
}

/// Reads the flat picture of the Photoshop file `file` and returns it
/// shrunk to about `at_least` pixels on its long side, or a little more.
/// `Ok(None)` for a file that is not one, is damaged, or is of a kind not
/// read here.
pub(crate) fn open_small<R: BufRead + Seek>(
    file: &mut R,
    at_least: u32,
) -> io::Result<Option<RgbImage>> {
    match read(file, at_least) {
        Ok(picture) => Ok(picture),
        // A file that ends too soon is a damaged file, not a failing disk.
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(error),
    }
}

/// Where the camera's notes start in the Photoshop file `file`, if it
/// has any: a file saved from a photo keeps them, laid out as a JPEG's
/// are, among its "resources".
pub(crate) fn notes_place<R: Read + Seek>(file: &mut R) -> io::Result<Option<u64>> {
    match find_notes(file) {
        Ok(place) => Ok(place),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(error),
    }
}

fn find_notes<R: Read + Seek>(file: &mut R) -> io::Result<Option<u64>> {
    file.seek(SeekFrom::Start(HEADER_BYTES as u64))?;
    let colours_length = u64::from(read_u32(file)?);
    skip(file, colours_length)?;
    let resources_length = u64::from(read_u32(file)?);
    let end = file.stream_position()? + resources_length;
    // A file has a few dozen resources.
    for _ in 0..4096 {
        if file.stream_position()? + 12 > end {
            break;
        }
        // Four letters that say whose resource it is, then its number.
        skip(file, 4)?;
        let number = read_u16(file)?;
        // Its name, with the length in front, padded to an even length.
        let mut name_length = [0u8; 1];
        file.read_exact(&mut name_length)?;
        skip(file, u64::from(name_length[0] | 1))?;
        let length = u64::from(read_u32(file)?);
        if number == 0x0422 {
            return Ok(Some(file.stream_position()?));
        }
        skip(file, length + length % 2)?;
    }
    Ok(None)
}

fn read<R: BufRead + Seek>(file: &mut R, at_least: u32) -> io::Result<Option<RgbImage>> {
    file.seek(SeekFrom::Start(0))?;
    let mut start = [0u8; HEADER_BYTES];
    file.read_exact(&mut start)?;
    let Some(header) = header(&start) else {
        return Ok(None);
    };

    // The list of colours, for a picture that uses one.
    let colours_length = u64::from(read_u32(file)?);
    let mut palette = [0u8; 768];
    if header.colours == Colours::Indexed && colours_length >= 768 {
        file.read_exact(&mut palette)?;
        skip(file, colours_length - 768)?;
    } else {
        skip(file, colours_length)?;
    }
    // Notes about the picture, then the layers.
    let notes = u64::from(read_u32(file)?);
    skip(file, notes)?;
    let layers = if header.big {
        read_u64(file)?
    } else {
        u64::from(read_u32(file)?)
    };
    skip(file, layers)?;

    let packed = match read_u16(file)? {
        0 => false,
        1 => true,
        _ => return Ok(None),
    };

    let times_smaller = (header.width.max(header.height) / at_least.max(1)).max(1);
    if times_smaller > MOST_TIMES_SMALLER {
        return Ok(None);
    }
    // The few pixels left over at the right and bottom edges, fewer than
    // one pixel of the small picture, are left out.
    let width = (header.width / times_smaller).max(1) as usize;
    let height = (header.height / times_smaller).max(1) as usize;
    let used = header.colours.channels();
    // For a picture with a list of colours, the three sums are of the
    // colours themselves; averaging the numbers that stand for them would
    // mean nothing.
    let planes = if header.colours == Colours::Indexed {
        3
    } else {
        used
    };
    let mut sums = vec![0u32; planes * width * height];

    let row_bytes = match header.depth {
        1 => header.width.div_ceil(8) as usize,
        depth => header.width as usize * usize::from(depth / 8),
    };
    let rows = header.height as usize;
    // Packed rows are of differing lengths, listed before the first.
    let lengths: Option<Vec<u32>> = if packed {
        let unit = if header.big { 4 } else { 2 };
        let total = header.channels as u64 * rows as u64 * unit;
        if total > MOST_LIST_BYTES {
            return Ok(None);
        }
        let mut list = vec![0u8; total as usize];
        file.read_exact(&mut list)?;
        Some(
            list.chunks_exact(unit as usize)
                .map(|bytes| {
                    bytes
                        .iter()
                        .fold(0u32, |sum, byte| (sum << 8) | u32::from(*byte))
                })
                .collect(),
        )
    } else {
        None
    };

    let mut row = vec![0u8; row_bytes];
    let mut packed_row = Vec::new();
    for channel in 0..used {
        for y in 0..rows {
            match &lengths {
                Some(lengths) => {
                    let length = lengths[channel * rows + y] as usize;
                    // A row never packs to much more than its own length.
                    if length > row_bytes * 2 + 64 {
                        return Ok(None);
                    }
                    packed_row.resize(length, 0);
                    file.read_exact(&mut packed_row)?;
                    unpack(&packed_row, &mut row);
                }
                None => file.read_exact(&mut row)?,
            }
            let out_y = y / times_smaller as usize;
            if out_y >= height {
                continue;
            }
            for x in 0..header.width as usize {
                let out_x = x / times_smaller as usize;
                if out_x >= width {
                    break;
                }
                let at = out_y * width + out_x;
                let value = match header.depth {
                    // A set bit is black.
                    1 => {
                        if row[x / 8] & (0x80 >> (x % 8)) == 0 {
                            255
                        } else {
                            0
                        }
                    }
                    8 => row[x],
                    // The more significant byte comes first.
                    16 => row[x * 2],
                    _ => {
                        let light = f32::from_be_bytes([
                            row[x * 4],
                            row[x * 4 + 1],
                            row[x * 4 + 2],
                            row[x * 4 + 3],
                        ]);
                        // Such files count light itself, where the
                        // others count what a screen is sent.
                        (light.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8
                    }
                };
                if header.colours == Colours::Indexed {
                    for plane in 0..3 {
                        sums[plane * width * height + at] +=
                            u32::from(palette[plane * 256 + usize::from(value)]);
                    }
                } else {
                    sums[channel * width * height + at] += u32::from(value);
                }
            }
        }
    }
    // Channels past the colour (see-through parts, spot colours) are not
    // read: the flat picture already stands on white.

    let square = times_smaller * times_smaller;
    let average = |plane: usize, at: usize| -> u8 {
        ((sums[plane * width * height + at] + square / 2) / square).min(255) as u8
    };
    let mut pixels = Vec::with_capacity(width * height * 3);
    for at in 0..width * height {
        let rgb = match header.colours {
            Colours::Bitmap | Colours::Grey => [average(0, at); 3],
            Colours::Indexed | Colours::Rgb => [average(0, at), average(1, at), average(2, at)],
            Colours::Cmyk => {
                // Photoshop stores inks upside down: 255 is no ink.
                let black = u32::from(average(3, at));
                [average(0, at), average(1, at), average(2, at)]
                    .map(|ink| (u32::from(ink) * black / 255) as u8)
            }
            Colours::Lab => from_lab(average(0, at), average(1, at), average(2, at)),
        };
        pixels.extend_from_slice(&rgb);
    }
    Ok(RgbImage::from_raw(width as u32, height as u32, pixels))
}

/// Unpacks one row stored as "PackBits": runs of a repeated byte, and
/// stretches of bytes as they are. A row that unpacks short is left black
/// at its end; one that unpacks long is cut off.
fn unpack(packed: &[u8], row: &mut [u8]) {
    let (mut from, mut to) = (0, 0);
    while from < packed.len() && to < row.len() {
        let lead = packed[from] as i8;
        from += 1;
        if lead >= 0 {
            let length = (lead as usize + 1)
                .min(packed.len() - from)
                .min(row.len() - to);
            row[to..to + length].copy_from_slice(&packed[from..from + length]);
            from += lead as usize + 1;
            to += length;
        } else if lead != -128 {
            let length = (1 - isize::from(lead)) as usize;
            let Some(&byte) = packed.get(from) else {
                break;
            };
            from += 1;
            let length = length.min(row.len() - to);
            row[to..to + length].fill(byte);
            to += length;
        }
    }
    row[to..].fill(0);
}

/// Lightness and two colour axes, as Photoshop stores them in a byte
/// each, to red, green and blue.
fn from_lab(lightness: u8, a: u8, b: u8) -> [u8; 3] {
    let lightness = f32::from(lightness) * 100.0 / 255.0;
    let (a, b) = (f32::from(a) - 128.0, f32::from(b) - 128.0);
    let y = (lightness + 16.0) / 116.0;
    let (x, z) = (y + a / 500.0, y - b / 200.0);
    let cube = |value: f32| {
        if value > 6.0 / 29.0 {
            value * value * value
        } else {
            (value - 16.0 / 116.0) * 3.0 * (6.0f32 / 29.0).powi(2)
        }
    };
    // For the white of printing paper viewed by daylight ("D50").
    let (x, y, z) = (cube(x) * 0.9642, cube(y), cube(z) * 0.8249);
    let light = [
        3.1339 * x - 1.6169 * y - 0.4906 * z,
        -0.9788 * x + 1.9161 * y + 0.0335 * z,
        0.0719 * x - 0.2290 * y + 1.4052 * z,
    ];
    light.map(|light| {
        let light = light.clamp(0.0, 1.0);
        let shown = if light <= 0.003_130_8 {
            light * 12.92
        } else {
            1.055 * light.powf(1.0 / 2.4) - 0.055
        };
        (shown * 255.0).round() as u8
    })
}

fn skip<R: Seek>(file: &mut R, bytes: u64) -> io::Result<()> {
    let bytes = i64::try_from(bytes).map_err(|_| io::ErrorKind::UnexpectedEof)?;
    file.seek(SeekFrom::Current(bytes)).map(|_| ())
}

fn read_u16(file: &mut impl Read) -> io::Result<u16> {
    let mut bytes = [0u8; 2];
    file.read_exact(&mut bytes)?;
    Ok(u16::from_be_bytes(bytes))
}

fn read_u32(file: &mut impl Read) -> io::Result<u32> {
    let mut bytes = [0u8; 4];
    file.read_exact(&mut bytes)?;
    Ok(u32::from_be_bytes(bytes))
}

fn read_u64(file: &mut impl Read) -> io::Result<u64> {
    let mut bytes = [0u8; 8];
    file.read_exact(&mut bytes)?;
    Ok(u64::from_be_bytes(bytes))
}

#[cfg(test)]
mod tests;
