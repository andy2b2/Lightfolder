//! What an iPhone photo's file says about itself: HEIC, and the other
//! kinds of file laid out the same way (HEIF from cameras, AVIF).
//!
//! The picture itself is opened by the helper program (see
//! `thumbs::video`). Read here, from the file's opening tables, is only
//! what has to be known beforehand: how large the picture is, which way
//! up it goes, and whether the file also keeps a small copy of it, which
//! is far quicker to open than the picture when only a thumbnail is
//! wanted.

use std::io::{self, Read, Seek, SeekFrom};

/// The tables of one file are never read past this length. An iPhone's
/// are a few kilobytes.
const MOST_TABLE_BYTES: u64 = 4 * 1024 * 1024;
/// How many boxes are stepped over looking for the tables.
const MOST_BOXES: usize = 64;
/// A file may describe this many pictures and parts of pictures. A
/// 48-megapixel iPhone photo has about 200 parts.
const MOST_ITEMS: usize = 20_000;

/// A small copy of the picture, kept in the same file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SmallCopy {
    /// The number the file knows it by.
    pub item: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Heif {
    /// Width and height as stored, before any turning.
    pub width: u32,
    pub height: u32,
    /// How the picture is to be turned for showing: this many quarter
    /// turns anticlockwise.
    pub turns: u8,
    /// The number the file knows the picture by, if it is stored as one
    /// picture that is shown as it is or turned, and no more. `None` for
    /// one put together from parts, as an iPhone's is, or shown as in a
    /// mirror.
    pub single: Option<u32>,
    /// The small copies of the picture, each the same shape as it and
    /// turned the same way. None are offered for a picture shown as in a
    /// mirror.
    pub small_copies: Vec<SmallCopy>,
    /// Where the camera's notes are in the file, and how long they are.
    pub notes: Option<(u64, u64)>,
}

impl Heif {
    /// Which way up the picture is to be shown, as cameras write it:
    /// 1 as stored, 8, 3 and 6 for one, two and three quarter turns
    /// anticlockwise.
    pub(crate) fn orientation(&self) -> u8 {
        [1, 8, 3, 6][usize::from(self.turns % 4)]
    }

    /// The smallest of the small copies that is at least `at_least` pixels
    /// on its long side.
    pub(crate) fn small_copy(&self, at_least: u32) -> Option<SmallCopy> {
        self.small_copies
            .iter()
            .filter(|copy| copy.width.max(copy.height) >= at_least)
            .min_by_key(|copy| u64::from(copy.width) * u64::from(copy.height))
            .copied()
    }
}

/// Whether a file that starts with `start` is laid out as HEIF: an iPhone
/// photo, a camera's HEIF, or AVIF.
pub(crate) fn is_heif(start: &[u8]) -> bool {
    let Some(length) = start
        .get(..4)
        .map(|bytes| u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize)
    else {
        return false;
    };
    if start.get(4..8) != Some(b"ftyp") || length < 16 {
        return false;
    }
    // The kind the file says it is, then (after a version number) the
    // kinds it says it can be read as.
    let names = &start[8..length.min(start.len())];
    names
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(place, _)| *place != 1)
        .any(|(_, name)| {
            matches!(
                name,
                b"heic"
                    | b"heix"
                    | b"heim"
                    | b"heis"
                    | b"hevc"
                    | b"hevx"
                    | b"hevm"
                    | b"hevs"
                    | b"mif1"
                    | b"msf1"
                    | b"miaf"
                    | b"avif"
                    | b"avis"
            )
        })
}

/// Reads the opening tables of the HEIF file `file`, `size` bytes long.
/// `Ok(None)` for a file whose tables cannot be understood; the helper
/// program may still open it.
pub(crate) fn read<R: Read + Seek>(file: &mut R, size: u64) -> io::Result<Option<Heif>> {
    let Some(tables) = tables_of(file, size)? else {
        return Ok(None);
    };
    Ok(describe(&tables))
}

/// The contents of the box that holds the tables ("meta").
fn tables_of<R: Read + Seek>(file: &mut R, size: u64) -> io::Result<Option<Vec<u8>>> {
    let mut at = 0u64;
    for _ in 0..MOST_BOXES {
        if at.saturating_add(8) > size {
            break;
        }
        file.seek(SeekFrom::Start(at))?;
        let mut heading = [0u8; 16];
        let Some(()) = filled(file, &mut heading[..8])? else {
            break;
        };
        let (length, lead) =
            match u32::from_be_bytes([heading[0], heading[1], heading[2], heading[3]]) {
                0 => (size - at, 8),
                1 => {
                    let Some(()) = filled(file, &mut heading[8..])? else {
                        break;
                    };
                    let mut long = [0u8; 8];
                    long.copy_from_slice(&heading[8..]);
                    (u64::from_be_bytes(long), 16)
                }
                length => (u64::from(length), 8),
            };
        if length < lead || at.saturating_add(length) > size {
            break;
        }
        if &heading[4..8] == b"meta" {
            let length = length - lead;
            if length > MOST_TABLE_BYTES {
                break;
            }
            let mut tables = vec![0u8; length as usize];
            return Ok(filled(file, &mut tables)?.map(|()| tables));
        }
        at += length;
    }
    Ok(None)
}

/// Fills `into` from the file. `None` if the file ends first, which is a
/// damaged file and not a failing disk.
fn filled(file: &mut impl Read, into: &mut [u8]) -> io::Result<Option<()>> {
    match file.read_exact(into) {
        Ok(()) => Ok(Some(())),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(error),
    }
}

/// Goes through the boxes in `data`, giving each one's name and contents.
fn boxes(mut data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let length = u32::from_be_bytes(data.get(..4)?.try_into().ok()?) as usize;
        let name: [u8; 4] = data.get(4..8)?.try_into().ok()?;
        let (length, lead) = match length {
            0 => (data.len(), 8),
            1 => (
                usize::try_from(u64::from_be_bytes(data.get(8..16)?.try_into().ok()?)).ok()?,
                16,
            ),
            length => (length, 8),
        };
        let contents = data.get(lead..length)?;
        data = &data[length..];
        Some((name, contents))
    })
}

/// Reads numbers from the front of a table, most significant byte first.
struct Numbers<'a>(&'a [u8]);

impl Numbers<'_> {
    fn take(&mut self, bytes: usize) -> Option<u32> {
        let (front, rest) = self.0.split_at_checked(bytes)?;
        self.0 = rest;
        Some(
            front
                .iter()
                .fold(0u32, |sum, byte| (sum << 8) | u32::from(*byte)),
        )
    }

    /// An item's number: two bytes in older tables, four in newer.
    fn item(&mut self, long: bool) -> Option<u32> {
        self.take(if long { 4 } else { 2 })
    }
}

/// What the file says about one picture or part of a picture.
#[derive(Default, Clone)]
struct Item {
    id: u32,
    kind: [u8; 4],
    size: Option<(u32, u32)>,
    /// Quarter turns, anticlockwise.
    turns: u32,
    mirrored: bool,
    /// Where the item's contents are in the file, and how long.
    place: Option<(u64, u64)>,
}

fn describe(tables: &[u8]) -> Option<Heif> {
    // The first four bytes are the table's version.
    let tables = tables.get(4..)?;
    let mut main: Option<u32> = None;
    let mut items: Vec<Item> = Vec::new();
    // Small copies: (the copy, the picture it is a copy of).
    let mut copies: Vec<(u32, u32)> = Vec::new();
    // What is said about pictures in general, and which of it applies to
    // which picture: (the picture, the place in the list, counted from 1).
    let mut said: Vec<Said> = Vec::new();
    let mut applies: Vec<(u32, usize)> = Vec::new();
    // Where each item's contents are in the file, and how long.
    let mut places: Vec<(u32, (u64, u64))> = Vec::new();

    for (name, contents) in boxes(tables) {
        let mut numbers = Numbers(contents);
        match &name {
            b"pitm" => {
                let version = numbers.take(1)?;
                numbers.take(3)?;
                main = numbers.item(version > 0);
            }
            b"iinf" => {
                let version = numbers.take(1)?;
                numbers.take(3)?;
                numbers.take(if version == 0 { 2 } else { 4 })?;
                for (name, contents) in boxes(numbers.0) {
                    if &name != b"infe" || items.len() >= MOST_ITEMS {
                        continue;
                    }
                    let mut numbers = Numbers(contents);
                    let version = numbers.take(1)?;
                    numbers.take(3)?;
                    if version < 2 {
                        continue;
                    }
                    let id = numbers.item(version > 2)?;
                    numbers.take(2)?;
                    let kind = numbers.0.get(..4)?.try_into().ok()?;
                    items.push(Item {
                        id,
                        kind,
                        ..Item::default()
                    });
                }
            }
            b"iref" => {
                let long = numbers.take(1)? > 0;
                numbers.take(3)?;
                for (name, contents) in boxes(numbers.0) {
                    if &name != b"thmb" {
                        continue;
                    }
                    let mut numbers = Numbers(contents);
                    let copy = numbers.item(long)?;
                    for _ in 0..numbers.take(2)? {
                        copies.push((copy, numbers.item(long)?));
                    }
                }
            }
            b"iloc" => {
                let version = numbers.take(1)?;
                numbers.take(3)?;
                let sizes = numbers.take(2)?;
                let (offset_bytes, length_bytes, base_bytes, index_bytes) = (
                    (sizes >> 12 & 15) as usize,
                    (sizes >> 8 & 15) as usize,
                    (sizes >> 4 & 15) as usize,
                    if version > 0 {
                        (sizes & 15) as usize
                    } else {
                        0
                    },
                );
                // A place in the file: up to eight bytes.
                let long = |numbers: &mut Numbers, bytes: usize| -> Option<u64> {
                    match bytes {
                        0 => Some(0),
                        4 => numbers.take(4).map(u64::from),
                        8 => Some(u64::from(numbers.take(4)?) << 32 | u64::from(numbers.take(4)?)),
                        _ => None,
                    }
                };
                let count = if version < 2 {
                    numbers.take(2)?
                } else {
                    numbers.take(4)?
                };
                for _ in 0..count.min(MOST_ITEMS as u32) {
                    let id = numbers.item(version >= 2)?;
                    // Whether places are counted from the start of the
                    // file (0), which is the only way read here.
                    let method = if version > 0 {
                        numbers.take(2)? & 15
                    } else {
                        0
                    };
                    numbers.take(2)?;
                    let base = long(&mut numbers, base_bytes)?;
                    let mut first = None;
                    for extent in 0..numbers.take(2)? {
                        long(&mut numbers, index_bytes)?;
                        let offset = long(&mut numbers, offset_bytes)?;
                        let length = long(&mut numbers, length_bytes)?;
                        if extent == 0 {
                            first = Some((base.checked_add(offset)?, length));
                        }
                    }
                    if method == 0 {
                        places.push((id, first?));
                    }
                }
            }
            b"iprp" => {
                for (name, contents) in boxes(contents) {
                    match &name {
                        b"ipco" => said.extend(boxes(contents).map(Said::read)),
                        b"ipma" => {
                            let mut numbers = Numbers(contents);
                            let long_items = numbers.take(1)? > 0;
                            let long_places = numbers.take(3)? & 1 == 1;
                            for _ in 0..numbers.take(4)? {
                                let item = numbers.item(long_items)?;
                                for _ in 0..numbers.take(1)? {
                                    // The top bit says whether a reader
                                    // must understand it.
                                    let place = if long_places {
                                        numbers.take(2)? & 0x7FFF
                                    } else {
                                        numbers.take(1)? & 0x7F
                                    };
                                    if applies.len() >= MOST_ITEMS * 8 {
                                        return None;
                                    }
                                    applies.push((item, place as usize));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    for (id, place) in applies {
        let Some(item) = items.iter_mut().find(|item| item.id == id) else {
            continue;
        };
        match place.checked_sub(1).and_then(|place| said.get(place)) {
            Some(Said::Size(width, height)) => item.size = Some((*width, *height)),
            Some(Said::Turns(turns)) => item.turns = *turns,
            Some(Said::Mirror) => item.mirrored = true,
            _ => {}
        }
    }
    for (id, place) in places {
        if let Some(item) = items.iter_mut().find(|item| item.id == id) {
            item.place = Some(place);
        }
    }

    let main = items.iter().find(|item| Some(item.id) == main)?;
    let (width, height) = main
        .size
        .filter(|(width, height)| *width > 0 && *height > 0)?;
    let small_copies = copies
        .iter()
        .filter(|(_, of)| *of == main.id)
        .filter_map(|(copy, _)| items.iter().find(|item| item.id == *copy))
        // One the helper can be asked for by number: a single picture,
        // not one put together from parts.
        .filter(|copy| matches!(&copy.kind, b"hvc1" | b"av01" | b"jpeg"))
        .filter(|copy| copy.turns == main.turns && !copy.mirrored && !main.mirrored)
        .filter_map(|copy| {
            let (copy_width, copy_height) = copy.size?;
            // The same shape as the picture, to within 15 parts in 1000.
            // Cameras' small copies are often padded or cut to a round
            // size.
            let ours = u64::from(copy_width) * u64::from(height);
            let theirs = u64::from(copy_height) * u64::from(width);
            (ours > 0 && ours.abs_diff(theirs) * 1000 <= ours.max(theirs) * 15).then_some(
                SmallCopy {
                    item: copy.id,
                    width: copy_width,
                    height: copy_height,
                },
            )
        })
        .collect();
    let single =
        (matches!(&main.kind, b"hvc1" | b"av01" | b"jpeg") && !main.mirrored).then_some(main.id);
    let notes = items
        .iter()
        .find(|item| &item.kind == b"Exif")
        .and_then(|item| item.place);
    Some(Heif {
        width,
        height,
        turns: (main.turns % 4) as u8,
        single,
        small_copies,
        notes,
    })
}

/// One thing said about pictures in general.
enum Said {
    Size(u32, u32),
    Turns(u32),
    Mirror,
    Other,
}

impl Said {
    fn read((name, contents): ([u8; 4], &[u8])) -> Said {
        let mut numbers = Numbers(contents);
        let mut read = || match &name {
            b"ispe" => {
                numbers.take(4)?;
                Some(Said::Size(numbers.take(4)?, numbers.take(4)?))
            }
            b"irot" => Some(Said::Turns(numbers.take(1)? & 3)),
            b"imir" => Some(Said::Mirror),
            _ => None,
        };
        read().unwrap_or(Said::Other)
    }
}

#[cfg(test)]
mod tests;
