//! Renames several files from one pattern. Nothing is changed until the
//! table of old and new names has been shown and confirmed. A clash is
//! flagged and the whole rename waits until it is fixed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::changer::{self, MoveRequest};
use crate::index::Index;
use crate::moves::{self, MoveDone};

/// One piece of a batch name, in the order the person arranged them.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NamePiece {
    Text { text: String },
    Date,
    Counter,
    Original,
}

/// One row of the table shown before anything is renamed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchName {
    pub id: i64,
    pub old_name: String,
    pub new_name: String,
    pub problem: Option<String>,
}

/// The table, and why the rename must not start when it must not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchPreview {
    pub rows: Vec<BatchName>,
    pub sentence: String,
    pub blocked: Option<String>,
}

/// The table for these files, in the order they were given (the view's order).
pub fn preview(index: &Index, ids: &[i64], pieces: &[NamePiece]) -> Result<BatchPreview> {
    Ok(plan(index, ids, pieces)?.preview)
}

/// Renames the files the table described. A flagged table changes nothing.
pub fn commit(index: &Index, ids: &[i64], pieces: &[NamePiece]) -> Result<MoveDone> {
    let planned = plan(index, ids, pieces)?;
    if planned.preview.blocked.is_some() || planned.requests.is_empty() {
        return Ok(MoveDone {
            moved: 0,
            skipped: 0,
            sentence: planned.preview.sentence,
        });
    }
    let report = changer::move_files(index, &planned.requests, false)?;
    let moved = report.moved.len() as u32;
    let skipped = report.skipped.len() as u32;
    let mut sentence = if moved == 0 {
        "Nothing was renamed.".to_owned()
    } else if planned.files == 1 {
        "Renamed 1 file.".to_owned()
    } else {
        format!("Renamed {} files.", planned.files)
    };
    if moved > 0 && planned.companions > 0 {
        let word = if planned.companions == 1 {
            "file was"
        } else {
            "files were"
        };
        sentence.push_str(&format!(
            " {} companion {word} renamed with them.",
            planned.companions
        ));
    }
    if skipped > 0 {
        sentence.push_str(&format!(" {skipped} left as they were."));
    }
    Ok(MoveDone {
        moved,
        skipped,
        sentence,
    })
}

struct Planned {
    preview: BatchPreview,
    requests: Vec<MoveRequest>,
    files: u32,
    companions: u32,
}

#[derive(Clone)]
struct Item {
    id: i64,
    name: String,
    size: i64,
    modified_ns: i64,
    date_ms: Option<i64>,
    directory: PathBuf,
    offline: bool,
}

fn plan(index: &Index, ids: &[i64], pieces: &[NamePiece]) -> Result<Planned> {
    let items = load(index, ids)?;
    if items.is_empty() {
        return Ok(stopped("Those items are no longer in the library."));
    }
    if items.iter().any(|item| item.offline) {
        return Ok(stopped("This folder is offline, so nothing was renamed."));
    }

    let width = std::cmp::max(3, items.len().to_string().len());
    let mut rows = Vec::with_capacity(items.len());
    let mut built: Vec<(String, PathBuf)> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let stem = stem_of(&item.name);
        let ending = ending_of(&item.name);
        let date = day_of(sort_date_ms(item.date_ms, item.modified_ns));
        let number = format!("{:0width$}", index + 1);
        let mut body = String::new();
        for piece in pieces {
            match piece {
                NamePiece::Text { text } => body.push_str(text),
                NamePiece::Date => body.push_str(&date),
                NamePiece::Counter => body.push_str(&number),
                NamePiece::Original => body.push_str(&stem),
            }
        }
        let proposed = if body.is_empty() {
            String::new()
        } else {
            format!("{body}{ending}")
        };
        let unchanged = proposed.eq_ignore_ascii_case(&item.name);
        let new_name = if unchanged {
            item.name.clone()
        } else {
            proposed
        };
        built.push((new_name.clone(), item.directory.clone()));
        rows.push(BatchName {
            id: item.id,
            old_name: item.name.clone(),
            new_name,
            problem: None,
        });
    }

    flag_names(&mut rows, &built);
    flag_disk_and_companions(&mut rows, &items)?;

    let changing: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(index, row)| row.problem.is_none() && row.new_name != items[*index].name)
        .map(|(index, _)| index)
        .collect();
    if rows.iter().any(|row| row.problem.is_some()) {
        let mut preview = table(rows, "Fix the flagged names before anything is renamed.");
        preview.blocked = Some(preview.sentence.clone());
        return Ok(Planned {
            preview,
            requests: Vec::new(),
            files: 0,
            companions: 0,
        });
    }
    if changing.is_empty() {
        return Ok(stopped("Nothing would change."));
    }

    let mut requests = Vec::new();
    let mut companions = 0u32;
    for index in &changing {
        let item = &items[*index];
        let new_name = &rows[*index].new_name;
        requests.push(MoveRequest {
            from: item.directory.join(&item.name),
            to_directory: item.directory.clone(),
            to_name: Some(new_name.clone()),
            size: item.size.max(0) as u64,
            modified_ns: item.modified_ns,
        });
        for extra in moves::companion_files(&item.directory.join(&item.name)) {
            let Some(extra_name) = moves::companion_new_name(&item.name, new_name, &extra) else {
                continue;
            };
            if extra_name.eq_ignore_ascii_case(&file_name(&extra)) {
                continue;
            }
            let Ok((size, modified_ns)) = changer::file_stamp(&extra) else {
                continue;
            };
            requests.push(MoveRequest {
                from: extra,
                to_directory: item.directory.clone(),
                to_name: Some(extra_name),
                size,
                modified_ns,
            });
            companions += 1;
        }
    }

    let files = changing.len() as u32;
    let mut sentence = if files == 1 {
        "Rename 1 file.".to_owned()
    } else {
        format!("Rename {files} files.")
    };
    if companions == 1 {
        sentence.push_str(" 1 companion file will be renamed with them.");
    } else if companions > 1 {
        sentence.push_str(&format!(
            " {companions} companion files will be renamed with them."
        ));
    }
    Ok(Planned {
        preview: BatchPreview {
            rows,
            sentence,
            blocked: None,
        },
        requests,
        files,
        companions,
    })
}

fn flag_names(rows: &mut [BatchName], built: &[(String, PathBuf)]) {
    let mut seen: HashMap<(String, String), usize> = HashMap::new();
    let mut clashes = Vec::new();
    for (index, row) in rows.iter_mut().enumerate() {
        if row.new_name.is_empty() || !moves::folder_name_ok(&row.new_name) {
            row.problem = Some("That name cannot be used.".to_owned());
            continue;
        }
        let key = (
            built[index].1.display().to_string().to_ascii_lowercase(),
            row.new_name.to_ascii_lowercase(),
        );
        if let Some(earlier) = seen.insert(key, index) {
            clashes.push((earlier, index, row.new_name.clone()));
        }
    }
    for (earlier, index, name) in clashes {
        let message = format!("Two files would both be named {name}.");
        if rows[earlier].problem.is_none() {
            rows[earlier].problem = Some(message.clone());
        }
        if rows[index].problem.is_none() {
            rows[index].problem = Some(message);
        }
    }
}

fn flag_disk_and_companions(rows: &mut [BatchName], items: &[Item]) -> Result<()> {
    for (index, row) in rows.iter_mut().enumerate() {
        if row.problem.is_some() || row.new_name == items[index].name {
            continue;
        }
        let destination = items[index].directory.join(&row.new_name);
        if moves::occupied(&destination) {
            let name = row.new_name.clone();
            row.problem = Some(format!("A file named {name} is already there."));
            continue;
        }
        let from = items[index].directory.join(&items[index].name);
        for extra in moves::companion_files(&from) {
            let Some(extra_name) =
                moves::companion_new_name(&items[index].name, &row.new_name, &extra)
            else {
                continue;
            };
            if extra_name.eq_ignore_ascii_case(&file_name(&extra)) {
                continue;
            }
            if !moves::folder_name_ok(&extra_name)
                || moves::occupied(&items[index].directory.join(&extra_name))
            {
                let name = extra_name;
                row.problem = Some(format!("A file named {name} is already there."));
                break;
            }
        }
    }
    Ok(())
}

fn stopped(sentence: &str) -> Planned {
    Planned {
        preview: BatchPreview {
            rows: Vec::new(),
            sentence: sentence.to_owned(),
            blocked: Some(sentence.to_owned()),
        },
        requests: Vec::new(),
        files: 0,
        companions: 0,
    }
}

fn table(rows: Vec<BatchName>, sentence: &str) -> BatchPreview {
    BatchPreview {
        rows,
        sentence: sentence.to_owned(),
        blocked: None,
    }
}

fn stem_of(name: &str) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_owned(),
        _ => name.to_owned(),
    }
}

fn ending_of(name: &str) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[dot..].to_owned(),
        _ => String::new(),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The date the grid sorts by: the date taken when the camera wrote one,
/// otherwise the date the file was last changed, as a wall clock.
fn sort_date_ms(date_ms: Option<i64>, modified_ns: i64) -> i64 {
    if let Some(date_ms) = date_ms {
        return date_ms;
    }
    let offset = i64::from(chrono::Local::now().offset().local_minus_utc()) * 1000;
    modified_ns / 1_000_000 + offset
}

fn day_of(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|moment| moment.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "undated".to_owned())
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
        "SELECT items.id, items.name, items.size, items.modified_ns, items.date_ms,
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
                let rel: String = row.get(5)?;
                let root: String = row.get(6)?;
                Ok((
                    row.get::<_, i64>(0)?,
                    Item {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        size: row.get(2)?,
                        modified_ns: row.get(3)?,
                        date_ms: row.get(4)?,
                        directory: moves::under(&root, &rel),
                        offline: row.get::<_, i64>(7)? != 0,
                    },
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })?;
    let by_id: HashMap<i64, Item> = found.into_iter().collect();
    Ok(ids.iter().filter_map(|id| by_id.get(id).cloned()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use std::fs;
    use std::io::Write;

    fn write_file(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = fs::File::create(path).unwrap();
        file.write_all(bytes).unwrap();
    }

    fn pieces() -> Vec<NamePiece> {
        vec![
            NamePiece::Text {
                text: "Lisbon_".into(),
            },
            NamePiece::Date,
            NamePiece::Text { text: "_".into() },
            NamePiece::Counter,
        ]
    }

    struct Sample {
        root: PathBuf,
        index: Index,
        first: i64,
        second: i64,
        _scratch: tempfile::TempDir,
    }

    fn sample() -> Sample {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("Photos");
        let folder = root.join("Trip");
        write_file(&folder.join("a.jpg"), b"photo-a");
        write_file(&folder.join("a.jpg.xmp"), b"sidecar");
        write_file(&folder.join("b.jpg"), b"photo-b");
        let index = Index::open(&scratch.path().join("index.db")).unwrap();
        let (a_size, a_modified) = changer::file_stamp(&folder.join("a.jpg")).unwrap();
        let (b_size, b_modified) = changer::file_stamp(&folder.join("b.jpg")).unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2019, 3, 12)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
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
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns, date_ms)
                     SELECT id, 'a.jpg', 0, ?1, ?2, ?3 FROM folders WHERE rel_path = 'Trip'",
                    params![a_size as i64, a_modified, day],
                )?;
                transaction.execute(
                    "INSERT INTO items (folder_id, name, kind, size, modified_ns, date_ms)
                     SELECT id, 'b.jpg', 0, ?1, ?2, ?3 FROM folders WHERE rel_path = 'Trip'",
                    params![b_size as i64, b_modified, day],
                )?;
                Ok(())
            })
            .unwrap();
        let (first, second): (i64, i64) = index
            .read(|connection| {
                Ok((
                    connection.query_row(
                        "SELECT id FROM items WHERE name = 'a.jpg'",
                        [],
                        |row| row.get(0),
                    )?,
                    connection.query_row(
                        "SELECT id FROM items WHERE name = 'b.jpg'",
                        [],
                        |row| row.get(0),
                    )?,
                ))
            })
            .unwrap();
        Sample {
            root,
            index,
            first,
            second,
            _scratch: scratch,
        }
    }

    #[test]
    fn a_pattern_names_both_files_and_the_sidecar_follows() {
        let sample = sample();
        let shown = preview(&sample.index, &[sample.first, sample.second], &pieces()).unwrap();
        assert!(shown.blocked.is_none(), "{}", shown.sentence);
        assert_eq!(shown.rows[0].new_name, "Lisbon_2019-03-12_001.jpg");
        assert_eq!(shown.rows[1].new_name, "Lisbon_2019-03-12_002.jpg");
        assert!(
            shown.sentence.contains("1 companion file"),
            "{}",
            shown.sentence
        );
        let done = commit(&sample.index, &[sample.first, sample.second], &pieces()).unwrap();
        assert!(done.moved >= 3, "{}", done.sentence);
        let folder = sample.root.join("Trip");
        assert_eq!(
            fs::read(folder.join("Lisbon_2019-03-12_001.jpg")).unwrap(),
            b"photo-a"
        );
        assert_eq!(
            fs::read(folder.join("Lisbon_2019-03-12_001.jpg.xmp")).unwrap(),
            b"sidecar"
        );
        assert_eq!(
            fs::read(folder.join("Lisbon_2019-03-12_002.jpg")).unwrap(),
            b"photo-b"
        );
        assert!(!folder.join("a.jpg").exists());
        let back = moves::undo(&sample.index).unwrap().unwrap();
        assert!(back.moved >= 3, "{}", back.sentence);
        assert_eq!(fs::read(folder.join("a.jpg")).unwrap(), b"photo-a");
        assert!(!folder.join("Lisbon_2019-03-12_001.jpg").exists());
    }

    #[test]
    fn a_clash_is_flagged_and_nothing_is_renamed() {
        let sample = sample();
        let same = vec![NamePiece::Text {
            text: "same".into(),
        }];
        let shown = preview(&sample.index, &[sample.first, sample.second], &same).unwrap();
        assert!(shown.blocked.is_some(), "{}", shown.sentence);
        assert!(shown.rows[0].problem.is_some());
        let done = commit(&sample.index, &[sample.first, sample.second], &same).unwrap();
        assert_eq!(done.moved, 0);
        assert!(sample.root.join("Trip").join("a.jpg").exists());

        write_file(&sample.root.join("Trip").join("taken.jpg"), b"taken");
        let shown = preview(
            &sample.index,
            &[sample.first],
            &[NamePiece::Text {
                text: "taken".into(),
            }],
        )
        .unwrap();
        assert_eq!(
            shown.rows[0].problem.as_deref(),
            Some("A file named taken.jpg is already there.")
        );
    }
}
