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
    id: i64,
    source: Source,
    folder_id: i64,
    duration_ms: Option<i64>,
}

/// One selected item, as far as an export needs to know.
#[derive(Debug, Clone)]
pub struct Source {
    pub name: String,
    pub path: PathBuf,
    pub video: bool,
    /// A short `.mov` that belongs with a still, or is short enough to be
    /// the movie half of an iPhone Live Photo. Exported as a JPEG of its
    /// first frame. A longer video stays skipped.
    pub live_photo: bool,
    pub date_ms: Option<i64>,
    pub shown: Option<u8>,
    pub offline: bool,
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
                    id: row.get(0)?,
                    source: Source {
                        name,
                        path,
                        video: row.get::<_, i64>(2)? != 0,
                        live_photo: false,
                        date_ms: row.get(3)?,
                        shown,
                        offline: row.get::<_, i64>(10)? != 0,
                    },
                    folder_id,
                    duration_ms: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for mut pending in rows {
            if pending.source.video {
                let paired = paired_still(connection, pending.folder_id, &pending.source.name)?;
                pending.source.live_photo =
                    live_photo_movie(&pending.source.name, pending.duration_ms, paired);
            }
            out.push((pending.id, pending.source));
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

/// Whether `name` is a `.mov` that should be exported as a JPEG of its
/// first frame. `paired_still` means a photo with the same name, apart
/// from the ending, is already in that folder. A short `.mov` counts even
/// when that photo was not found. Choosing which frame is not done here.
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
}
