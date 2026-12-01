//! What the camera wrote down in a RAW file: when the photo was taken,
//! with what camera and settings, where, and how large it is.
//!
//! Most RAW files keep these notes in the same tables that say where the
//! stored pictures are. The few with a layout of their own say a little
//! in their own way, and the rest is in the notes of the JPEG stored
//! inside, which the camera fills in as it does for any JPEG.

use std::io::{self, Read, Seek};

use chrono::NaiveDateTime;

use super::{
    Entry, Found, Source, Tiff, fractions_of, number_of, numbers_of, read_layout, read_table,
    tiff_header,
};

/// The notes of one RAW file. Anything the file does not say is `None`.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Notes {
    /// When the photo was taken, as the camera's clock showed it.
    pub taken: Option<NaiveDateTime>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    /// Which way up the camera was held, 1 to 8.
    pub orientation: Option<u8>,
    pub exposure_s: Option<f64>,
    pub f_number: Option<f64>,
    pub iso: Option<u32>,
    pub focal_length_mm: Option<f64>,
    /// Degrees north and east.
    pub place: Option<(f64, f64)>,
    /// Width and height of the photo, before any turning.
    pub size: Option<(u32, u32)>,
}

impl Notes {
    /// Takes from `other` whatever is not known yet.
    fn fill_from(&mut self, other: Notes) {
        fn fill<T>(known: &mut Option<T>, other: Option<T>) {
            if known.is_none() {
                *known = other;
            }
        }
        fill(&mut self.taken, other.taken);
        fill(&mut self.make, other.make);
        fill(&mut self.model, other.model);
        fill(&mut self.lens, other.lens);
        fill(&mut self.orientation, other.orientation);
        fill(&mut self.exposure_s, other.exposure_s);
        fill(&mut self.f_number, other.f_number);
        fill(&mut self.iso, other.iso);
        fill(&mut self.focal_length_mm, other.focal_length_mm);
        fill(&mut self.place, other.place);
        fill(&mut self.size, other.size);
    }

    fn has_the_main_things(&self) -> bool {
        self.taken.is_some() && self.model.is_some() && self.orientation.is_some()
    }
}

/// A stored picture's own notes are looked at for this many of them.
const MOST_PICTURES_ASKED: usize = 4;
/// The size the camera wrote down is believed if it is at least this
/// share of the largest size the tables give, in hundredths. Some makers
/// write down the size of the stored JPEG there, which is far smaller.
const LEAST_SHARE_OF_SENSOR: u64 = 70;

/// Reads the notes of the RAW file `file`, which is `size` bytes long. A
/// file that cannot be understood gives empty notes; only the disk
/// failing is an error.
pub(crate) fn notes<R: Read + Seek>(file: &mut R, size: u64) -> io::Result<Notes> {
    let mut source = Source::new(file, size);
    let mut found = Found::default();
    let layout = read_layout(&mut source, &mut found);

    let mut notes = layout.said;
    // The size the camera wrote down among its settings, if it did.
    let mut written_size = None;
    if let Some((tiff, first)) = layout.tiff {
        let mut theirs = Notes::default();
        read_notes(&mut source, tiff, first, true, &mut theirs);
        written_size = theirs.size.take();
        notes.fill_from(theirs);
    }
    // The file's tables know better than any picture's notes which way
    // up the camera was held.
    if found.orientation.is_some() {
        notes.orientation = found.orientation;
    }

    let long_side = |(width, height): (u32, u32)| u64::from(width.max(height));
    let believable = |written: &(u32, u32)| {
        found.largest_table.is_none_or(|largest| {
            long_side(*written) * 100 >= long_side(largest) * LEAST_SHARE_OF_SENSOR
        })
    };
    if notes.size.is_none() {
        notes.size = found
            .photo_part
            .or(written_size.filter(believable))
            .or(found.largest_table);
    }

    // What is still missing may be in the notes of a stored JPEG.
    for (offset, _) in layout.named.iter().take(MOST_PICTURES_ASKED) {
        if notes.has_the_main_things() {
            break;
        }
        if let Some((tiff, first)) = notes_in_jpeg(&mut source, *offset) {
            let mut theirs = Notes::default();
            read_notes(&mut source, tiff, first, false, &mut theirs);
            // A stored picture's size is its own, not the photo's.
            theirs.size = None;
            notes.fill_from(theirs);
        }
    }

    match source.failed.take() {
        Some(error) => Err(error),
        None => Ok(notes),
    }
}

/// Reads notes laid out as TIFF that start at `start` in `file`, which is
/// `size` bytes long: the notes of a photo that keeps them as a JPEG
/// does, in a file of another kind.
pub(crate) fn notes_at<R: Read + Seek>(file: &mut R, size: u64, start: u64) -> io::Result<Notes> {
    let mut source = Source::new(file, size);
    let mut notes = Notes::default();
    if let Some(heading) = source.up_to(start, 16).map(<[u8]>::to_vec)
        && let Some((tiff, first)) = tiff_header(&heading, start)
    {
        read_notes(&mut source, tiff, first, false, &mut notes);
    }
    match source.failed.take() {
        Some(error) => Err(error),
        None => Ok(notes),
    }
}

/// Finds the notes inside the JPEG that starts at `offset`: they are laid
/// out as a small TIFF in one of its opening sections.
fn notes_in_jpeg<R: Read + Seek>(source: &mut Source<'_, R>, offset: u64) -> Option<(Tiff, u64)> {
    if source.bytes(offset, 3)? != [0xFF, 0xD8, 0xFF] {
        return None;
    }
    let mut at = offset + 2;
    for _ in 0..32 {
        let heading = source.bytes(at, 4)?;
        if heading[0] != 0xFF {
            return None;
        }
        let marker = heading[1];
        let length = u64::from(u16::from_be_bytes([heading[2], heading[3]]));
        match marker {
            0xFF => {
                at += 1;
                continue;
            }
            // The picture itself: the notes come before it or not at all.
            0x00 | 0xC0..=0xCF | 0xD0..=0xDA => return None,
            _ if length < 2 => return None,
            0xE1 if length >= 16 && source.bytes(at + 4, 6)? == b"Exif\0\0" => {
                let start = source.up_to(at + 10, 16)?.to_vec();
                return tiff_header(&start, at + 10);
            }
            _ => at += 2 + length,
        }
    }
    None
}

/// Reads the notes from tables laid out as TIFF, the first of which is
/// at `first`. `raw` says that they are a RAW file's own.
fn read_notes<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    first: u64,
    raw: bool,
    notes: &mut Notes,
) {
    let Some((main, _)) = read_table(source, tiff, first) else {
        return;
    };
    notes.make = text_of(source, tiff, &main, 0x010F);
    notes.model = text_of(source, tiff, &main, 0x0110);
    notes.orientation = whole_of(source, tiff, &main, 0x0112)
        .filter(|value| (1..=8).contains(value))
        .map(|value| value as u8);

    let table_at = |source: &mut Source<'_, R>, tag: u16| {
        let offset = whole_of(source, tiff, &main, tag)?;
        read_table(source, tiff, offset).map(|(entries, _)| entries)
    };
    if let Some(settings) = table_at(source, 0x8769) {
        read_settings(source, tiff, &settings, notes);
    }
    // Phones and some older cameras write their settings straight into
    // the first table.
    read_settings(source, tiff, &main, notes);
    // Some RAW files give only the one date, in the first table. Nothing
    // edits a RAW file, so it is the date the photo was taken. In any
    // other file it is the date of the last change, and is not used.
    if raw && notes.taken.is_none() {
        notes.taken = date_of(source, tiff, &main, 0x0132);
    }
    // Panasonic and Leica keep the sensitivity in the first table, under
    // a number of their own.
    if tiff.panasonic && notes.iso.is_none() {
        notes.iso = whole_of(source, tiff, &main, 0x0017)
            .filter(|iso| *iso > 0 && *iso != 65535)
            .and_then(|iso| u32::try_from(iso).ok());
    }
    if let Some(position) = table_at(source, 0x8825) {
        notes.place = place_in(source, tiff, &position);
    }
}

/// Reads the camera's settings for the photo from one table, leaving
/// alone whatever is known already.
fn read_settings<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    settings: &[Entry],
    notes: &mut Notes,
) {
    // The moment the shutter opened; failing that, the moment the
    // picture was stored.
    if notes.taken.is_none() {
        notes.taken = [0x9003, 0x9004]
            .into_iter()
            .find_map(|tag| date_of(source, tiff, settings, tag));
    }
    if notes.lens.is_none() {
        notes.lens = text_of(source, tiff, settings, 0xA434);
    }
    if notes.exposure_s.is_none() {
        notes.exposure_s = fraction_of(source, tiff, settings, 0x829A);
    }
    if notes.f_number.is_none() {
        notes.f_number = fraction_of(source, tiff, settings, 0x829D);
    }
    if notes.focal_length_mm.is_none() {
        notes.focal_length_mm = fraction_of(source, tiff, settings, 0x920A);
    }
    if notes.iso.is_none() {
        // Newer cameras, whose sensitivity no longer fits the old
        // number, write the most it can hold there and the true figure
        // beside it.
        notes.iso = [0x8827, 0x8832, 0x8831]
            .into_iter()
            .filter_map(|tag| whole_of(source, tiff, settings, tag))
            .find(|iso| *iso > 0 && *iso != 65535)
            .and_then(|iso| u32::try_from(iso).ok());
    }
    let side = |source: &mut Source<'_, R>, tag: u16| {
        whole_of(source, tiff, settings, tag)
            .and_then(|side| u32::try_from(side).ok())
            .filter(|side| *side > 0)
    };
    if notes.size.is_none()
        && let (Some(width), Some(height)) = (side(source, 0xA002), side(source, 0xA003))
    {
        notes.size = Some((width, height));
    }
}

fn entry_of(entries: &[Entry], tag: u16) -> Option<&Entry> {
    entries.iter().find(|entry| entry.tag == tag)
}

fn whole_of<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    entries: &[Entry],
    tag: u16,
) -> Option<u64> {
    let entry = entry_of(entries, tag)?;
    // Some cameras write a short list where one number is expected; the
    // first is the one meant.
    match entry.count {
        1 => number_of(source, tiff, entry),
        _ => numbers_of(source, tiff, entry, 8)?.first().copied(),
    }
}

fn fraction_of<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    entries: &[Entry],
    tag: u16,
) -> Option<f64> {
    let entry = entry_of(entries, tag)?;
    fractions_of(source, tiff, entry, 4)?
        .first()
        .copied()
        .filter(|value| value.is_finite() && *value > 0.0)
}

/// An entry's words, without the padding cameras add.
fn text_of<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    entries: &[Entry],
    tag: u16,
) -> Option<String> {
    let entry = entry_of(entries, tag).filter(|entry| entry.kind == 2)?;
    let letters = numbers_of(source, tiff, entry, 512)?;
    let letters: Vec<u8> = letters
        .into_iter()
        .map(|letter| letter as u8)
        .take_while(|letter| *letter != 0)
        .collect();
    let text = String::from_utf8_lossy(&letters).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// A date as cameras write it: `2024:05:17 14:03:59`.
fn date_of<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    entries: &[Entry],
    tag: u16,
) -> Option<NaiveDateTime> {
    let text = text_of(source, tiff, entries, tag)?;
    let text = text.get(..19)?;
    NaiveDateTime::parse_from_str(text, "%Y:%m:%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S"))
        .ok()
}

/// Where the photo was taken, from the table a camera with a receiver
/// fills in: degrees, minutes and seconds, and which side of the equator
/// and of Greenwich.
fn place_in<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    entries: &[Entry],
) -> Option<(f64, f64)> {
    let degrees = |source: &mut Source<'_, R>, side: u16, angle: u16, negative: char| {
        let side = text_of(source, tiff, entries, side)?;
        let parts = fractions_of(source, tiff, entry_of(entries, angle)?, 3)?;
        let [whole, minutes, seconds] = parts[..] else {
            return None;
        };
        let angle = whole + minutes / 60.0 + seconds / 3600.0;
        let negative = side
            .chars()
            .next()
            .is_some_and(|letter| letter.eq_ignore_ascii_case(&negative));
        angle
            .is_finite()
            .then_some(if negative { -angle } else { angle })
    };
    let latitude = degrees(source, 1, 2, 'S')?;
    let longitude = degrees(source, 3, 4, 'W')?;
    Some((latitude, longitude))
}
