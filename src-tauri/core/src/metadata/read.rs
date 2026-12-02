//! Reads the details stored inside one photo or video: the date taken, the
//! camera and its settings, where it was taken, and how large the picture
//! is (v1 plan, section 15).
//!
//! Only a small part of a file is ever read: a few megabytes at most,
//! whatever its size. That part is the start of nearly every file; a RAW
//! file or a video may keep its notes elsewhere and say where, and then
//! they are read from there. The file handed in has already been through
//! `disk`, so it is known to be on this computer.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};

use chrono::{FixedOffset, Local, TimeZone};
use nom_exif::{
    EntryValue, Exif, ExifDateTime, ExifTag, GPSInfo, MediaKind as FileKind, MediaParser,
    MediaSource, TrackInfo, TrackInfoTag,
};

use crate::media::{MediaKind, media_kind};
use crate::stills::{self, Kind};

/// The most that is read of one file while looking for the camera's notes.
/// They sit at the start of nearly every file, and where a video keeps them
/// at the end, the reader jumps there rather than reading its way across.
const MOST_READ_FOR_NOTES: u64 = 4 * 1024 * 1024;
/// The most that is read of one picture while looking for its size.
const MOST_READ_FOR_SIZE: u64 = 1024 * 1024;
/// A video camera whose clock was never set says 1904 or 1970.
const EARLIEST_VIDEO_DATE_MS: i64 = 365 * 24 * 60 * 60 * 1000;
/// Longer names than this are cut short. Real ones are a few dozen letters.
const LONGEST_NAME: usize = 120;

/// Where the date an item is sorted by came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DateSource {
    /// The date taken, written into a photo by the camera.
    Taken,
    /// The recording date written into a video.
    Recorded,
    /// The file's modified time, because the file holds no date of its own.
    Modified,
}

impl DateSource {
    pub(crate) fn as_index_value(self) -> i64 {
        match self {
            DateSource::Taken => 1,
            DateSource::Recorded => 2,
            DateSource::Modified => 3,
        }
    }

    pub(crate) fn from_index_value(value: i64) -> DateSource {
        match value {
            1 => DateSource::Taken,
            2 => DateSource::Recorded,
            _ => DateSource::Modified,
        }
    }
}

/// The time zone used where a file gives a moment rather than a time of
/// day: this computer's, or a fixed one so that tests give the same answer
/// everywhere.
#[derive(Debug, Clone, Copy)]
pub enum Zone {
    Computer,
    Fixed(FixedOffset),
}

impl Zone {
    /// Turns a moment (milliseconds since 1970, universal time) into the
    /// date and time of day a clock on the wall showed, counted in
    /// milliseconds the same way. Dates taken are kept like this because
    /// that is how cameras write them: with no time zone.
    pub fn wall_clock_ms(self, moment_ms: i64) -> i64 {
        match self {
            Zone::Computer => Local
                .timestamp_millis_opt(moment_ms)
                .single()
                .map_or(moment_ms, |local| {
                    local.naive_local().and_utc().timestamp_millis()
                }),
            Zone::Fixed(offset) => moment_ms + i64::from(offset.local_minus_utc()) * 1000,
        }
    }
}

/// What was found inside one file. Anything the file does not say is
/// `None`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileDetails {
    /// The date taken or recorded, as the clock on the wall showed it, and
    /// which of the two it is.
    pub date: Option<(i64, DateSource)>,
    /// Width and height as stored, before any turning.
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// The camera's note of which way up it was held, 1 to 8.
    pub orientation: Option<u8>,
    pub duration_ms: Option<u64>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub exposure_s: Option<f64>,
    pub f_number: Option<f64>,
    pub iso: Option<u32>,
    pub focal_length_mm: Option<f64>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

/// Reads files' details. One is kept by each thread that reads, because it
/// holds working room that is used again from one file to the next.
pub struct Reader {
    parser: MediaParser,
    /// How many bytes of the last file were read.
    #[cfg(test)]
    pub(crate) bytes_read: u64,
}

impl Default for Reader {
    fn default() -> Self {
        Reader {
            parser: MediaParser::new(),
            #[cfg(test)]
            bytes_read: 0,
        }
    }
}

impl Reader {
    /// Reads the details of one file. `name` is its file name, which says
    /// what kind of file to expect.
    ///
    /// A file that holds no details, or that cannot be understood, gives
    /// empty details: that is an answer, and the file is not read again.
    /// Only the disk failing is an error.
    pub fn read(&mut self, file: &File, name: &str, zone: Zone) -> io::Result<FileDetails> {
        let mut part = FirstPart::new(file);
        let details = read_details(&mut part, &mut self.parser, name, zone);
        #[cfg(test)]
        {
            self.bytes_read = part.taken;
        }
        details
    }
}

fn read_details(
    part: &mut FirstPart<'_>,
    parser: &mut MediaParser,
    name: &str,
    zone: Zone,
) -> io::Result<FileDetails> {
    let mut details = FileDetails::default();

    part.allow(MOST_READ_FOR_NOTES);
    read_notes(part, parser, zone, &mut details);
    part.failure()?;

    if has_extension(name, "raf") {
        // In Fujifilm's RAW files the size the camera wrote down is
        // that of the small preview, not of the photo. Better to show
        // none than the wrong one.
        details.width = None;
        details.height = None;
    }
    if media_kind(name) == Some(MediaKind::Photo) {
        part.allow(MOST_READ_FOR_SIZE);
        let length = part.seek(SeekFrom::End(0))?;
        part.seek(SeekFrom::Start(0))?;
        let mut start = [0u8; stills::START_BYTES];
        let mut read = 0;
        while read < start.len() {
            match part.read(&mut start[read..]) {
                Ok(0) | Err(_) => break,
                Ok(more) => read += more,
            }
        }
        part.failure()?;
        let kind = stills::kind_of(&start[..read], name);
        if kind == Kind::Raw {
            // A camera RAW file: its notes are read from the file's
            // own tables, which the general reader of notes follows
            // for only a few kinds of camera.
            part.allow(MOST_READ_FOR_NOTES);
            if let Ok(notes) = stills::raw::notes(part, length) {
                from_raw(notes, &mut details);
            }
            part.failure()?;
        }
        if kind == Kind::Heif && details.date.is_none() && details.camera_model.is_none() {
            // The general reader of notes misses those of some
            // phones. The file's own tables say where they are.
            part.allow(MOST_READ_FOR_NOTES);
            if let Some(notes) = notes_in_heif(part, length) {
                from_raw(notes, &mut details);
            }
            part.failure()?;
            part.allow(MOST_READ_FOR_SIZE);
        }
        if kind == Kind::Photoshop {
            // A Photoshop file saved from a photo keeps the camera's
            // notes.
            part.allow(MOST_READ_FOR_NOTES);
            if let Ok(Some(start)) = stills::psd::notes_place(part)
                && let Ok(notes) = stills::raw::notes_at(part, length, start)
            {
                from_raw(notes, &mut details);
                // Photoshop keeps the picture upright itself; a note
                // carried over from the camera is not to turn it again.
                details.orientation = None;
            }
            part.failure()?;
            part.allow(MOST_READ_FOR_SIZE);
        }
        if kind == Kind::JpegXl {
            part.allow(MOST_READ_FOR_NOTES);
            if let Some(start) = stills::jpeg_xl_notes_place(part, length)
                && let Ok(notes) = stills::raw::notes_at(part, length, start)
            {
                from_raw(notes, &mut details);
                // Which way up the picture goes is the picture's own to
                // say (it is asked just below), not the camera's notes'.
                details.orientation = None;
            }
            part.failure()?;
            part.allow(MOST_READ_FOR_SIZE);
        }
        if kind != Kind::Raw
            && let Some(size) = picture_size(part, kind, &start[..read], name, length)
        {
            // The picture itself was asked for its size, and its
            // answer wins over what the camera wrote down.
            details.width = Some(size.width);
            details.height = Some(size.height);
            if size.turned.is_some() {
                details.orientation = size.turned;
            }
        }
        part.failure()?;
    }
    Ok(details)
}

fn has_extension(name: &str, wanted: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case(wanted))
}

/// A file that can only be read up to a limit, and that remembers whether
/// the disk failed. The libraries that read the file's contents report a
/// disk failure and a muddled file alike; this tells them apart.
struct FirstPart<'a> {
    file: &'a File,
    left: u64,
    /// How many bytes have been read in all.
    #[cfg_attr(not(test), allow(dead_code))]
    taken: u64,
    failed: Option<(io::ErrorKind, Option<i32>)>,
}

impl<'a> FirstPart<'a> {
    fn new(file: &'a File) -> Self {
        FirstPart {
            file,
            left: 0,
            taken: 0,
            failed: None,
        }
    }

    fn allow(&mut self, bytes: u64) {
        self.left = bytes;
    }

    /// The disk failure met so far, if there was one.
    fn failure(&mut self) -> io::Result<()> {
        match self.failed.take() {
            None => Ok(()),
            // The system's own number is kept: it is how a refused download
            // is recognised (`disk::download_was_refused`).
            Some((_, Some(code))) => Err(io::Error::from_raw_os_error(code)),
            Some((kind, None)) => Err(io::Error::from(kind)),
        }
    }
}

impl Read for FirstPart<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 && !buffer.is_empty() {
            return Err(io::Error::other(
                "the details are not in the first part of the file",
            ));
        }
        let most = buffer.len().min(self.left.min(usize::MAX as u64) as usize);
        match self.file.read(&mut buffer[..most]) {
            Ok(count) => {
                self.left -= count as u64;
                self.taken += count as u64;
                Ok(count)
            }
            Err(error) => {
                if error.kind() != io::ErrorKind::Interrupted {
                    self.failed = Some((error.kind(), error.raw_os_error()));
                }
                Err(error)
            }
        }
    }
}

impl Seek for FirstPart<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to).inspect_err(|error| {
            self.failed = Some((error.kind(), error.raw_os_error()));
        })
    }
}

/// Fills in what the camera wrote down. A file with nothing written in it,
/// or of a kind that is not understood, leaves `details` as it was.
fn read_notes(
    part: &mut FirstPart<'_>,
    parser: &mut MediaParser,
    zone: Zone,
    details: &mut FileDetails,
) {
    let Ok(source) = MediaSource::seekable(part) else {
        return;
    };
    match source.kind() {
        FileKind::Image => {
            if let Ok(found) = parser.parse_exif(source) {
                from_photo(&found.into(), details);
            }
        }
        FileKind::Track => {
            if let Ok(found) = parser.parse_track(source) {
                from_video(&found, zone, details);
            }
        }
    }
}

fn from_photo(exif: &Exif, details: &mut FileDetails) {
    // The moment the shutter opened; failing that, the moment the picture
    // was stored. The "last changed" date is not used: editing moves it.
    details.date = [ExifTag::DateTimeOriginal, ExifTag::CreateDate]
        .into_iter()
        .find_map(|tag| exif.get(tag)?.as_datetime())
        .map(|date| (wall_clock_of(date), DateSource::Taken));

    let number = |tag: ExifTag| {
        first_number(exif.get(tag)?).filter(|value| value.is_finite() && *value > 0.0)
    };
    let whole = |tag: ExifTag| {
        number(tag)
            .filter(|value| *value <= f64::from(u32::MAX))
            .map(|value| value.round() as u32)
    };
    let text = |tag: ExifTag| tidy(exif.get(tag)?.as_str()?);

    details.camera_make = text(ExifTag::Make);
    details.camera_model = text(ExifTag::Model);
    details.lens = text(ExifTag::LensModel);
    details.exposure_s = number(ExifTag::ExposureTime);
    details.f_number = number(ExifTag::FNumber);
    details.iso = whole(ExifTag::ISOSpeedRatings);
    details.focal_length_mm = number(ExifTag::FocalLength);
    details.orientation = whole(ExifTag::Orientation)
        .filter(|value| (1..=8).contains(value))
        .map(|value| value as u8);
    // The size the camera wrote down. For the common formats the picture
    // itself is asked afterwards, and its answer wins.
    if let (Some(width), Some(height)) = (
        whole(ExifTag::ExifImageWidth),
        whole(ExifTag::ExifImageHeight),
    ) {
        details.width = Some(width);
        details.height = Some(height);
    }
    place(exif.gps_info(), details);
}

fn from_video(track: &TrackInfo, zone: Zone, details: &mut FileDetails) {
    details.date = track
        .get(TrackInfoTag::CreateDate)
        .and_then(EntryValue::as_datetime)
        .and_then(|date| match date {
            // Most video files give the moment in universal time. A clock
            // on the wall here showed this computer's time.
            ExifDateTime::Aware(moment) if moment.offset().local_minus_utc() == 0 => {
                let moment_ms = moment.timestamp_millis();
                (moment_ms >= EARLIEST_VIDEO_DATE_MS).then(|| zone.wall_clock_ms(moment_ms))
            }
            // Others, iPhones among them, also say what the clock showed
            // where the video was recorded.
            other => Some(wall_clock_of(other)),
        })
        .map(|date| (date, DateSource::Recorded));

    details.duration_ms = track
        .get(TrackInfoTag::DurationMs)
        .and_then(EntryValue::as_u64)
        .filter(|duration| *duration > 0);
    let side = |tag: TrackInfoTag| {
        track
            .get(tag)
            .and_then(EntryValue::as_u32)
            .filter(|side| *side > 0)
    };
    if let (Some(width), Some(height)) = (side(TrackInfoTag::Width), side(TrackInfoTag::Height)) {
        details.width = Some(width);
        details.height = Some(height);
    }
    let text = |tag: TrackInfoTag| tidy(track.get(tag)?.as_str()?);
    details.camera_make = text(TrackInfoTag::Make);
    details.camera_model = text(TrackInfoTag::Model);
    place(track.gps_info(), details);
}

fn wall_clock_of(date: ExifDateTime) -> i64 {
    date.into_naive().and_utc().timestamp_millis()
}

/// A value as a number, whichever way the file wrote it. Some cameras write
/// a short list where one number is expected; the first is the one meant.
fn first_number(value: &EntryValue) -> Option<f64> {
    value
        .try_as_float()
        .or_else(|| value.as_u16_slice()?.first().map(|first| f64::from(*first)))
        .or_else(|| value.as_u32_slice()?.first().map(|first| f64::from(*first)))
        .or_else(|| value.as_urational_slice()?.first()?.to_f64())
}

/// A name without the padding cameras add, or `None` if nothing is left.
fn tidy(text: &str) -> Option<String> {
    let text = text.trim_matches(|character: char| character.is_whitespace() || character == '\0');
    if text.is_empty() {
        return None;
    }
    Some(
        text.chars()
            .filter(|character| !character.is_control())
            .take(LONGEST_NAME)
            .collect(),
    )
}

fn place(gps: Option<&GPSInfo>, details: &mut FileDetails) {
    let Some(gps) = gps else {
        return;
    };
    let (Some(latitude), Some(longitude)) = (gps.latitude_decimal(), gps.longitude_decimal())
    else {
        return;
    };
    place_at(latitude, longitude, details);
}

fn place_at(latitude: f64, longitude: f64, details: &mut FileDetails) {
    let on_the_globe = latitude.abs() <= 90.0 && longitude.abs() <= 180.0;
    // A camera that never found its position writes zeros.
    let nowhere = latitude == 0.0 && longitude == 0.0;
    if on_the_globe && !nowhere {
        // To the nearest ten centimetres, which is finer than any camera
        // knows, and tidier than the long fractions the sums leave.
        let rounded = |degrees: f64| (degrees * 1e6).round() / 1e6;
        details.latitude = Some(rounded(latitude));
        details.longitude = Some(rounded(longitude));
    }
}

/// The camera's notes in an iPhone photo, a camera's HEIF or an AVIF.
/// They are laid out as in a JPEG, after four bytes that say how far on
/// they start.
fn notes_in_heif(part: &mut FirstPart<'_>, length: u64) -> Option<stills::raw::Notes> {
    let (at, _) = stills::heif::read(part, length).ok()??.notes?;
    let mut lead = [0u8; 4];
    part.seek(SeekFrom::Start(at)).ok()?;
    part.read_exact(&mut lead).ok()?;
    let start = at
        .checked_add(4)?
        .checked_add(u64::from(u32::from_be_bytes(lead)))?;
    stills::raw::notes_at(part, length, start).ok()
}

/// Fills in what a camera RAW file's own tables say, where the general
/// reader of notes found nothing. Which way up the camera was held and
/// the photo's size are taken from the tables whatever was found before:
/// the thumbnail is turned by the same tables, and the size the general
/// reader finds in a RAW file is often that of the small picture stored
/// inside.
fn from_raw(notes: stills::raw::Notes, details: &mut FileDetails) {
    fn fill<T>(known: &mut Option<T>, other: Option<T>) {
        if known.is_none() {
            *known = other;
        }
    }
    let text = |text: Option<String>| text.as_deref().and_then(tidy);
    fill(
        &mut details.date,
        notes
            .taken
            .map(|taken| (taken.and_utc().timestamp_millis(), DateSource::Taken)),
    );
    fill(&mut details.camera_make, text(notes.make));
    fill(&mut details.camera_model, text(notes.model));
    fill(&mut details.lens, text(notes.lens));
    fill(&mut details.exposure_s, notes.exposure_s);
    fill(&mut details.f_number, notes.f_number);
    fill(&mut details.iso, notes.iso);
    fill(&mut details.focal_length_mm, notes.focal_length_mm);
    if notes.orientation.is_some() {
        details.orientation = notes.orientation;
    }
    if let Some((width, height)) = notes.size {
        details.width = Some(width);
        details.height = Some(height);
    }
    if details.latitude.is_none()
        && let Some((latitude, longitude)) = notes.place
    {
        place_at(latitude, longitude, details);
    }
}

/// Width and height of a picture as stored, before any turning, read
/// from its opening lines without reading the picture itself. `None` for
/// a kind that does not say so plainly.
fn picture_size(
    part: &mut FirstPart<'_>,
    kind: Kind,
    start: &[u8],
    name: &str,
    length: u64,
) -> Option<stills::Size> {
    part.seek(SeekFrom::Start(0)).ok()?;
    let mut reader = BufReader::new(part);

    let plain = |(width, height): (u32, u32)| stills::Size {
        width,
        height,
        turned: None,
    };
    match kind {
        Kind::Jpeg => {
            // Not left to the picture library, which would read the whole
            // file to answer.
            reader.seek(SeekFrom::Start(2)).ok()?;
            jpeg_size(&mut reader).map(plain)
        }
        Kind::Library(format) => image::ImageReader::with_format(reader, format)
            .into_dimensions()
            .ok()
            .map(plain),
        Kind::Heif => {
            // The file's own word on how the picture is turned is what
            // counts, whatever the camera's notes say beside it.
            let described = stills::heif::read(&mut reader, length).ok()??;
            Some(stills::Size {
                width: described.width,
                height: described.height,
                turned: Some(described.orientation()),
            })
        }
        Kind::Photoshop => {
            let header = stills::psd::header(start)?;
            Some(plain((header.width, header.height)))
        }
        Kind::JpegXl => stills::jpeg_xl_size(&mut reader, length),
        // A drawing's size is in its own units, not in pixels, and is not
        // asked for here. The thumbnail is the picture that is shown.
        Kind::Pdf | Kind::Svg => None,
        Kind::Other => stills::jpeg_2000_size(&mut reader, length)
            .or_else(|| stills::size_in_heading(&mut reader, start, name))
            .map(plain),
        Kind::Raw => None,
    }
}

/// The size of a JPEG, which is written just before the picture data.
/// Everything ahead of it is stepped over, not read.
fn jpeg_size<R: Read + Seek>(reader: &mut BufReader<R>) -> Option<(u32, u32)> {
    loop {
        let mut byte = [0u8; 1];
        reader.read_exact(&mut byte).ok()?;
        if byte[0] != 0xFF {
            return None;
        }
        // Any number of 0xFF bytes may come before a section's name.
        let mut marker = 0xFF;
        while marker == 0xFF {
            reader.read_exact(&mut byte).ok()?;
            marker = byte[0];
        }
        match marker {
            // Sections with nothing in them.
            0x01 | 0xD0..=0xD8 => continue,
            // The picture data, or the end, with no size before it.
            0x00 | 0xD9 | 0xDA => return None,
            _ => {}
        }
        let mut length = [0u8; 2];
        reader.read_exact(&mut length).ok()?;
        let length = u16::from_be_bytes(length);
        if length < 2 {
            return None;
        }
        let holds_the_size =
            (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if holds_the_size {
            let mut frame = [0u8; 5];
            reader.read_exact(&mut frame).ok()?;
            let height = u32::from(u16::from_be_bytes([frame[1], frame[2]]));
            let width = u32::from(u16::from_be_bytes([frame[3], frame[4]]));
            return (width > 0 && height > 0).then_some((width, height));
        }
        reader.seek_relative(i64::from(length) - 2).ok()?;
    }
}
