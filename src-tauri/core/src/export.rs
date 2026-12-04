//! Writes a smaller JPEG copy of a photo into a folder the person picked.
//! The original is only read. A name that is already in the folder is left
//! alone.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use rusqlite::OptionalExtension;
use serde::Serialize;

use crate::Result;
use crate::moves;

struct Pending {
    source: Source,
    folder_id: i64,
}

/// One selected item, as far as an export needs to know.
#[derive(Debug, Clone)]
pub struct Source {
    pub id: i64,
    pub name: String,
    pub path: PathBuf,
    pub video: bool,
    /// A short `.mov` that belongs with a still, or is short enough to be
    /// the movie half of an iPhone Live Photo. Exported as a JPEG of one
    /// frame. A longer video stays skipped.
    pub live_photo: bool,
    /// A still with the same name is already listed in this folder.
    /// The still is not opened to find that out.
    pub paired: bool,
    /// How long a video lasts, when the index already knows.
    pub duration_ms: Option<i64>,
    pub date_ms: Option<i64>,
    pub shown: Option<u8>,
    pub offline: bool,
}

/// A Live Photo movie the export window can offer a frame for.
/// Nothing here was learned by opening the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LivePhoto {
    pub id: u32,
    pub name: String,
    pub duration_ms: Option<i64>,
    /// The furthest moment the window may choose, in milliseconds.
    /// A length the index does not know yet stays within the 8 seconds
    /// that mark a short movie.
    pub max_ms: i64,
    pub offline: bool,
    pub paired: bool,
}

/// What an export does with one selected item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportAction {
    /// The photo, fitted to the longest side.
    Photo,
    /// One frame of a Live Photo movie, this far from the start.
    Frame { at_ms: u64 },
    /// Left as it was: an ordinary video, a file that is online only,
    /// or a still whose movie frame is the copy.
    Skip,
}

/// The selected items, in the order they were given.
pub fn sources(index: &crate::index::Index, ids: &[i64]) -> Result<Vec<Source>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let list = ids
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT items.id, items.name, items.kind, items.date_ms, items.orientation,
                items.orientation_kept, items.duration_ms, items.folder_id,
                folders.rel_path, library_folders.path, library_folders.offline
         FROM items
         JOIN folders ON folders.id = items.folder_id
         JOIN library_folders ON library_folders.id = folders.library_folder_id
         WHERE items.id IN ({list})"
    );
    let found = index.read(|connection| {
        let mut query = connection.prepare(&sql)?;
        let rows = query
            .query_map([], |row| {
                let name: String = row.get(1)?;
                let folder_id: i64 = row.get(7)?;
                let mut path = moves::under(&row.get::<_, String>(9)?, &row.get::<_, String>(8)?);
                path.push(&name);
                let shown = if row.get::<_, i64>(5)? == 0 {
                    None
                } else {
                    row.get::<_, Option<i64>>(4)?
                        .and_then(|value| u8::try_from(value).ok())
                        .filter(|value| (1..=8).contains(value))
                };
                Ok(Pending {
                    source: Source {
                        id: row.get(0)?,
                        name,
                        path,
                        video: row.get::<_, i64>(2)? != 0,
                        live_photo: false,
                        paired: false,
                        duration_ms: row.get(6)?,
                        date_ms: row.get(3)?,
                        shown,
                        offline: row.get::<_, i64>(10)? != 0,
                    },
                    folder_id,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for mut pending in rows {
            if pending.source.video {
                let paired = paired_still(connection, pending.folder_id, &pending.source.name)?;
                pending.source.paired = paired;
                pending.source.live_photo =
                    live_photo_movie(&pending.source.name, pending.source.duration_ms, paired);
            }
            out.push((pending.source.id, pending.source));
        }
        Ok(out)
    })?;
    let by_id: std::collections::HashMap<i64, Source> = found.into_iter().collect();
    Ok(ids.iter().filter_map(|id| by_id.get(id).cloned()).collect())
}

/// What one exported copy did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    pub name: String,
    pub saved: bool,
    pub reason: Option<String>,
}

/// Writes `jpeg` into `directory` as `name`. A file already there is left
/// alone. When `date_ms` is set, the copy carries that date: in the file's
/// note, and as the time the file was last changed.
pub fn write_copy(
    directory: &Path,
    name: &str,
    jpeg: &[u8],
    date_ms: Option<i64>,
) -> Result<ExportFile> {
    if !moves::folder_name_ok(name) {
        return Ok(ExportFile {
            name: name.to_owned(),
            saved: false,
            reason: Some("That name cannot be used.".to_owned()),
        });
    }
    let destination = directory.join(name);
    if moves::occupied(&destination) {
        return Ok(ExportFile {
            name: name.to_owned(),
            saved: false,
            reason: Some(format!("A file named {name} is already there.")),
        });
    }
    let bytes = match date_ms {
        Some(date) => with_date(jpeg, date),
        None => jpeg.to_vec(),
    };
    let temporary = directory.join(format!("{name}.lightfolder-unfinished"));
    let mut file = File::create(&temporary).map_err(crate::Error::Io)?;
    file.write_all(&bytes).map_err(crate::Error::Io)?;
    file.sync_all().map_err(crate::Error::Io)?;
    if let Some(date) = date_ms
        && let Some(when) = date_ms_to_time(date)
    {
        let _ = file.set_modified(when);
    }
    drop(file);
    let written = fs::read(&temporary).map_err(crate::Error::Io)?;
    if written != bytes {
        let _ = fs::remove_file(&temporary);
        return Ok(ExportFile {
            name: name.to_owned(),
            saved: false,
            reason: Some("The copy could not be written.".to_owned()),
        });
    }
    if moves::occupied(&destination) {
        let _ = fs::remove_file(&temporary);
        return Ok(ExportFile {
            name: name.to_owned(),
            saved: false,
            reason: Some(format!("A file named {name} is already there.")),
        });
    }
    fs::rename(&temporary, &destination).map_err(crate::Error::Io)?;
    Ok(ExportFile {
        name: name.to_owned(),
        saved: true,
        reason: None,
    })
}

/// `photo.png` becomes `photo.jpg`. A file with no ending stays, plus `.jpg`.
pub fn jpeg_name(name: &str) -> String {
    let stem = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    };
    format!("{stem}.jpg")
}

/// A Live Photo movie is at most this long. A longer `.mov` is an ordinary
/// video and is not turned into a still.
const LIVE_PHOTO_MS: i64 = 8_000;

/// Whether `name` is a `.mov` that should be exported as a JPEG of one
/// frame. `paired_still` means a photo with the same name, apart from
/// the ending, is already in that folder. A short `.mov` counts even
/// when that photo was not found. Which moment is written is chosen
/// separately (`frame_instant`).
pub fn live_photo_movie(name: &str, duration_ms: Option<i64>, paired_still: bool) -> bool {
    let mov = std::path::Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mov"));
    if !mov {
        return false;
    }
    if paired_still {
        return true;
    }
    matches!(duration_ms, Some(ms) if (1..=LIVE_PHOTO_MS).contains(&ms))
}

/// The movie, as the export window lists it. `None` when it is not a
/// Live Photo movie, or its number does not fit the grid's item numbers.
pub fn live_photo_of(source: &Source) -> Option<LivePhoto> {
    if !source.live_photo {
        return None;
    }
    let id = u32::try_from(source.id).ok()?;
    Some(LivePhoto {
        id,
        name: source.name.clone(),
        duration_ms: source.duration_ms,
        max_ms: source
            .duration_ms
            .filter(|ms| *ms > 0)
            .unwrap_or(LIVE_PHOTO_MS),
        offline: source.offline,
        paired: source.paired,
    })
}

/// How far into the movie the chosen frame is. A moment past the end, or
/// past 8 seconds when the length is not known yet, is brought back.
/// The opening frame is 0.
pub fn frame_instant(at_ms: u64, duration_ms: Option<i64>) -> u64 {
    let cap = duration_ms
        .filter(|ms| *ms > 0)
        .map(|ms| ms as u64)
        .unwrap_or(LIVE_PHOTO_MS as u64);
    at_ms.min(cap)
}

/// The folder plus the name, apart from the ending, so a still and its
/// movie count as one pair. Two folders can each hold an `IMG_7330`.
pub fn pair_key(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let folder = path
        .parent()
        .map(|folder| folder.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    format!("{folder}\0{}", stem_of(&name).to_ascii_lowercase())
}

/// What to write for `source`. `movie_frame_saved` means the movie of this
/// pair already produced the JPEG, so the still is not written as well.
pub fn action(source: &Source, at_ms: Option<u64>, movie_frame_saved: bool) -> ExportAction {
    if source.offline || (source.video && !source.live_photo) {
        return ExportAction::Skip;
    }
    if source.live_photo {
        return ExportAction::Frame {
            at_ms: frame_instant(at_ms.unwrap_or(0), source.duration_ms),
        };
    }
    if movie_frame_saved {
        return ExportAction::Skip;
    }
    ExportAction::Photo
}

/// JPEG bytes as base64, so the window can show a frame without a second
/// way of fetching pictures.
pub fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut index = 0;
    while index + 3 <= bytes.len() {
        let n = (u32::from(bytes[index]) << 16)
            | (u32::from(bytes[index + 1]) << 8)
            | u32::from(bytes[index + 2]);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
        index += 3;
    }
    match bytes.len() - index {
        1 => {
            let n = u32::from(bytes[index]) << 16;
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = (u32::from(bytes[index]) << 16) | (u32::from(bytes[index + 1]) << 8);
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

fn stem_of(name: &str) -> &str {
    match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    }
}

/// Whether this folder already lists a still photo with the same name.
/// The photo is not opened.
fn paired_still(
    connection: &rusqlite::Connection,
    folder_id: i64,
    video_name: &str,
) -> rusqlite::Result<bool> {
    let stem = stem_of(video_name);
    let mut query = connection.prepare_cached(
        "SELECT 1 FROM items
         WHERE folder_id = ?1 AND kind = 0 AND (
            lower(name) = lower(?2) || '.jpg' OR lower(name) = lower(?2) || '.jpeg'
            OR lower(name) = lower(?2) || '.heic' OR lower(name) = lower(?2) || '.heif'
            OR lower(name) = lower(?2) || '.png' OR lower(name) = lower(?2) || '.tif'
            OR lower(name) = lower(?2) || '.tiff'
         ) LIMIT 1",
    )?;
    query
        .query_row(rusqlite::params![folder_id, stem], |_| Ok(()))
        .optional()
        .map(|found| found.is_some())
}

/// The sentence before anything is written.
pub fn sentence(photos: u32, videos: u32, side: u32, quality: u8) -> String {
    let mut text = if photos == 1 {
        format!("Export 1 photo as a JPEG, longest side {side}, quality {quality}.")
    } else {
        format!("Export {photos} photos as JPEG, longest side {side}, quality {quality}.")
    };
    if videos == 1 {
        text.push_str(" 1 video will be skipped.");
    } else if videos > 1 {
        text.push_str(&format!(" {videos} videos will be skipped."));
    }
    text.push_str(" A name already in the folder is left as it is. The originals are not changed.");
    text
}

fn with_date(jpeg: &[u8], date_ms: i64) -> Vec<u8> {
    let Some(text) = date_text(date_ms) else {
        return jpeg.to_vec();
    };
    if jpeg.len() < 2 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return jpeg.to_vec();
    }
    let note = exif_date(&text);
    let mut out = Vec::with_capacity(jpeg.len() + note.len() + 4);
    out.extend_from_slice(&jpeg[..2]);
    out.extend_from_slice(&[0xFF, 0xE1]);
    let length = note.len() + 2;
    out.extend_from_slice(&(length as u16).to_be_bytes());
    out.extend_from_slice(&note);
    out.extend_from_slice(&jpeg[2..]);
    out
}

fn date_text(date_ms: i64) -> Option<String> {
    let moment = chrono::DateTime::from_timestamp_millis(date_ms)?;
    Some(moment.format("%Y:%m:%d %H:%M:%S").to_string())
}

fn date_ms_to_time(date_ms: i64) -> Option<std::time::SystemTime> {
    if date_ms < 0 {
        return None;
    }
    UNIX_EPOCH.checked_add(Duration::from_millis(date_ms as u64))
}

/// A camera note holding the date, and nothing else.
fn exif_date(text: &str) -> Vec<u8> {
    let mut ascii = text.as_bytes().to_vec();
    ascii.truncate(19);
    ascii.push(0);
    while ascii.len() < 20 {
        ascii.push(0);
    }
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II*\0");
    tiff.extend_from_slice(&8u32.to_le_bytes());
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x0132u16.to_le_bytes());
    tiff.extend_from_slice(&2u16.to_le_bytes());
    tiff.extend_from_slice(&20u32.to_le_bytes());
    let string_at = 8 + 2 + 12 + 4;
    tiff.extend_from_slice(&(string_at as u32).to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes());
    tiff.extend_from_slice(&ascii);
    let mut note = Vec::new();
    note.extend_from_slice(b"Exif\0\0");
    note.extend_from_slice(&tiff);
    note
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_carries_the_date_and_a_second_one_is_left() {
        let directory = tempfile::tempdir().unwrap();
        let jpeg = [0xFF, 0xD8, 0xFF, 0xD9];
        let date = chrono::NaiveDate::from_ymd_opt(2019, 3, 12)
            .unwrap()
            .and_hms_opt(15, 4, 5)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let saved = write_copy(directory.path(), "holiday.jpg", &jpeg, Some(date)).unwrap();
        assert!(saved.saved, "{saved:?}");
        let bytes = fs::read(directory.path().join("holiday.jpg")).unwrap();
        assert!(
            bytes
                .windows(19)
                .any(|window| window == b"2019:03:12 15:04:05")
        );
        assert_ne!(bytes, jpeg);
        let again = write_copy(directory.path(), "holiday.jpg", &jpeg, Some(date)).unwrap();
        assert!(!again.saved);
        assert_eq!(
            fs::read(directory.path().join("holiday.jpg")).unwrap(),
            bytes
        );
    }

    #[test]
    fn a_png_is_named_as_a_jpeg() {
        assert_eq!(jpeg_name("scan.png"), "scan.jpg");
        assert_eq!(jpeg_name("camera.JPG"), "camera.jpg");
        assert!(live_photo_movie(
            "2024-03-25_00-58-13_IMG_7330.MOV",
            Some(3_000),
            true
        ));
        assert!(live_photo_movie("IMG_7330.mov", Some(2_500), false));
        assert!(!live_photo_movie("holiday.MOV", Some(60_000), false));
        assert!(!live_photo_movie("holiday.MOV", None, false));
        assert!(live_photo_movie("IMG_7330.MOV", None, true));
        assert!(!live_photo_movie("IMG_7330.mp4", Some(2_000), true));
        assert_eq!(
            sentence(2, 1, 1600, 90),
            "Export 2 photos as JPEG, longest side 1600, quality 90. 1 video will be skipped. A name already in the folder is left as it is. The originals are not changed."
        );
    }

    #[test]
    fn the_chosen_moment_stays_inside_the_movie() {
        assert_eq!(frame_instant(1_500, Some(3_000)), 1_500);
        assert_eq!(frame_instant(0, Some(3_000)), 0);
        assert_eq!(frame_instant(9_000, Some(3_000)), 3_000);
        assert_eq!(frame_instant(9_000, None), 8_000);
        assert_eq!(frame_instant(4_000, Some(60_000)), 4_000);
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"h"), "aA==");
        assert_eq!(base64(b"hi"), "aGk=");
        assert_eq!(base64(b"hello"), "aGVsbG8=");
    }

    #[test]
    fn a_still_is_not_written_when_its_movie_frame_was() {
        let movie = source("IMG_7330.MOV", true, true, false, Some(3_000));
        let still = source("IMG_7330.HEIC", false, false, false, None);
        assert_eq!(pair_key(&movie.path), pair_key(&still.path));
        assert_eq!(
            action(&movie, Some(1_500), false),
            ExportAction::Frame { at_ms: 1_500 }
        );
        assert_eq!(action(&still, None, true), ExportAction::Skip);
        assert_eq!(action(&still, None, false), ExportAction::Photo);
        let ordinary = source("holiday.MOV", true, false, false, Some(60_000));
        assert_eq!(action(&ordinary, Some(1_500), false), ExportAction::Skip);
        let away = source("IMG_7330.MOV", true, true, true, Some(3_000));
        assert_eq!(action(&away, Some(1_500), false), ExportAction::Skip);
    }

    #[test]
    fn a_pair_is_recognised_from_the_index_without_opening_a_file() {
        // The files are not on disk. Telling a Live Photo from an ordinary
        // video looks only at names and lengths already listed.
        let scratch = tempfile::tempdir().unwrap();
        let index = crate::index::Index::open(&scratch.path().join("index.db")).unwrap();
        let root = scratch.path().join("Photos").display().to_string();
        index
            .write(move |transaction| {
                transaction.execute(
                    "INSERT INTO library_folders (path, added_at_ms) VALUES (?1, 0)",
                    [root],
                )?;
                let library_id = transaction.last_insert_rowid();
                transaction.execute(
                    "INSERT INTO folders (library_folder_id, rel_path, item_count) VALUES (?1, '', 6)",
                    [library_id],
                )?;
                for (name, kind, duration) in [
                    ("IMG_7330.HEIC", 0, None),
                    ("IMG_7330.MOV", 1, None),
                    ("img_9.heic", 0, None),
                    ("IMG_9.MOV", 1, Some(2_500_i64)),
                    ("clip.MOV", 1, Some(2_000)),
                    ("holiday.MOV", 1, Some(60_000)),
                    ("IMG_1.HEIC", 0, None),
                    ("IMG_1.mp4", 1, Some(2_000)),
                ] {
                    transaction.execute(
                        "INSERT INTO items (folder_id, name, kind, size, modified_ns, duration_ms)
                         SELECT id, ?1, ?2, 1, 0, ?3 FROM folders",
                        rusqlite::params![name, kind, duration],
                    )?;
                }
                Ok(())
            })
            .unwrap();
        let ids: Vec<i64> = index
            .read(|connection| {
                let mut query = connection.prepare("SELECT id FROM items ORDER BY id")?;
                let rows = query
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .unwrap();
        let found = sources(&index, &ids).unwrap();
        let live = |name: &str| {
            found
                .iter()
                .find(|source| source.name == name)
                .map(|source| source.live_photo)
                .unwrap()
        };
        assert!(
            live("IMG_7330.MOV"),
            "a paired movie whose length is unknown"
        );
        assert!(
            live("IMG_9.MOV"),
            "a paired short movie, whatever the letter case"
        );
        assert!(live("clip.MOV"), "a short movie with no still beside it");
        assert!(!live("holiday.MOV"), "a long movie with no still");
        assert!(!live("IMG_1.mp4"), "a short movie that is not a .mov");
        assert!(!live("IMG_7330.HEIC"));
        let movie = found
            .iter()
            .find(|source| source.name == "IMG_7330.MOV")
            .unwrap();
        assert!(movie.paired);
        let listed = live_photo_of(movie).unwrap();
        assert_eq!(listed.max_ms, 8_000);
        assert!(!listed.offline);
    }

    fn source(
        name: &str,
        video: bool,
        live_photo: bool,
        offline: bool,
        duration_ms: Option<i64>,
    ) -> Source {
        Source {
            id: 1,
            name: name.to_owned(),
            path: PathBuf::from("/Photos/Trip").join(name),
            video,
            live_photo,
            paired: live_photo,
            duration_ms,
            date_ms: None,
            shown: None,
            offline,
        }
    }
}
