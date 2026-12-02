//! Turns a photo a quarter turn to the left or the right.
//!
//! A JPEG that carries a camera date gets its orientation note changed,
//! and nothing else in the file. Every other photo is left untouched and
//! the turn is remembered, the way a star is. A video is never turned.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::changer::file_stamp;
use crate::index::Index;
use crate::moves::{self, MoveDone};

/// Which way a photo turns. Right is clockwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Turn {
    Right,
    Left,
}

/// What the dialog shows before anything changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RotatePreview {
    pub sentence: String,
    pub blocked: Option<String>,
    pub count: u32,
}

/// One photo, as the index and the disk have it.
#[derive(Clone)]
struct Item {
    id: i64,
    name: String,
    size: i64,
    modified_ns: i64,
    orientation: u8,
    date_source: Option<i64>,
    path: PathBuf,
    offline: bool,
    video: bool,
}

/// The sentence for turning these photos. Nothing is changed.
pub fn preview(index: &Index, ids: &[i64], turn: Turn) -> Result<RotatePreview> {
    Ok(plan(index, ids, turn)?.preview)
}

/// Turns the photos the preview described.
pub fn commit(index: &Index, ids: &[i64], turn: Turn) -> Result<MoveDone> {
    let planned = plan(index, ids, turn)?;
    if planned.preview.blocked.is_some() || planned.ready.is_empty() {
        return Ok(MoveDone {
            moved: 0,
            skipped: planned.skipped,
            sentence: planned.preview.sentence,
        });
    }
    let mut turned = 0u32;
    let mut skipped = planned.skipped;
    let mut done_steps = Vec::new();
    for item in &planned.ready {
        let next = turned_value(item.orientation, turn);
        let wrote = writes_the_note(item) && patched_note(&item.path, next).is_some();
        if !turn_one(index, item, next)? {
            skipped += 1;
            continue;
        }
        done_steps.push((item, next, wrote));
        turned += 1;
    }
    if !done_steps.is_empty() {
        record(index, &done_steps)?;
    }
    let mut sentence = if turned == 0 {
        "Nothing was turned.".to_owned()
    } else if turned == 1 {
        "Turned 1 photo.".to_owned()
    } else {
        format!("Turned {turned} photos.")
    };
    if skipped > 0 {
        sentence.push_str(&format!(" {skipped} left as they were."));
    }
    Ok(MoveDone {
        moved: turned,
        skipped,
        sentence,
    })
}

struct Planned {
    preview: RotatePreview,
    ready: Vec<Item>,
    skipped: u32,
}

fn plan(index: &Index, ids: &[i64], turn: Turn) -> Result<Planned> {
    let items = load(index, ids)?;
    if items.is_empty() {
        return Ok(stopped("Those items are no longer in the library."));
    }
    if items.iter().any(|item| item.offline) {
        return Ok(stopped("This folder is offline, so nothing was turned."));
    }
    let photos: Vec<&Item> = items.iter().filter(|item| !item.video).collect();
    if photos.is_empty() {
        return Ok(stopped("Videos cannot be rotated."));
    }
    let mut ready = Vec::new();
    let mut skipped = 0u32;
    let mut written = 0u32;
    let mut remembered = 0u32;
    for item in photos {
        if !still_the_file(item) {
            skipped += 1;
            continue;
        }
        if writes_the_note(item) {
            written += 1;
        } else {
            remembered += 1;
        }
        ready.push(item.clone());
    }
    if ready.is_empty() {
        return Ok(stopped(
            "Nothing was turned. The files had changed and were left.",
        ));
    }
    let way = if turn == Turn::Right { "right" } else { "left" };
    let mut sentence = if ready.len() == 1 {
        format!("Turn 1 photo a quarter turn to the {way}.")
    } else {
        format!("Turn {} photos a quarter turn to the {way}.", ready.len())
    };
    if written > 0 {
        sentence.push_str(if written == 1 {
            " The camera's note will be changed in 1 photo, and nothing else in the file."
        } else {
            " The camera's note will be changed in the camera photos, and nothing else in those files."
        });
    }
    if remembered > 0 {
        sentence.push_str(" The other photos are not changed; Lightfolder will remember the turn.");
    }
    if skipped > 0 {
        sentence.push_str(&format!(" {skipped} had changed and will be left."));
    }
    Ok(Planned {
        preview: RotatePreview {
            sentence,
            blocked: None,
            count: ready.len() as u32,
        },
        ready,
        skipped,
    })
}

fn stopped(sentence: &str) -> Planned {
    Planned {
        preview: RotatePreview {
            sentence: sentence.to_owned(),
            blocked: Some(sentence.to_owned()),
            count: 0,
        },
        ready: Vec::new(),
        skipped: 0,
    }
}

/// Turns one photo. False means it was left as it was.
fn turn_one(index: &Index, item: &Item, next: u8) -> Result<bool> {
    if !still_the_file(item) {
        return Ok(false);
    }
    if writes_the_note(item)
        && let Some(patched) = patched_note(&item.path, next)
    {
        return write_note(index, item, next, &patched);
    }
    remember(index, item, next)
}

fn writes_the_note(item: &Item) -> bool {
    item.date_source == Some(1) && is_jpeg(&item.name)
}

fn is_jpeg(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".jpg") || lower.ends_with(".jpeg")
}

fn still_the_file(item: &Item) -> bool {
    let Ok(meta) = fs::symlink_metadata(&item.path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let Ok((size, modified)) = file_stamp(&item.path) else {
        return false;
    };
    size == item.size.max(0) as u64 && modified == item.modified_ns
}

/// Writes a copy that differs only in the orientation note, checks it, and
/// then swaps it in. The index is updated only after the swap.
fn write_note(index: &Index, item: &Item, next: u8, patched: &Patched) -> Result<bool> {
    let temporary = item
        .path
        .with_file_name(format!("{}.lightfolder-unfinished", item.name));
    let mut file = File::create(&temporary).map_err(crate::Error::Io)?;
    file.write_all(&patched.bytes).map_err(crate::Error::Io)?;
    file.sync_all().map_err(crate::Error::Io)?;
    drop(file);
    if !only_the_note_differs(&item.path, &temporary, patched.at, next, patched.little) {
        let _ = fs::remove_file(&temporary);
        return Ok(false);
    }
    fs::rename(&temporary, &item.path).map_err(crate::Error::Io)?;
    let (size, modified) = file_stamp(&item.path).map_err(crate::Error::Io)?;
    let id = item.id;
    index.write(move |transaction| {
        transaction.execute(
            "UPDATE items SET orientation = ?1, orientation_kept = 0, size = ?2, modified_ns = ?3
             WHERE id = ?4",
            rusqlite::params![i64::from(next), size as i64, modified, id],
        )?;
        Ok(())
    })?;
    Ok(true)
}

fn record(index: &Index, steps: &[(&Item, u8, bool)]) -> Result<()> {
    let created_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    let rows: Vec<(String, String)> = steps
        .iter()
        .map(|(item, next, wrote)| {
            (
                item.path.display().to_string(),
                format!(
                    "id={};from={};to={next};wrote={};kept={}",
                    item.id,
                    item.orientation,
                    u8::from(*wrote),
                    u8::from(item.date_source != Some(1) || !is_jpeg(&item.name))
                ),
            )
        })
        .collect();
    index.write(move |transaction| {
        transaction.execute(
            "INSERT INTO operations (kind, state, created_ms) VALUES ('rotate', 'done', ?1)",
            [created_ms],
        )?;
        let id = transaction.last_insert_rowid();
        let mut insert = transaction.prepare(
            "INSERT INTO operation_steps
             (operation_id, position, state, from_path, to_path, size, modified_ns, note)
             VALUES (?1, ?2, 'done', ?3, ?3, 0, 0, ?4)",
        )?;
        for (position, (path, note)) in rows.into_iter().enumerate() {
            insert.execute(rusqlite::params![id, position as i64, path, note])?;
        }
        Ok(())
    })
}

/// Puts back one finished rotate. A file that has changed since is left.
pub fn undo(index: &Index, operation_id: i64) -> Result<crate::changer::MoveReport> {
    let steps: Vec<(i64, String, String)> = index.read(|connection| {
        let mut find = connection.prepare(
            "SELECT id, from_path, note FROM operation_steps
             WHERE operation_id = ?1 AND state = 'done' ORDER BY position DESC",
        )?;
        let rows = find
            .query_map([operation_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })?;
    let mut moved = Vec::new();
    let mut skipped = Vec::new();
    for (step_id, path, note) in steps {
        let path = PathBuf::from(path);
        match restore(index, &path, &note) {
            Ok(true) => {
                let id = step_id;
                index.write(move |transaction| {
                    transaction.execute(
                        "UPDATE operation_steps SET state = 'undone' WHERE id = ?1",
                        [id],
                    )?;
                    Ok(())
                })?;
                moved.push((path.clone(), path));
            }
            _ => skipped.push((path, "it had changed".to_owned())),
        }
    }
    index.write(move |transaction| {
        transaction.execute(
            "UPDATE operations SET state = 'undone' WHERE id = ?1",
            [operation_id],
        )?;
        Ok(())
    })?;
    Ok(crate::changer::MoveReport {
        operation_id,
        moved,
        skipped,
    })
}

fn restore(index: &Index, path: &Path, note: &str) -> Result<bool> {
    let mut id: Option<i64> = None;
    let mut from = 1u8;
    let mut to = 1u8;
    let mut wrote = false;
    for part in note.split(';') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        match key {
            "id" => id = value.parse().ok(),
            "from" => from = value.parse().unwrap_or(1),
            "to" => to = value.parse().unwrap_or(1),
            "wrote" => wrote = value == "1",
            _ => {}
        }
    }
    let Some(id) = id else {
        return Ok(false);
    };
    if wrote {
        let Some(patched) = patched_note(path, from) else {
            return Ok(false);
        };
        if short_at(
            &fs::read(path).unwrap_or_default(),
            patched.at,
            patched.little,
        ) != u16::from(to)
        {
            return Ok(false);
        }
        let temporary = path.with_extension("lightfolder-unfinished");
        let mut file = File::create(&temporary).map_err(crate::Error::Io)?;
        file.write_all(&patched.bytes).map_err(crate::Error::Io)?;
        file.sync_all().map_err(crate::Error::Io)?;
        drop(file);
        if !only_the_note_differs(path, &temporary, patched.at, from, patched.little) {
            let _ = fs::remove_file(&temporary);
            return Ok(false);
        }
        fs::rename(&temporary, path).map_err(crate::Error::Io)?;
        let (size, modified) = file_stamp(path).map_err(crate::Error::Io)?;
        index.write(move |transaction| {
            transaction.execute(
                "UPDATE items SET orientation = ?1, orientation_kept = 0, size = ?2, modified_ns = ?3
                 WHERE id = ?4",
                rusqlite::params![i64::from(from), size as i64, modified, id],
            )?;
            Ok(())
        })?;
        return Ok(true);
    }
    let Ok((size, modified)) = file_stamp(path) else {
        return Ok(false);
    };
    let changed = index.read(|connection| {
        connection.query_row(
            "SELECT size, modified_ns FROM items WHERE id = ?1",
            [id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
    })?;
    if changed.0 != size as i64 || changed.1 != modified {
        return Ok(false);
    }
    index.write(move |transaction| {
        transaction.execute(
            "UPDATE items SET orientation = ?1, orientation_kept = 1 WHERE id = ?2",
            rusqlite::params![i64::from(from), id],
        )?;
        Ok(())
    })?;
    Ok(true)
}

fn remember(index: &Index, item: &Item, next: u8) -> Result<bool> {
    let id = item.id;
    index.write(move |transaction| {
        transaction.execute(
            "UPDATE items SET orientation = ?1, orientation_kept = 1 WHERE id = ?2",
            rusqlite::params![i64::from(next), id],
        )?;
        Ok(())
    })?;
    Ok(true)
}

struct Patched {
    bytes: Vec<u8>,
    /// Where the orientation number sits in the file.
    at: usize,
    little: bool,
}

/// A copy of a JPEG with only its orientation note changed. None when the
/// note is not there in a form that can be changed without moving anything.
fn patched_note(path: &Path, orientation: u8) -> Option<Patched> {
    let bytes = fs::read(path).ok()?;
    let (at, little) = orientation_at(&bytes)?;
    let mut copy = bytes;
    put_short(&mut copy, at, orientation, little);
    Some(Patched {
        bytes: copy,
        at,
        little,
    })
}

fn only_the_note_differs(
    original: &Path,
    copy: &Path,
    at: usize,
    orientation: u8,
    little: bool,
) -> bool {
    let Ok(left) = fs::read(original) else {
        return false;
    };
    let Ok(right) = fs::read(copy) else {
        return false;
    };
    if left.len() != right.len() || at + 2 > left.len() {
        return false;
    }
    left.iter()
        .zip(right.iter())
        .enumerate()
        .all(|(index, (was, now))| index == at || index == at + 1 || was == now)
        && short_at(&right, at, little) == u16::from(orientation)
}

/// Where the orientation number is stored, if it is a single number in the
/// first table of the camera's note.
fn orientation_at(bytes: &[u8]) -> Option<(usize, bool)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut index = 2;
    while index + 4 < bytes.len() {
        if bytes[index] != 0xFF {
            return None;
        }
        let marker = bytes[index + 1];
        if marker == 0xDA || marker == 0xD9 {
            return None;
        }
        let length = u16::from_be_bytes([bytes[index + 2], bytes[index + 3]]) as usize;
        if length < 2 || index + 2 + length > bytes.len() {
            return None;
        }
        if marker == 0xE1 {
            let payload = &bytes[index + 4..index + 2 + length];
            if let Some((at, little)) = exif_orientation(payload) {
                return Some((index + 4 + at, little));
            }
        }
        index += 2 + length;
    }
    None
}

fn exif_orientation(payload: &[u8]) -> Option<(usize, bool)> {
    let rest = payload.strip_prefix(b"Exif\0\0")?;
    if rest.len() < 8 {
        return None;
    }
    let little = match &rest[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let start = read_u32(rest, 4, little)? as usize;
    if start + 2 > rest.len() {
        return None;
    }
    let count = read_u16(rest, start, little)? as usize;
    let table = start + 2;
    if table + count * 12 > rest.len() {
        return None;
    }
    for entry in 0..count {
        let at = table + entry * 12;
        if read_u16(rest, at, little)? != 0x0112 {
            continue;
        }
        let kind = read_u16(rest, at + 2, little)?;
        let number = read_u32(rest, at + 4, little)?;
        if kind == 3 && number == 1 {
            // A single 16-bit number is stored in the entry itself.
            return Some((6 + if little { at + 8 } else { at + 10 }, little));
        }
        return None;
    }
    None
}

fn put_short(bytes: &mut [u8], at: usize, value: u8, little: bool) {
    if at + 1 < bytes.len() {
        if little {
            bytes[at] = value;
            bytes[at + 1] = 0;
        } else {
            bytes[at] = 0;
            bytes[at + 1] = value;
        }
    }
}

fn short_at(bytes: &[u8], at: usize, little: bool) -> u16 {
    if little {
        u16::from(bytes[at]) | (u16::from(bytes[at + 1]) << 8)
    } else {
        (u16::from(bytes[at]) << 8) | u16::from(bytes[at + 1])
    }
}

fn read_u16(bytes: &[u8], at: usize, little: bool) -> Option<u16> {
    let pair = bytes.get(at..at + 2)?;
    Some(if little {
        u16::from_le_bytes([pair[0], pair[1]])
    } else {
        u16::from_be_bytes([pair[0], pair[1]])
    })
}

fn read_u32(bytes: &[u8], at: usize, little: bool) -> Option<u32> {
    let four = bytes.get(at..at + 4)?;
    Some(if little {
        u32::from_le_bytes([four[0], four[1], four[2], four[3]])
    } else {
        u32::from_be_bytes([four[0], four[1], four[2], four[3]])
    })
}

/// The orientation note after one quarter turn. 1 is upright.
pub fn turned_value(current: u8, turn: Turn) -> u8 {
    let current = if (1..=8).contains(&current) {
        current
    } else {
        1
    };
    // Indexed by the current note. Right is clockwise.
    const RIGHT: [u8; 9] = [0, 6, 7, 8, 5, 2, 3, 4, 1];
    const LEFT: [u8; 9] = [0, 8, 5, 6, 7, 4, 1, 2, 3];
    match turn {
        Turn::Right => RIGHT[current as usize],
        Turn::Left => LEFT[current as usize],
    }
}

fn load(index: &Index, ids: &[i64]) -> Result<Vec<Item>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let list = ids
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT items.id, items.name, items.kind, items.size, items.modified_ns,
                items.orientation, items.date_source, folders.rel_path,
                library_folders.path, library_folders.offline
         FROM items
         JOIN folders ON folders.id = items.folder_id
         JOIN library_folders ON library_folders.id = folders.library_folder_id
         WHERE items.id IN ({list})"
    );
    let found = index.read(|connection| {
        let mut query = connection.prepare(&sql)?;
        let rows = query
            .query_map([], |row| {
                let rel: String = row.get(7)?;
                let root: String = row.get(8)?;
                let mut path = moves::under(&root, &rel);
                let name: String = row.get(1)?;
                path.push(&name);
                Ok((
                    row.get::<_, i64>(0)?,
                    Item {
                        id: row.get(0)?,
                        name,
                        size: row.get(3)?,
                        modified_ns: row.get(4)?,
                        orientation: row
                            .get::<_, Option<i64>>(5)?
                            .and_then(|value| u8::try_from(value).ok())
                            .filter(|value| (1..=8).contains(value))
                            .unwrap_or(1),
                        date_source: row.get(6)?,
                        path,
                        offline: row.get::<_, i64>(9)? != 0,
                        video: row.get::<_, i64>(2)? != 0,
                    },
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })?;
    let by_id: std::collections::HashMap<i64, Item> = found.into_iter().collect();
    Ok(ids.iter().filter_map(|id| by_id.get(id).cloned()).collect())
}

/// The extra turn to apply to a picture that has already been turned the
/// way its file says, so that it matches a remembered turn instead.
pub fn extra_turn(file_orientation: u8, wanted: u8) -> u8 {
    compose(wanted, inverse(file_orientation))
}

fn inverse(orientation: u8) -> u8 {
    match orientation {
        6 => 8,
        8 => 6,
        value if (1..=8).contains(&value) => value,
        _ => 1,
    }
}

/// The note that means "apply `second`, then `first`".
fn compose(first: u8, second: u8) -> u8 {
    // apply `second`, then `first`. Checked against the picture library.
    const TABLE: [[u8; 9]; 9] = [
        [0, 0, 0, 0, 0, 0, 0, 0, 0],
        [0, 1, 2, 3, 4, 5, 6, 7, 8],
        [0, 2, 1, 4, 3, 6, 5, 8, 7],
        [0, 3, 4, 1, 2, 7, 8, 5, 6],
        [0, 4, 3, 2, 1, 8, 7, 6, 5],
        [0, 5, 8, 7, 6, 1, 4, 3, 2],
        [0, 6, 7, 8, 5, 2, 3, 4, 1],
        [0, 7, 6, 5, 8, 3, 2, 1, 4],
        [0, 8, 5, 6, 7, 4, 1, 2, 3],
    ];
    let first = if (1..=8).contains(&first) { first } else { 1 };
    let second = if (1..=8).contains(&second) { second } else { 1 };
    TABLE[first as usize][second as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, RgbImage};
    use rusqlite::params;
    use std::io::Cursor;

    #[test]
    fn the_extra_turn_matches_applying_both_notes() {
        use image::imageops;
        let base = RgbImage::from_fn(3, 2, |x, y| image::Rgb([x as u8, y as u8, 7]));
        let apply = |image: &RgbImage, orientation: u8| -> RgbImage {
            match orientation {
                2 => imageops::flip_horizontal(image),
                3 => imageops::rotate180(image),
                4 => imageops::flip_vertical(image),
                5 => imageops::flip_horizontal(&imageops::rotate90(image)),
                6 => imageops::rotate90(image),
                7 => imageops::flip_horizontal(&imageops::rotate270(image)),
                8 => imageops::rotate270(image),
                _ => image.clone(),
            }
        };
        for file in 1..=8 {
            for wanted in 1..=8 {
                let upright = apply(&base, file);
                let extra = extra_turn(file, wanted);
                let got = apply(&upright, extra);
                let wanted_image = apply(&base, wanted);
                assert_eq!(
                    got.as_raw(),
                    wanted_image.as_raw(),
                    "{file} -> {wanted} via {extra}"
                );
            }
        }
    }

    #[test]
    fn four_turns_to_the_right_come_back_to_the_start() {
        let mut note = 1u8;
        for _ in 0..4 {
            note = turned_value(note, Turn::Right);
        }
        assert_eq!(note, 1);
        assert_eq!(turned_value(1, Turn::Right), 6);
        assert_eq!(turned_value(1, Turn::Left), 8);
        assert_eq!(turned_value(6, Turn::Left), 1);
    }

    #[test]
    fn a_jpeg_note_changes_and_nothing_else_does() {
        let mut picture = Vec::new();
        image::DynamicImage::ImageRgb8(RgbImage::from_pixel(8, 8, image::Rgb([10, 20, 30])))
            .write_to(&mut Cursor::new(&mut picture), ImageFormat::Jpeg)
            .unwrap();
        let mut exif = Vec::new();
        exif.extend_from_slice(b"Exif\0\0II*\0");
        exif.extend_from_slice(&8u32.to_le_bytes());
        exif.extend_from_slice(&1u16.to_le_bytes());
        exif.extend_from_slice(&0x0112u16.to_le_bytes());
        exif.extend_from_slice(&3u16.to_le_bytes());
        exif.extend_from_slice(&1u32.to_le_bytes());
        exif.extend_from_slice(&1u32.to_le_bytes());
        exif.extend_from_slice(&0u32.to_le_bytes());
        let mut jpeg = Vec::new();
        jpeg.extend_from_slice(&picture[..2]);
        jpeg.extend_from_slice(&[0xFF, 0xE1]);
        jpeg.extend_from_slice(&(exif.len() as u16 + 2).to_be_bytes());
        jpeg.extend_from_slice(&exif);
        jpeg.extend_from_slice(&picture[2..]);

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("camera.jpg");
        fs::write(&path, &jpeg).unwrap();
        let patched = patched_note(&path, 6).unwrap();
        assert_eq!(patched.bytes.len(), jpeg.len());
        let differences = jpeg
            .iter()
            .zip(patched.bytes.iter())
            .filter(|(was, now)| was != now)
            .count();
        assert_eq!(differences, 1);
        fs::write(
            path.with_extension("jpg.lightfolder-unfinished"),
            &patched.bytes,
        )
        .unwrap();
        assert!(only_the_note_differs(
            &path,
            &path.with_extension("jpg.lightfolder-unfinished"),
            patched.at,
            6,
            patched.little,
        ));
    }

    #[test]
    fn a_camera_jpeg_is_rewritten_and_a_png_is_only_remembered() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("Photos");
        let folder = root.join("Trip");
        fs::create_dir_all(&folder).unwrap();
        let jpeg = camera_jpeg();
        fs::write(folder.join("camera.jpg"), &jpeg).unwrap();
        fs::write(folder.join("scan.png"), b"not really a png").unwrap();
        let (jpeg_size, jpeg_modified) = file_stamp(&folder.join("camera.jpg")).unwrap();
        let (png_size, png_modified) = file_stamp(&folder.join("scan.png")).unwrap();
        let index = Index::open(&scratch.path().join("index.db")).unwrap();
        let root_text = root.display().to_string();
        index
            .write(move |transaction| {
                transaction.execute(
                    "INSERT INTO library_folders (path, added_at_ms) VALUES (?1, 0)",
                    [root_text],
                )?;
                let library_id = transaction.last_insert_rowid();
                transaction.execute(
                    "INSERT INTO folders (library_folder_id, rel_path, item_count) VALUES (?1, 'Trip', 2)",
                    [library_id],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns, orientation, date_source)
                     SELECT id, 'camera.jpg', 0, ?1, ?2, 1, 1 FROM folders",
                    params![jpeg_size as i64, jpeg_modified],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns, orientation, date_source)
                     SELECT id, 'scan.png', 0, ?1, ?2, 1, 3 FROM folders",
                    params![png_size as i64, png_modified],
                )?;
                Ok(())
            })
            .unwrap();
        let (jpeg_id, png_id): (i64, i64) = index
            .read(|connection| {
                Ok((
                    connection.query_row(
                        "SELECT id FROM items WHERE name = 'camera.jpg'",
                        [],
                        |row| row.get(0),
                    )?,
                    connection.query_row(
                        "SELECT id FROM items WHERE name = 'scan.png'",
                        [],
                        |row| row.get(0),
                    )?,
                ))
            })
            .unwrap();
        let shown = preview(&index, &[jpeg_id, png_id], Turn::Right).unwrap();
        assert!(shown.blocked.is_none(), "{}", shown.sentence);
        assert!(
            shown.sentence.contains("camera's note"),
            "{}",
            shown.sentence
        );
        let done = commit(&index, &[jpeg_id, png_id], Turn::Right).unwrap();
        assert_eq!(done.moved, 2, "{}", done.sentence);
        let rewritten = fs::read(folder.join("camera.jpg")).unwrap();
        assert_eq!(rewritten.len(), jpeg.len());
        assert_eq!(
            rewritten
                .iter()
                .zip(jpeg.iter())
                .filter(|(was, now)| was != now)
                .count(),
            1
        );
        assert_eq!(
            fs::read(folder.join("scan.png")).unwrap(),
            b"not really a png"
        );
        let (kept, note): (i64, i64) = index
            .read(|connection| {
                Ok(connection.query_row(
                    "SELECT orientation_kept, orientation FROM items WHERE name = 'scan.png'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?)
            })
            .unwrap();
        assert_eq!((kept, note), (1, 6));
        let back = crate::changer::undo_last(&index).unwrap().unwrap();
        assert_eq!(back.moved.len(), 2, "{back:?}");
        assert_eq!(fs::read(folder.join("camera.jpg")).unwrap(), jpeg);
        let note: i64 = index
            .read(|connection| {
                connection.query_row(
                    "SELECT orientation FROM items WHERE name = 'scan.png'",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(note, 1);
    }

    fn camera_jpeg() -> Vec<u8> {
        let mut picture = Vec::new();
        image::DynamicImage::ImageRgb8(RgbImage::from_pixel(8, 8, image::Rgb([10, 20, 30])))
            .write_to(&mut Cursor::new(&mut picture), ImageFormat::Jpeg)
            .unwrap();
        let mut exif = Vec::new();
        exif.extend_from_slice(b"Exif\0\0II*\0");
        exif.extend_from_slice(&8u32.to_le_bytes());
        exif.extend_from_slice(&1u16.to_le_bytes());
        exif.extend_from_slice(&0x0112u16.to_le_bytes());
        exif.extend_from_slice(&3u16.to_le_bytes());
        exif.extend_from_slice(&1u32.to_le_bytes());
        exif.extend_from_slice(&1u32.to_le_bytes());
        exif.extend_from_slice(&0u32.to_le_bytes());
        let mut jpeg = Vec::new();
        jpeg.extend_from_slice(&picture[..2]);
        jpeg.extend_from_slice(&[0xFF, 0xE1]);
        jpeg.extend_from_slice(&(exif.len() as u16 + 2).to_be_bytes());
        jpeg.extend_from_slice(&exif);
        jpeg.extend_from_slice(&picture[2..]);
        jpeg
    }
}
