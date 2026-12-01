//! The pictures a camera stores inside its RAW file (v1 plan, section 8).
//!
//! A RAW file holds what the sensor recorded, which only the maker's own
//! arithmetic turns into a photo. Beside it the camera stores the photo
//! as it saw it, as ordinary JPEGs: often a tiny one, a screen-sized one
//! and a full-sized one. Lightfolder shows one of those and leaves the
//! sensor's record alone, with one exception: phones that store no
//! picture and write the record plainly (see `sensor`).
//!
//! Where the stored pictures are differs from maker to maker. Most RAW
//! files are laid out like a TIFF file, with a table saying where each
//! picture is; that table is read here, for every variety of it. A few
//! makers have a layout of their own (Fujifilm, Sigma, old Canon and
//! Minolta files, and Canon's newest), read here as far as is needed to
//! find the pictures and which way up the camera was held. Where the
//! tables name no picture of a useful size, the file is searched from its
//! start for a JPEG, which finds the ones makers keep among their private
//! notes.
//!
//! The same tables hold what the camera wrote down about the photo: when
//! it was taken, with what, and how large it is (see `notes`).

mod notes;
mod sensor;

pub(crate) use notes::{Notes, notes, notes_at};
pub(crate) use sensor::develop;

use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};

use memchr::{memchr, memmem};

/// How much is read at a time when nothing larger is asked for.
const WINDOW: usize = 64 * 1024;
/// How much is read at a time when searching.
const SEARCH_WINDOW: usize = 1024 * 1024;
/// The most that one table, list or heading may take. Real ones are a few
/// kilobytes.
const MOST_TABLE_BYTES: usize = 4 * 1024 * 1024;
/// How many tables one file may hold. Real files have fewer than ten.
const MOST_TABLES: usize = 48;
/// How many entries one table may hold.
const MOST_ENTRIES: u64 = 2_000;
/// A stored JPEG is never searched for past this length.
const LONGEST_JPEG: u64 = 96 * 1024 * 1024;
/// A picture stored as plain rows of pixels is used only up to this size.
const MOST_PLAIN_BYTES: u64 = 64 * 1024 * 1024;
/// How many places that look like the start of a JPEG are examined when
/// searching. The sensor's record holds the odd one by chance.
const MOST_STARTS: usize = 2_000;
/// How far a file is searched. The largest RAW files are about 200 MB.
const SEARCH_LIMIT: u64 = 768 * 1024 * 1024;

/// How a stored picture is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    Jpeg,
    /// A JPEG whose first byte the camera wrote wrongly, as Minolta's
    /// did. It is to be read as 0xFF.
    JpegWithWrongStart,
    /// Rows of pixels, three bytes each: red, green, blue.
    Rgb,
    /// Rows of pixels, three bytes each: brightness, then two of colour,
    /// as inside a JPEG.
    BrightnessAndColour,
}

/// One picture stored inside a RAW file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stored {
    pub offset: u64,
    pub length: u64,
    pub width: u32,
    pub height: u32,
    pub form: Form,
    /// For rows of pixels: how many bytes each row takes in the file,
    /// which may be a few more than its pixels need.
    pub row_bytes: u32,
}

impl Stored {
    fn long_side(&self) -> u32 {
        self.width.max(self.height)
    }

    fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// What was found inside a RAW file.
#[derive(Debug, Default)]
pub(crate) struct Found {
    pub pictures: Vec<Stored>,
    /// The camera's note of which way up it was held, 1 to 8, where the
    /// file's own tables say. `None` leaves it to the stored picture's
    /// own note.
    pub orientation: Option<u8>,
    /// The largest width and height any of the file's tables gives: the
    /// sensor's record, with the edges no photo shows.
    largest_table: Option<(u32, u32)>,
    /// The part of the sensor's record that is the photo, where the file
    /// says.
    photo_part: Option<(u32, u32)>,
    /// The sensor's record itself, where it is written plainly enough to
    /// make a picture of when no picture is stored.
    pub sensor: Option<sensor::Record>,
    pub colour: sensor::Colour,
}

impl Found {
    /// The stored picture to show where one of `at_least` pixels on its
    /// long side is wanted: the smallest that is large enough and has the
    /// photo's own shape. Cameras pad their tiny pictures with black bars;
    /// the largest picture never has them, so its shape is the photo's.
    pub(crate) fn best(&self, at_least: u32) -> Option<&Stored> {
        let largest = self
            .pictures
            .iter()
            .max_by_key(|picture| picture.pixels())?;
        let same_shape = |picture: &&Stored| {
            // Width over height, within 3 parts in 100 of the largest's.
            let ours = u64::from(picture.width) * u64::from(largest.height);
            let theirs = u64::from(picture.height) * u64::from(largest.width);
            ours.abs_diff(theirs) * 100 <= theirs.max(ours) * 3
        };
        self.pictures
            .iter()
            .filter(|picture| picture.long_side() >= at_least)
            .filter(same_shape)
            .min_by_key(|picture| picture.pixels())
            .or(Some(largest))
    }
}

/// Finds the pictures stored in the RAW file `file`, which is `size` bytes
/// long. Searching stops at the first picture of `at_least` pixels on its
/// long side. A file that cannot be understood gives nothing; only the
/// disk failing is an error.
pub(crate) fn find<R: Read + Seek>(file: &mut R, size: u64, at_least: u32) -> io::Result<Found> {
    let mut source = Source::new(file, size);
    let mut found = Found::default();
    let layout = read_layout(&mut source, &mut found);
    // Rows of pixels the file is too short to hold are no picture.
    found
        .pictures
        .retain(|picture| picture.offset.saturating_add(picture.length) <= size);

    let named = layout.named.iter().map(|place| (*place, Form::Jpeg));
    let wrong = layout
        .wrong_start
        .iter()
        .map(|place| (*place, Form::JpegWithWrongStart));
    for ((offset, length), form) in named.chain(wrong) {
        let length = length.min(size.saturating_sub(offset));
        if length < 4 || found.pictures.iter().any(|known| known.offset == offset) {
            continue;
        }
        if let Some((width, height)) = jpeg_frame(&mut source, offset, form) {
            found.pictures.push(Stored {
                offset,
                length,
                width,
                height,
                form,
                row_bytes: 0,
            });
        }
    }

    let large_enough = |found: &Found| {
        found
            .pictures
            .iter()
            .any(|picture| picture.long_side() >= at_least)
    };
    if !large_enough(&found) {
        search(&mut source, &mut found, at_least);
    }

    match source.failed.take() {
        Some(error) => Err(error),
        None => Ok(found),
    }
}

/// What a RAW file's own tables lead to.
#[derive(Default)]
struct Layout {
    /// JPEGs the tables point to: where each is, and how long.
    named: Vec<(u64, u64)>,
    /// The same, for JPEGs whose first byte was written wrongly.
    wrong_start: Vec<(u64, u64)>,
    /// Where the camera's notes are, laid out as TIFF, with the place of
    /// their first table.
    tiff: Option<(Tiff, u64)>,
    /// What a layout that is not TIFF says in its own way.
    said: Notes,
}

/// Reads the tables of a RAW file of any maker.
fn read_layout<R: Read + Seek>(source: &mut Source<'_, R>, found: &mut Found) -> Layout {
    let mut layout = Layout::default();
    let Some(start) = source
        .up_to(0, 96)
        .map(<[u8]>::to_vec)
        .filter(|start| start.len() >= 16)
    else {
        return layout;
    };
    if let Some((tiff, first)) = tiff_header(&start, 0) {
        layout.tiff = Some((tiff, first));
    } else if start.starts_with(b"FUJIFILMCCD-RAW") {
        read_fujifilm(source, &start, &mut layout);
    } else if start.starts_with(b"FOVb") {
        read_sigma(source, &start, found, &mut layout);
    } else if &start[4..8] == b"ftyp" {
        read_canon_boxes(source, found);
    } else if &start[6..14] == b"HEAPCCDR" {
        read_canon_heap(source, &start, found, &mut layout);
    } else if start.starts_with(b"\0MRM") {
        layout.tiff = find_minolta_notes(source);
        if let Some((tiff, first)) = layout.tiff
            && let Some(preview) = find_minolta_preview(source, tiff, first)
        {
            layout.wrong_start.push(preview);
        }
    }
    if let Some((tiff, first)) = layout.tiff {
        read_tiff(source, tiff, first, found, &mut layout.named);
    }
    layout
}

/// Reads parts of a file, remembering whether the disk failed. Asking for
/// something past the end of the file is not a failure: it means the file
/// is damaged or not what it seemed.
struct Source<'a, R> {
    file: &'a mut R,
    size: u64,
    window_at: u64,
    window: Vec<u8>,
    failed: Option<io::Error>,
}

impl<'a, R: Read + Seek> Source<'a, R> {
    fn new(file: &'a mut R, size: u64) -> Self {
        Source {
            file,
            size,
            window_at: 0,
            window: Vec::new(),
            failed: None,
        }
    }

    /// Exactly `length` bytes from `offset`.
    fn bytes(&mut self, offset: u64, length: usize) -> Option<&[u8]> {
        let part = self.up_to(offset, length)?;
        (part.len() == length).then_some(part)
    }

    /// Up to `length` bytes from `offset`: fewer if the file ends first.
    fn up_to(&mut self, offset: u64, length: usize) -> Option<&[u8]> {
        if self.failed.is_some() || offset >= self.size || length > MOST_TABLE_BYTES {
            return None;
        }
        let length = length.min(usize::try_from(self.size - offset).unwrap_or(usize::MAX));
        let held = offset >= self.window_at
            && offset - self.window_at + length as u64 <= self.window.len() as u64;
        if !held {
            let wanted = length
                .max(WINDOW)
                .min(usize::try_from(self.size - offset).unwrap_or(usize::MAX));
            self.window.clear();
            self.window_at = offset;
            let read = self.file.seek(SeekFrom::Start(offset)).and_then(|_| {
                self.file
                    .by_ref()
                    .take(wanted as u64)
                    .read_to_end(&mut self.window)
            });
            if let Err(error) = read {
                self.window.clear();
                self.failed = Some(error);
                return None;
            }
        }
        let from = (offset - self.window_at) as usize;
        let to = (from + length).min(self.window.len());
        self.window.get(from..to)
    }

    /// Everything in hand from `offset` on, for reading straight through
    /// a long stretch: at least `least` bytes, unless the file ends first.
    fn ahead(&mut self, offset: u64, least: usize) -> Option<&[u8]> {
        if self.failed.is_some() || offset >= self.size {
            return None;
        }
        let held_to = self.window_at + self.window.len() as u64;
        let enough = offset >= self.window_at
            && offset < held_to
            && (held_to - offset >= least as u64 || held_to >= self.size);
        if !enough {
            self.up_to(offset, SEARCH_WINDOW)?;
        }
        self.window.get((offset - self.window_at) as usize..)
    }
}

fn u16_at(data: &[u8], at: usize, little: bool) -> Option<u16> {
    let bytes: [u8; 2] = data.get(at..at + 2)?.try_into().ok()?;
    Some(if little {
        u16::from_le_bytes(bytes)
    } else {
        u16::from_be_bytes(bytes)
    })
}

fn u32_at(data: &[u8], at: usize, little: bool) -> Option<u32> {
    let bytes: [u8; 4] = data.get(at..at + 4)?.try_into().ok()?;
    Some(if little {
        u32::from_le_bytes(bytes)
    } else {
        u32::from_be_bytes(bytes)
    })
}

fn u64_at(data: &[u8], at: usize, little: bool) -> Option<u64> {
    let bytes: [u8; 8] = data.get(at..at + 8)?.try_into().ok()?;
    Some(if little {
        u64::from_le_bytes(bytes)
    } else {
        u64::from_be_bytes(bytes)
    })
}

/// A file, or a part of one, laid out as TIFF.
#[derive(Clone, Copy)]
struct Tiff {
    /// Where the layout starts in the file. Every place it names is
    /// counted from here.
    base: u64,
    little: bool,
    /// The variety for files over 4 GB, with numbers twice as long.
    big: bool,
    /// Panasonic's and Leica's variety, whose first table describes the
    /// sensor in terms of its own.
    panasonic: bool,
}

/// One line of a TIFF table.
struct Entry {
    tag: u16,
    kind: u16,
    count: u64,
    /// The value itself if it is short, or else where it is.
    field: [u8; 8],
}

/// Reads the opening of a TIFF layout: which way round its numbers are,
/// and where its first table is. Olympus and Panasonic use the layout
/// under a name of their own.
fn tiff_header(start: &[u8], base: u64) -> Option<(Tiff, u64)> {
    let little = match start.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let mut tiff = Tiff {
        base,
        little,
        big: false,
        panasonic: false,
    };
    let first = |tiff: Tiff| Some((tiff, u64::from(u32_at(start, 4, little)?)));
    match u16_at(start, 2, little)? {
        // TIFF itself, and Olympus ("RO" and "RS").
        42 | 0x4F52 | 0x5352 => first(tiff),
        0x0055 => {
            tiff.panasonic = true;
            first(tiff)
        }
        43 if u16_at(start, 4, little)? == 8 => {
            tiff.big = true;
            Some((tiff, u64_at(start, 8, little)?))
        }
        _ => None,
    }
}

fn read_table<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    offset: u64,
) -> Option<(Vec<Entry>, u64)> {
    let at = tiff.base.checked_add(offset)?;
    let (count, entry_bytes, lead) = if tiff.big {
        (u64_at(source.bytes(at, 8)?, 0, tiff.little)?, 20usize, 8u64)
    } else {
        (
            u64::from(u16_at(source.bytes(at, 2)?, 0, tiff.little)?),
            12usize,
            2u64,
        )
    };
    if count == 0 || count > MOST_ENTRIES {
        return None;
    }
    let count = count as usize;
    let tail = if tiff.big { 8 } else { 4 };
    // The pointer to the next table may be missing at the very end of a
    // file; the entries are what matter.
    let data = source.up_to(at + lead, count * entry_bytes + tail)?;
    if data.len() < count * entry_bytes {
        return None;
    }
    let mut entries = Vec::with_capacity(count);
    for number in 0..count {
        let line = &data[number * entry_bytes..(number + 1) * entry_bytes];
        let mut field = [0u8; 8];
        let count = if tiff.big {
            field.copy_from_slice(&line[12..20]);
            u64_at(line, 4, tiff.little)?
        } else {
            field[..4].copy_from_slice(&line[8..12]);
            u64::from(u32_at(line, 4, tiff.little)?)
        };
        entries.push(Entry {
            tag: u16_at(line, 0, tiff.little)?,
            kind: u16_at(line, 2, tiff.little)?,
            count,
            field,
        });
    }
    let next = if tiff.big {
        u64_at(data, count * entry_bytes, tiff.little)
    } else {
        u32_at(data, count * entry_bytes, tiff.little).map(u64::from)
    };
    Some((entries, next.unwrap_or(0)))
}

/// How many bytes one value of each kind takes, for the kinds that are
/// whole numbers, letters or plain bytes.
fn unit_of(kind: u16) -> Option<usize> {
    match kind {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 13 => Some(4),
        16..=18 => Some(8),
        _ => None,
    }
}

/// Where an entry's value is in the file, if it is not in the entry itself.
fn place_of(tiff: Tiff, entry: &Entry) -> Option<u64> {
    let total = (unit_of(entry.kind)? as u64).checked_mul(entry.count)?;
    let in_entry = if tiff.big { 8 } else { 4 };
    if total <= in_entry {
        return None;
    }
    let offset = if tiff.big {
        u64_at(&entry.field, 0, tiff.little)?
    } else {
        u64::from(u32_at(&entry.field, 0, tiff.little)?)
    };
    tiff.base.checked_add(offset)
}

/// An entry's numbers, if there are at most `most` of them.
fn numbers_of<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    entry: &Entry,
    most: usize,
) -> Option<Vec<u64>> {
    let unit = unit_of(entry.kind)?;
    let count = usize::try_from(entry.count)
        .ok()
        .filter(|count| *count <= most)?;
    let read = |data: &[u8]| -> Option<Vec<u64>> {
        (0..count)
            .map(|number| match unit {
                1 => data.get(number).map(|byte| u64::from(*byte)),
                2 => u16_at(data, number * 2, tiff.little).map(u64::from),
                4 => u32_at(data, number * 4, tiff.little).map(u64::from),
                _ => u64_at(data, number * 8, tiff.little),
            })
            .collect()
    };
    match place_of(tiff, entry) {
        Some(place) => read(source.bytes(place, unit * count)?),
        None => read(&entry.field),
    }
}

/// An entry's numbers where they may be fractions, each written as one
/// whole number over another.
fn fractions_of<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    entry: &Entry,
    most: usize,
) -> Option<Vec<f64>> {
    let signed = match entry.kind {
        5 => false,
        10 => true,
        _ => {
            let whole = numbers_of(source, tiff, entry, most)?;
            return Some(whole.into_iter().map(|number| number as f64).collect());
        }
    };
    let count = usize::try_from(entry.count)
        .ok()
        .filter(|count| *count <= most)?;
    let read = |data: &[u8]| -> Option<Vec<f64>> {
        (0..count)
            .map(|number| {
                let over = u32_at(data, number * 8, tiff.little)?;
                let under = u32_at(data, number * 8 + 4, tiff.little)?;
                if under == 0 {
                    return None;
                }
                Some(if signed {
                    f64::from(over as i32) / f64::from(under as i32)
                } else {
                    f64::from(over) / f64::from(under)
                })
            })
            .collect()
    };
    if tiff.big && count == 1 {
        return read(&entry.field);
    }
    let offset = if tiff.big {
        u64_at(&entry.field, 0, tiff.little)?
    } else {
        u64::from(u32_at(&entry.field, 0, tiff.little)?)
    };
    read(source.bytes(tiff.base.checked_add(offset)?, count * 8)?)
}

fn number_of<R: Read + Seek>(source: &mut Source<'_, R>, tiff: Tiff, entry: &Entry) -> Option<u64> {
    numbers_of(source, tiff, entry, 1)?.first().copied()
}

/// Which way up the camera was held, from the first table of a TIFF
/// layout.
fn orientation_in<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    entries: &[Entry],
) -> Option<u8> {
    let entry = entries.iter().find(|entry| entry.tag == 0x0112)?;
    let value = number_of(source, tiff, entry)?;
    (1..=8).contains(&value).then_some(value as u8)
}

/// Goes through every table of a TIFF layout, noting the pictures it
/// names.
fn read_tiff<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    first: u64,
    found: &mut Found,
    named: &mut Vec<(u64, u64)>,
) {
    let mut waiting = VecDeque::from([first]);
    let mut seen: Vec<u64> = Vec::new();
    while let Some(offset) = waiting.pop_front() {
        if offset == 0 || seen.contains(&offset) || seen.len() >= MOST_TABLES {
            continue;
        }
        seen.push(offset);
        let Some((entries, next)) = read_table(source, tiff, offset) else {
            continue;
        };
        if seen.len() == 1 {
            found.orientation = orientation_in(source, tiff, &entries);
            found.colour = sensor::colour(source, tiff, &entries);
        }
        let entry = |tag: u16| entries.iter().find(|entry| entry.tag == tag);
        let mut number = |tag: u16| number_of(source, tiff, entry(tag)?);

        // A JPEG named outright.
        if let (Some(at), Some(length)) = (number(0x0201), number(0x0202)) {
            named.push((tiff.base.saturating_add(at), length));
        }
        // Panasonic's and Leica's name for the same thing.
        if let Some(whole) = entry(0x002E)
            && whole.kind == 7
            && let Some(place) = place_of(tiff, whole)
        {
            named.push((place, whole.count));
        }

        let compression = number(0x0103).unwrap_or(1);
        let width = number(0x0100);
        let height = number(0x0101);
        let sides = |width: Option<u64>, height: Option<u64>| {
            let width = u32::try_from(width?).ok().filter(|side| *side > 0)?;
            let height = u32::try_from(height?).ok().filter(|side| *side > 0)?;
            Some((width, height))
        };
        let pixels = |(width, height): (u32, u32)| u64::from(width) * u64::from(height);
        if let Some(size) = sides(width, height)
            && found
                .largest_table
                .is_none_or(|largest| pixels(size) > pixels(largest))
        {
            found.largest_table = Some(size);
        }
        // Panasonic and Leica: the sensor's edges, as top, left, bottom
        // and right, within which the photo lies.
        if tiff.panasonic
            && seen.len() == 1
            && let (Some(top), Some(left), Some(bottom), Some(right)) = (
                number(0x0004),
                number(0x0005),
                number(0x0006),
                number(0x0007),
            )
        {
            found.photo_part = sides(right.checked_sub(left), bottom.checked_sub(top));
        }
        let samples = number(0x0115).unwrap_or(1);
        let photometric = number(0x0106);
        let strips = (
            entry(0x0111).and_then(|entry| numbers_of(source, tiff, entry, sensor::MOST_STRIPS)),
            entry(0x0117).and_then(|entry| numbers_of(source, tiff, entry, sensor::MOST_STRIPS)),
        );
        if let (Some(offsets), Some(lengths)) = strips
            && !offsets.is_empty()
            && offsets.len() == lengths.len()
        {
            match compression {
                // A picture stored as one JPEG. (The sensor's record is
                // sometimes stored this way too, as a kind of JPEG that
                // is told apart when the candidates are looked at.)
                6 | 7 if offsets.len() == 1 => {
                    named.push((tiff.base.saturating_add(offsets[0]), lengths[0]));
                }
                1 if samples == 3 && photometric == Some(2) => {
                    let eight_bits = entry(0x0102)
                        .and_then(|entry| numbers_of(source, tiff, entry, 3))
                        .is_some_and(|bits| bits.iter().all(|bits| *bits == 8));
                    if eight_bits
                        && let Some(plain) =
                            plain_rows(tiff, &offsets, &lengths, width, height, Form::Rgb)
                    {
                        found.pictures.push(plain);
                    }
                }
                // Some phones store their small picture as brightness
                // and colour, a byte of each for every pixel. (They are
                // not to be believed about how many bits a number has;
                // the length of the rows says.)
                1 if samples == 3 && photometric == Some(6) => {
                    let every_pixel = entry(0x0212)
                        .and_then(|entry| numbers_of(source, tiff, entry, 2))
                        .is_none_or(|shared| shared.iter().all(|shared| *shared == 1));
                    if every_pixel
                        && let Some(plain) = plain_rows(
                            tiff,
                            &offsets,
                            &lengths,
                            width,
                            height,
                            Form::BrightnessAndColour,
                        )
                    {
                        found.pictures.push(plain);
                    }
                }
                // The sensor's record, written plainly.
                1 if samples == 1 && photometric == Some(32803) && found.sensor.is_none() => {
                    if let Some(size) = sides(width, height) {
                        found.sensor = sensor::record(source, tiff, &entries, &offsets, size);
                    }
                }
                _ => {}
            }
        }

        // Adobe's kind (DNG), and newer Sony files: the part of the
        // sensor's record that is the photo.
        if let Some(part) = entry(0xC620)
            && let Some(part) = fractions_of(source, tiff, part, 2)
            && let [width, height] = part[..]
            && width >= 1.0
            && height >= 1.0
            && width <= f64::from(u32::MAX)
            && height <= f64::from(u32::MAX)
        {
            let part = (width.round() as u32, height.round() as u32);
            if found
                .photo_part
                .is_none_or(|known| pixels(part) > pixels(known))
            {
                found.photo_part = Some(part);
            }
        }

        // Tables hanging off this one, then the one after it.
        if let Some(below) = entry(0x014A).and_then(|entry| numbers_of(source, tiff, entry, 16)) {
            waiting.extend(below);
        }
        waiting.push_back(next);
    }
}

/// A picture stored as plain rows of pixels in one unbroken stretch.
fn plain_rows(
    tiff: Tiff,
    offsets: &[u64],
    lengths: &[u64],
    width: Option<u64>,
    height: Option<u64>,
    form: Form,
) -> Option<Stored> {
    let width = u32::try_from(width?).ok().filter(|width| *width > 0)?;
    let height = u32::try_from(height?).ok().filter(|height| *height > 0)?;
    let mut total = 0u64;
    for (number, (offset, length)) in offsets.iter().zip(lengths).enumerate() {
        if number > 0 && offsets[0].checked_add(total)? != *offset {
            return None;
        }
        total = total.checked_add(*length)?;
    }
    let needed = u64::from(width) * u64::from(height) * 3;
    (total == needed && needed <= MOST_PLAIN_BYTES).then_some(Stored {
        offset: tiff.base.checked_add(offsets[0])?,
        length: needed,
        width,
        height,
        form,
        row_bytes: width * 3,
    })
}

/// Fujifilm: the heading says where the one stored JPEG is, and where a
/// short list of the sensor's particulars is.
fn read_fujifilm<R: Read + Seek>(source: &mut Source<'_, R>, start: &[u8], layout: &mut Layout) {
    if let (Some(offset), Some(length)) = (u32_at(start, 84, false), u32_at(start, 88, false)) {
        layout.named.push((u64::from(offset), u64::from(length)));
    }
    let Some(list_at) = u32_at(start, 92, false).map(u64::from) else {
        return;
    };
    let Some(count) = source
        .bytes(list_at, 4)
        .and_then(|bytes| u32_at(bytes, 0, false))
        .filter(|count| *count <= 256)
    else {
        return;
    };
    let mut at = list_at + 4;
    for _ in 0..count {
        let Some(heading) = source.bytes(at, 4).map(<[u8]>::to_vec) else {
            return;
        };
        let tag = u16_at(&heading, 0, false).unwrap_or(0);
        let length = u64::from(u16_at(&heading, 2, false).unwrap_or(0));
        // The size of the photo within the sensor's record: height, then
        // width.
        if tag == 0x0111
            && length >= 4
            && let Some(sides) = source.bytes(at + 4, 4)
            && let (Some(height), Some(width)) = (u16_at(sides, 0, false), u16_at(sides, 2, false))
            && width > 0
            && height > 0
        {
            layout.said.size = Some((u32::from(width), u32::from(height)));
            return;
        }
        at += 4 + length;
    }
}

/// Sigma: a list at the end of the file names each part.
fn read_sigma<R: Read + Seek>(
    source: &mut Source<'_, R>,
    start: &[u8],
    found: &mut Found,
    layout: &mut Layout,
) {
    // Width, height, and degrees turned clockwise. Newer cameras write a
    // longer heading, which puts them further in.
    let newer = u32_at(start, 4, true).is_some_and(|version| version >= 0x0004_0000);
    let at = if newer { 40 } else { 28 };
    if let (Some(width), Some(height)) = (u32_at(start, at, true), u32_at(start, at + 4, true))
        && width > 0
        && height > 0
    {
        layout.said.size = Some((width, height));
    }
    found.orientation = match u32_at(start, at + 8, true) {
        Some(0) => Some(1),
        Some(90) => Some(6),
        Some(180) => Some(3),
        Some(270) => Some(8),
        _ => None,
    };
    let Some(size) = source.size.checked_sub(4) else {
        return;
    };
    let Some(list_at) = source
        .bytes(size, 4)
        .and_then(|bytes| u32_at(bytes, 0, true))
        .map(u64::from)
    else {
        return;
    };
    let Some(heading) = source.bytes(list_at, 12).map(<[u8]>::to_vec) else {
        return;
    };
    let count = u32_at(&heading, 8, true).unwrap_or(0) as usize;
    if !heading.starts_with(b"SECd") || count == 0 || count > 256 {
        return;
    }
    let Some(list) = source.bytes(list_at + 12, count * 12).map(<[u8]>::to_vec) else {
        return;
    };
    for line in list.as_chunks::<12>().0 {
        let (Some(offset), Some(length)) = (u32_at(line, 0, true), u32_at(line, 4, true)) else {
            continue;
        };
        // A picture part has a heading of 28 bytes before the picture.
        if !matches!(&line[8..12], b"IMA2" | b"IMAG") || length <= 28 {
            continue;
        }
        let (offset, length) = (u64::from(offset), u64::from(length));
        // The heading: what the picture is for, how it is written, its
        // width and height, and how long each row is.
        let noted = |source: &mut Source<'_, R>, at: u64| {
            source
                .bytes(offset + at, 4)
                .and_then(|bytes| u32_at(bytes, 0, true))
        };
        let (Some(purpose), Some(written)) = (noted(source, 8), noted(source, 12)) else {
            continue;
        };
        match (purpose, written) {
            // A picture to look at, as a JPEG.
            (2, 18) => layout.named.push((offset + 28, length - 28)),
            // The same as plain rows of pixels, in the oldest cameras.
            (2, 3) => {
                let (Some(width), Some(height), Some(row_bytes)) =
                    (noted(source, 16), noted(source, 20), noted(source, 24))
                else {
                    continue;
                };
                let needed = u64::from(row_bytes) * u64::from(height);
                if width > 0
                    && height > 0
                    && u64::from(row_bytes) >= u64::from(width) * 3
                    && needed <= length - 28
                    && needed <= MOST_PLAIN_BYTES
                {
                    found.pictures.push(Stored {
                        offset: offset + 28,
                        length: needed,
                        width,
                        height,
                        form: Form::Rgb,
                        row_bytes,
                    });
                }
            }
            _ => {}
        }
    }
}

/// One box of a file laid out as boxes within boxes: its name, where its
/// contents start, and where it ends.
struct BoxAt {
    name: [u8; 4],
    contents: u64,
    end: u64,
}

fn box_at<R: Read + Seek>(source: &mut Source<'_, R>, at: u64, limit: u64) -> Option<BoxAt> {
    let heading = source.bytes(at, 8)?;
    let name: [u8; 4] = heading[4..8].try_into().ok()?;
    let (length, lead) = match u32_at(heading, 0, false)? {
        0 => (limit.checked_sub(at)?, 8),
        1 => (u64_at(source.bytes(at + 8, 8)?, 0, false)?, 16),
        length => (u64::from(length), 8),
    };
    let end = at.checked_add(length)?;
    (length >= lead && end <= limit).then_some(BoxAt {
        name,
        contents: at + lead,
        end,
    })
}

/// The first box called `name` among those between `from` and `to`.
fn find_box<R: Read + Seek>(
    source: &mut Source<'_, R>,
    name: &[u8; 4],
    mut from: u64,
    to: u64,
) -> Option<BoxAt> {
    for _ in 0..256 {
        let found = box_at(source, from, to)?;
        if &found.name == name {
            return Some(found);
        }
        from = found.end;
    }
    None
}

/// Canon's newest layout (CR3). Only which way up the camera was held is
/// read from the boxes; the stored pictures are found by searching, which
/// meets them near the start of the file.
fn read_canon_boxes<R: Read + Seek>(source: &mut Source<'_, R>, found: &mut Found) {
    let size = source.size;
    let Some(moov) = find_box(source, b"moov", 0, size) else {
        return;
    };
    // Canon's own box, under a long number in place of a name.
    let Some(canon) = find_box(source, b"uuid", moov.contents, moov.end) else {
        return;
    };
    let Some(notes) = find_box(source, b"CMT1", canon.contents + 16, canon.end) else {
        return;
    };
    let Some(start) = source.up_to(notes.contents, 16).map(<[u8]>::to_vec) else {
        return;
    };
    if let Some((tiff, first)) = tiff_header(&start, notes.contents)
        && let Some((entries, _)) = read_table(source, tiff, first)
    {
        found.orientation = orientation_in(source, tiff, &entries);
    }
}

/// Canon's oldest layout (CRW): lists within lists, each at the end of the
/// stretch it describes.
fn read_canon_heap<R: Read + Seek>(
    source: &mut Source<'_, R>,
    start: &[u8],
    found: &mut Found,
    layout: &mut Layout,
) {
    if !start.starts_with(b"II") {
        return;
    }
    let Some(heading) = u32_at(start, 2, true).map(u64::from) else {
        return;
    };
    // Stretches still to be read: where each starts and how long it is.
    let mut waiting = vec![(heading, source.size.saturating_sub(heading), 0u8)];
    let mut read = 0;
    while let Some((from, length, depth)) = waiting.pop() {
        read += 1;
        if read > 64 || length < 6 {
            break;
        }
        let Some(list_at) = source
            .bytes(from + length - 4, 4)
            .and_then(|bytes| u32_at(bytes, 0, true))
            .map(|offset| from + u64::from(offset))
        else {
            continue;
        };
        let Some(count) = source
            .bytes(list_at, 2)
            .and_then(|bytes| u16_at(bytes, 0, true))
            .map(usize::from)
        else {
            continue;
        };
        let Some(list) = source.bytes(list_at + 2, count * 10).map(<[u8]>::to_vec) else {
            continue;
        };
        for line in list.as_chunks::<10>().0 {
            let (Some(tag), Some(size), Some(offset)) = (
                u16_at(line, 0, true),
                u32_at(line, 2, true),
                u32_at(line, 6, true),
            ) else {
                continue;
            };
            // Short values sit in the list itself; none of those is wanted.
            if tag & 0xC000 != 0 {
                continue;
            }
            let (at, size) = (from + u64::from(offset), u64::from(size));
            match tag {
                // The full-sized JPEG and the small one.
                0x2007 | 0x2008 => layout.named.push((at, size)),
                // What the camera noted about the picture: width, height,
                // the shape of a pixel, then degrees turned clockwise.
                0x1810 => {
                    let Some(noted) = source.bytes(at, 16).map(<[u8]>::to_vec) else {
                        continue;
                    };
                    if let (Some(width), Some(height)) =
                        (u32_at(&noted, 0, true), u32_at(&noted, 4, true))
                        && width > 0
                        && height > 0
                    {
                        layout.said.size = Some((width, height));
                    }
                    found.orientation = match u32_at(&noted, 12, true) {
                        Some(0) => Some(1),
                        Some(90) => Some(6),
                        Some(180) => Some(3),
                        Some(270) => Some(8),
                        _ => found.orientation,
                    };
                }
                // When the photo was taken: seconds since 1970, by the
                // camera's own clock.
                0x180E => {
                    layout.said.taken = source
                        .bytes(at, 4)
                        .and_then(|bytes| u32_at(bytes, 0, true))
                        .filter(|seconds| *seconds > 0)
                        .and_then(|seconds| chrono::DateTime::from_timestamp(i64::from(seconds), 0))
                        .map(|moment| moment.naive_utc());
                }
                // The maker's name and the camera's, one after the other.
                0x080A => {
                    let Some(names) = source.up_to(at, size.min(128) as usize) else {
                        continue;
                    };
                    let mut names = names
                        .split(|byte| *byte == 0)
                        .map(|name| String::from_utf8_lossy(name).trim().to_owned())
                        .filter(|name| !name.is_empty());
                    layout.said.make = names.next();
                    layout.said.model = names.next();
                }
                // A list within this one.
                _ if matches!(tag & 0x3800, 0x2800 | 0x3000) && depth < 4 => {
                    waiting.push((at, size, depth + 1));
                }
                _ => {}
            }
        }
    }
}

/// Minolta (MRW): a row of named blocks, one of which is laid out as TIFF.
fn find_minolta_notes<R: Read + Seek>(source: &mut Source<'_, R>) -> Option<(Tiff, u64)> {
    let end = u64::from(u32_at(source.bytes(4, 4)?, 0, false)?) + 8;
    let mut at = 8u64;
    for _ in 0..32 {
        if at >= end {
            return None;
        }
        let heading = source.bytes(at, 8)?.to_vec();
        if &heading[..4] == b"\0TTW" {
            let start = source.up_to(at + 8, 16)?.to_vec();
            return tiff_header(&start, at + 8);
        }
        at += 8 + u64::from(u32_at(&heading, 4, false)?);
    }
    None
}

/// Minolta: the camera's private notes say where the picture for its
/// screen is. It is a JPEG, but for its first byte.
fn find_minolta_preview<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    first: u64,
) -> Option<(u64, u64)> {
    let (main, _) = read_table(source, tiff, first)?;
    let settings_at = number_of(source, tiff, main.iter().find(|entry| entry.tag == 0x8769)?)?;
    let (settings, _) = read_table(source, tiff, settings_at)?;
    let private = settings.iter().find(|entry| entry.tag == 0x927C)?;
    let private_at = place_of(tiff, private)?.checked_sub(tiff.base)?;
    let (private, _) = read_table(source, tiff, private_at)?;
    let entry = |tag: u16| private.iter().find(|entry| entry.tag == tag);
    // Older cameras keep the picture whole among the notes; newer ones
    // say where it starts and how long it is.
    if let Some(whole) = entry(0x0081)
        && let Some(place) = place_of(tiff, whole)
    {
        return Some((place, whole.count));
    }
    let start = number_of(source, tiff, entry(0x0088)?)?;
    let length = number_of(source, tiff, entry(0x0089)?)?;
    Some((tiff.base.checked_add(start)?, length))
}

/// The width and height of the JPEG that starts at `offset`, if it is a
/// JPEG of an ordinary kind. The sensor's record is sometimes stored as a
/// kind of JPEG that is no picture to look at; that kind is refused.
fn jpeg_frame<R: Read + Seek>(
    source: &mut Source<'_, R>,
    offset: u64,
    form: Form,
) -> Option<(u32, u32)> {
    let start = source.bytes(offset, 3)?;
    let first_is_right = start[0] == 0xFF || form == Form::JpegWithWrongStart;
    if !first_is_right || start[1..] != [0xD8, 0xFF] {
        return None;
    }
    let mut at = offset + 2;
    for _ in 0..512 {
        let heading = source.bytes(at, 4)?;
        if heading[0] != 0xFF {
            return None;
        }
        let marker = heading[1];
        let length = u64::from(u16::from_be_bytes([heading[2], heading[3]]));
        match marker {
            // Padding before a section's name.
            0xFF => {
                at += 1;
                continue;
            }
            // Sections with nothing in them.
            0x01 | 0xD0..=0xD8 => {
                at += 2;
                continue;
            }
            // The picture data, or the end, before any size was given.
            0x00 | 0xD9 | 0xDA => return None,
            _ => {}
        }
        if length < 2 {
            return None;
        }
        match marker {
            0xC0..=0xC2 => {
                let frame = source.bytes(at + 4, 6)?;
                let height = u32::from(u16::from_be_bytes([frame[1], frame[2]]));
                let width = u32::from(u16::from_be_bytes([frame[3], frame[4]]));
                let known_colours = matches!(frame[5], 1 | 3 | 4);
                return (frame[0] == 8 && width > 0 && height > 0 && known_colours)
                    .then_some((width, height));
            }
            // The other kinds of JPEG, the sensor's record among them.
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return None,
            _ => at += 2 + length,
        }
    }
    None
}

/// Where the JPEG that starts at `offset` ends.
fn jpeg_end<R: Read + Seek>(source: &mut Source<'_, R>, offset: u64) -> Option<u64> {
    // Section by section up to the picture data.
    let mut at = offset + 2;
    let mut sections = 0;
    loop {
        sections += 1;
        if sections > 1024 {
            return None;
        }
        let heading = source.bytes(at, 4)?;
        if heading[0] != 0xFF {
            return None;
        }
        let marker = heading[1];
        let length = u64::from(u16::from_be_bytes([heading[2], heading[3]]));
        match marker {
            0xFF => at += 1,
            0x01 | 0xD0..=0xD8 => at += 2,
            0xD9 => return Some(at + 2),
            0x00 => return None,
            _ if length < 2 => return None,
            0xDA => {
                at += 2 + length;
                break;
            }
            _ => at += 2 + length,
        }
    }
    // Through the picture data, in which 0xFF is always followed by zero
    // or by a restart mark. Anything else is a new section or the end.
    loop {
        if at - offset > LONGEST_JPEG {
            return None;
        }
        let part = source.ahead(at, 2)?;
        if part.len() < 2 {
            return None;
        }
        let Some(place) = memchr(0xFF, part) else {
            at += part.len() as u64;
            continue;
        };
        let Some(&marker) = part.get(place + 1) else {
            // The 0xFF is the last byte in hand: look again from it.
            at += place as u64;
            continue;
        };
        at += place as u64;
        match marker {
            0x00 | 0xD0..=0xD7 => at += 2,
            0xFF => at += 1,
            0xD9 => return Some(at + 2),
            _ => {
                let heading = source.bytes(at, 4)?;
                let length = u64::from(u16::from_be_bytes([heading[2], heading[3]]));
                if length < 2 {
                    return None;
                }
                at += 2 + length;
            }
        }
    }
}

/// Looks through the file from its start for JPEGs the tables did not
/// name, stopping at the first that is large enough.
fn search<R: Read + Seek>(source: &mut Source<'_, R>, found: &mut Found, at_least: u32) {
    let start_of_jpeg = memmem::Finder::new(&[0xFF, 0xD8, 0xFF]);
    let end = source.size.min(SEARCH_LIMIT);
    let mut at = 0u64;
    let mut starts = 0;
    while at + 3 <= end && starts < MOST_STARTS {
        let Some(part) = source.ahead(at, 3) else {
            return;
        };
        let Some(place) = start_of_jpeg.find(part) else {
            if part.len() < 3 {
                return;
            }
            // The last two bytes are looked at again with what follows.
            at += part.len() as u64 - 2;
            continue;
        };
        let start = at + place as u64;
        starts += 1;
        // One already known: on past it.
        if let Some(known) = found
            .pictures
            .iter()
            .find(|known| known.offset <= start && start < known.offset + known.length)
        {
            at = known.offset + known.length;
            continue;
        }
        let picture = jpeg_frame(source, start, Form::Jpeg).and_then(|(width, height)| {
            Some(Stored {
                offset: start,
                length: jpeg_end(source, start)? - start,
                width,
                height,
                form: Form::Jpeg,
                row_bytes: 0,
            })
        });
        match picture {
            Some(picture) => {
                at = start + picture.length;
                found.pictures.push(picture);
                if picture.long_side() >= at_least {
                    return;
                }
            }
            None => at = start + 2,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
