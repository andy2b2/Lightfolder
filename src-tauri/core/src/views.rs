//! What the grid shows: the ordered list of items in a view, and the details
//! of the few items that are on screen (v1 plan, section 9).

use std::path::PathBuf;

use chrono::Local;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

use crate::library::Library;
use crate::media::MediaKind;
use crate::{Error, Result};

/// A set of items the grid can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum View {
    /// Every item in the library.
    All,
    /// The items directly inside one folder.
    Folder { folder_id: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortBy {
    Name,
    /// The date taken; for a video, its recording date; for a file that
    /// holds neither, its modified time (v1 plan, section 15).
    Date,
    Size,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sort {
    pub by: SortBy,
    pub descending: bool,
}

/// Which items of a view stay in the grid. The usual value leaves the view
/// as it is: every photo and video, starred or not, with or without a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filter {
    #[serde(default)]
    pub media: MediaFilter,
    #[serde(default)]
    pub starred_only: bool,
    #[serde(default)]
    pub geotagged_only: bool,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            media: MediaFilter::All,
            starred_only: false,
            geotagged_only: false,
        }
    }
}

/// Photos, videos, or both. The top bar's three-way control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MediaFilter {
    #[default]
    All,
    Photos,
    Videos,
}

/// What a tile shows about one item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDetails {
    pub id: u32,
    pub name: String,
    pub kind: MediaKind,
    /// How long a video lasts, once that is known.
    pub duration_ms: Option<u64>,
    pub starred: bool,
    /// Hidden by its own mark or by a folder that contains it.
    pub hidden: bool,
}

/// An item is out of view when it is hidden, or a folder that contains it is.
const NOT_HIDDEN: &str = "items.hidden = 0 AND NOT EXISTS (
    SELECT 1 FROM folders AS cover
    WHERE cover.library_folder_id = folders.library_folder_id
      AND cover.hidden = 1
      AND (
        cover.rel_path = ''
        OR folders.rel_path = cover.rel_path
        OR folders.rel_path LIKE cover.rel_path || '/%'
      )
)";

/// The FROM and the hidden-item clause for a view. The usual library joins
/// nothing.
fn listing_clause(
    connection: &rusqlite::Connection,
    show_hidden: bool,
) -> rusqlite::Result<(&'static str, String)> {
    let folder_hidden = !show_hidden
        && connection
            .query_row("SELECT 1 FROM folders WHERE hidden = 1 LIMIT 1", [], |_| {
                Ok(1i64)
            })
            .optional()?
            .is_some();
    Ok(if show_hidden {
        ("FROM items", String::new())
    } else if folder_hidden {
        (
            "FROM items JOIN folders ON folders.id = items.folder_id",
            format!(" AND {NOT_HIDDEN}"),
        )
    } else {
        ("FROM items", " AND hidden = 0".to_owned())
    })
}

/// The extra AND clauses for a filter. The usual filter adds nothing, so a
/// large view stays a plain read.
fn narrow_clause(filter: &Filter) -> String {
    let mut clause = String::new();
    match filter.media {
        MediaFilter::All => {}
        MediaFilter::Photos => clause.push_str(" AND items.kind = 0"),
        MediaFilter::Videos => clause.push_str(" AND items.kind = 1"),
    }
    if filter.starred_only {
        clause.push_str(" AND items.starred = 1");
    }
    if filter.geotagged_only {
        clause.push_str(" AND items.latitude IS NOT NULL AND items.longitude IS NOT NULL");
    }
    clause
}

/// The piece of a question to the index that gives the date an item is
/// sorted by, as wall-clock milliseconds.
///
/// An item whose file has not been read yet has no date of its own. Until
/// it has, it goes by its modified time as this computer's clock shows it.
pub(crate) fn item_date_sql() -> String {
    let offset_ms = i64::from(Local::now().offset().local_minus_utc()) * 1000;
    format!("COALESCE(date_ms, modified_ns / 1000000 + {offset_ms})")
}

impl Library {
    /// The item numbers of everything in `view`, in the order `sort` asks
    /// for. Four bytes per item, so 50,000 items is 200 KB.
    pub fn view_items(&self, view: View, sort: Sort) -> Result<Vec<u32>> {
        self.items_in_view(view, sort, false, Filter::default())
    }

    /// Like `view_items`, and includes hidden items when `show_hidden` is set.
    /// `filter` narrows the view. The usual filter changes nothing.
    pub fn items_in_view(
        &self,
        view: View,
        sort: Sort,
        show_hidden: bool,
        filter: Filter,
    ) -> Result<Vec<u32>> {
        match sort.by {
            SortBy::Name => sorted_by_name(
                self.view_rows::<i64>(view, "0", show_hidden, &filter)?,
                sort.descending,
            ),
            SortBy::Date => sorted_by_number(
                self.view_rows(view, &item_date_sql(), show_hidden, &filter)?,
                sort.descending,
            ),
            SortBy::Size => sorted_by_number(
                self.view_rows(view, "size", show_hidden, &filter)?,
                sort.descending,
            ),
        }
    }

    /// The number and name of every item in `view`, each with the value of
    /// `sort_value`, which is a column of the index or a sum over columns.
    fn view_rows<T>(
        &self,
        view: View,
        sort_value: &str,
        show_hidden: bool,
        filter: &Filter,
    ) -> Result<Vec<(i64, String, T)>>
    where
        T: rusqlite::types::FromSql,
    {
        let row = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?, row.get(2)?));
        let narrow = narrow_clause(filter);
        self.index.read(|connection| {
            // A folder that is hidden is rare. The usual library has none,
            // and then this is the same plain read as before, which is what
            // keeps a large view inside its time. A filter that is off adds
            // nothing to that read.
            let (from, hidden) = listing_clause(connection, show_hidden)?;
            match view {
                View::All => connection
                    .prepare_cached(&format!(
                        "SELECT items.id, items.name, {sort_value} {from} WHERE 1 = 1{hidden}{narrow}"
                    ))?
                    .query_map([], row)?
                    .collect(),
                View::Folder { folder_id } => connection
                    .prepare_cached(&format!(
                        "SELECT items.id, items.name, {sort_value} {from}
                         WHERE items.folder_id = ?1{hidden}{narrow}"
                    ))?
                    .query_map([folder_id], row)?
                    .collect(),
            }
        })
    }

    /// Where an item's file is and which kind it is, or `None` if the item
    /// is no longer in the index. Nothing on disk is looked at.
    pub fn item_file(&self, id: u32) -> Result<Option<(MediaKind, PathBuf)>> {
        self.index.read(|connection| {
            connection
                .prepare_cached(
                    "SELECT items.kind, items.name, folders.rel_path, library_folders.path
                     FROM items
                     JOIN folders ON folders.id = items.folder_id
                     JOIN library_folders ON library_folders.id = folders.library_folder_id
                     WHERE items.id = ?1",
                )?
                .query_row([id], |row| {
                    let rel_path: String = row.get(2)?;
                    let mut path = PathBuf::from(row.get::<_, String>(3)?);
                    path.extend(rel_path.split('/').filter(|part| !part.is_empty()));
                    path.push(row.get::<_, String>(1)?);
                    Ok((MediaKind::from_index_value(row.get(0)?), path))
                })
                .optional()
        })
    }

    /// Details of the given items, in the order asked. Items that no longer
    /// exist are left out.
    pub fn item_details(&self, ids: &[u32]) -> Result<Vec<ItemDetails>> {
        self.index.read(|connection| {
            let mut find = connection.prepare_cached(
                "SELECT items.name, items.kind, items.duration_ms, items.starred,
                        items.hidden OR EXISTS (
                            SELECT 1 FROM folders AS cover
                            WHERE cover.library_folder_id = folders.library_folder_id
                              AND cover.hidden = 1
                              AND (
                                cover.rel_path = ''
                                OR folders.rel_path = cover.rel_path
                                OR folders.rel_path LIKE cover.rel_path || '/%'
                              )
                        )
                 FROM items JOIN folders ON folders.id = items.folder_id
                 WHERE items.id = ?1",
            )?;
            let mut details = Vec::with_capacity(ids.len());
            for &id in ids {
                let mut rows = find.query([id])?;
                if let Some(row) = rows.next()? {
                    let kind = MediaKind::from_index_value(row.get(1)?);
                    let length: Option<i64> = row.get(2)?;
                    let starred: i64 = row.get(3)?;
                    let hidden: i64 = row.get(4)?;
                    details.push(ItemDetails {
                        id,
                        name: row.get(0)?,
                        kind,
                        duration_ms: length
                            .filter(|_| kind == MediaKind::Video)
                            .and_then(|length| u64::try_from(length).ok()),
                        starred: starred != 0,
                        hidden: hidden != 0,
                    });
                }
            }
            Ok(details)
        })
    }

    /// Every folder's items, each folder sorted on its own. The window lays
    /// the folders out in one continuous list, in whatever order the folder
    /// list is showing, and scrolls to a folder instead of asking for only
    /// that folder. Nothing here opens a file, so an online-only file is
    /// never downloaded.
    pub fn continuous_items(
        &self,
        sort: Sort,
        show_hidden: bool,
        filter: Filter,
    ) -> Result<Vec<FolderItems>> {
        let rows = self.continuous_rows(sort, show_hidden, &filter)?;
        group_by_folder(rows, sort)
    }

    /// Every item in the library, with the folder it is in, for
    /// `continuous_items`.
    fn continuous_rows(
        &self,
        sort: Sort,
        show_hidden: bool,
        filter: &Filter,
    ) -> Result<Vec<(i64, i64, String, i64)>> {
        let sort_value = match sort.by {
            SortBy::Name => "0".to_owned(),
            SortBy::Date => item_date_sql(),
            SortBy::Size => "items.size".to_owned(),
        };
        let row =
            |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?));
        let narrow = narrow_clause(filter);
        self.index.read(|connection| {
            let (from, hidden) = listing_clause(connection, show_hidden)?;
            connection
                .prepare_cached(&format!(
                    "SELECT items.id, items.folder_id, items.name, {sort_value}
                     {from} WHERE 1 = 1{hidden}{narrow}"
                ))?
                .query_map([], row)?
                .collect()
        })
    }
}

/// The items of one folder, already in the order the grid should show them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderItems {
    pub folder_id: u32,
    pub ids: Vec<u32>,
}

/// Groups `rows` of `(item id, folder id, name, sort number)` by folder and
/// sorts each folder. Folders come out in folder-number order; the window
/// rearranges them to match the folder list.
fn group_by_folder(mut rows: Vec<(i64, i64, String, i64)>, sort: Sort) -> Result<Vec<FolderItems>> {
    rows.sort_by_key(|row| row.1);
    let mut sections = Vec::new();
    while !rows.is_empty() {
        let folder_id = rows[0].1;
        let end = rows
            .iter()
            .position(|row| row.1 != folder_id)
            .unwrap_or(rows.len());
        let group = rows
            .drain(..end)
            .map(|(id, _, name, number)| (id, name, number))
            .collect();
        let ids = match sort.by {
            SortBy::Name => sorted_by_name(group, sort.descending)?,
            SortBy::Date | SortBy::Size => sorted_by_number(group, sort.descending)?,
        };
        if ids.is_empty() {
            continue;
        }
        let folder_id = u32::try_from(folder_id).map_err(|_| Error::TooManyItems)?;
        sections.push(FolderItems { folder_id, ids });
    }
    Ok(sections)
}

/// The bytes the window reads for a continuous list. First how many folders,
/// then each folder's number and how many items it has, then every item
/// number, folder by folder. Four bytes each, lowest byte first, which is
/// how the window reads them.
pub fn continuous_item_bytes(sections: &[FolderItems]) -> Result<Vec<u8>> {
    let items = sections
        .iter()
        .map(|section| section.ids.len())
        .sum::<usize>();
    let mut bytes = Vec::with_capacity(4 + sections.len() * 8 + items * 4);
    let folders = u32::try_from(sections.len()).map_err(|_| Error::TooManyItems)?;
    bytes.extend(folders.to_le_bytes());
    for section in sections {
        bytes.extend(section.folder_id.to_le_bytes());
        let count = u32::try_from(section.ids.len()).map_err(|_| Error::TooManyItems)?;
        bytes.extend(count.to_le_bytes());
    }
    for section in sections {
        for id in &section.ids {
            bytes.extend(id.to_le_bytes());
        }
    }
    Ok(bytes)
}

/// Orders items the way a file manager does: ignoring upper and lower case,
/// and with numbers in number order, so "IMG_9" comes before "IMG_10".
/// Items with equal names are ordered by when they were found.
fn sorted_by_name(rows: Vec<(i64, String, i64)>, descending: bool) -> Result<Vec<u32>> {
    let mut entries: Vec<(u32, usize)> = Vec::with_capacity(rows.len());
    for (position, (id, _, _)) in rows.iter().enumerate() {
        let id = u32::try_from(*id).map_err(|_| Error::TooManyItems)?;
        entries.push((id, position));
    }
    sort_by_name(&mut entries, &rows);
    if descending {
        entries.reverse();
    }
    Ok(entries.into_iter().map(|(id, _)| id).collect())
}

/// Puts `entries`, each an item number and its place in `rows`, in name
/// order.
fn sort_by_name<T>(entries: &mut [(u32, usize)], rows: &[(i64, String, T)]) {
    // All the sort keys live end to end in one buffer; each entry notes
    // where its key starts and ends. This avoids 50,000 small allocations.
    let mut keys: Vec<u8> = Vec::with_capacity(entries.len() * 16);
    let mut keyed: Vec<(usize, usize, u32, usize)> = Vec::with_capacity(entries.len());
    for &(id, position) in entries.iter() {
        let start = keys.len();
        push_name_sort_key(&mut keys, &rows[position].1);
        keyed.push((start, keys.len(), id, position));
    }
    keyed.sort_unstable_by(|a, b| keys[a.0..a.1].cmp(&keys[b.0..b.1]).then(a.2.cmp(&b.2)));
    for (entry, (_, _, id, position)) in entries.iter_mut().zip(keyed) {
        *entry = (id, position);
    }
}

/// Orders items by a number: a date or a size. Items with equal numbers,
/// such as photos taken in one burst, are put in name order.
fn sorted_by_number(rows: Vec<(i64, String, i64)>, descending: bool) -> Result<Vec<u32>> {
    let mut entries: Vec<(i64, u32, usize)> = Vec::with_capacity(rows.len());
    for (position, (id, _, number)) in rows.iter().enumerate() {
        let id = u32::try_from(*id).map_err(|_| Error::TooManyItems)?;
        entries.push((*number, id, position));
    }
    entries.sort_unstable();

    let mut sorted: Vec<(u32, usize)> = entries.iter().map(|&(_, id, at)| (id, at)).collect();
    let mut start = 0;
    while start < entries.len() {
        let number = entries[start].0;
        let end = start
            + entries[start..]
                .iter()
                .take_while(|entry| entry.0 == number)
                .count();
        if end - start > 1 {
            sort_by_name(&mut sorted[start..end], &rows);
        }
        start = end;
    }
    if descending {
        sorted.reverse();
    }
    Ok(sorted.into_iter().map(|(id, _)| id).collect())
}

/// Appends bytes that sort, compared plainly, in file-manager name order.
fn push_name_sort_key(key: &mut Vec<u8>, name: &str) {
    let mut rest = name;
    while let Some(first) = rest.chars().next() {
        if first.is_ascii_digit() {
            let end = rest
                .find(|character: char| !character.is_ascii_digit())
                .unwrap_or(rest.len());
            let (digits, after) = rest.split_at(end);
            let significant = digits.trim_start_matches('0');
            // A number is written as: a marker that sorts where digits do,
            // then how many digits it has, then the digits. A longer number
            // is a bigger number, so the length is compared first.
            key.push(b'0');
            key.extend_from_slice(&(significant.len() as u32).to_be_bytes());
            key.extend_from_slice(significant.as_bytes());
            rest = after;
        } else {
            let mut buffer = [0; 4];
            for lower in first.to_lowercase() {
                key.extend_from_slice(lower.encode_utf8(&mut buffer).as_bytes());
            }
            rest = &rest[first.len_utf8()..];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use std::sync::Arc;

    const BY_NAME: Sort = Sort {
        by: SortBy::Name,
        descending: false,
    };
    const BY_NAME_REVERSED: Sort = Sort {
        by: SortBy::Name,
        descending: true,
    };

    /// A library made from the given files, scanned and ready.
    fn library_with(files: &[&str]) -> (tempfile::TempDir, Arc<Library>) {
        let home = tempfile::tempdir().unwrap();
        let photos = home.path().join("Photos");
        for file in files {
            let path = photos.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"contents").unwrap();
        }
        let library = Library::open(&home.path().join("index.db"), Arc::new(|| {})).unwrap();
        library.add_folder(&photos).unwrap();
        library.wait_for_scans();
        (home, library)
    }

    fn names(library: &Library, view: View, sort: Sort) -> Vec<String> {
        let ids = library.view_items(view, sort).unwrap();
        library
            .item_details(&ids)
            .unwrap()
            .into_iter()
            .map(|details| details.name)
            .collect()
    }

    fn folder_id(library: &Library, rel_path: &str) -> i64 {
        let snapshot = library.snapshot().unwrap();
        snapshot.library_folders[0]
            .folders
            .iter()
            .find(|folder| folder.rel_path == rel_path)
            .unwrap_or_else(|| panic!("no folder {rel_path}"))
            .id
    }

    #[test]
    fn all_photos_lists_every_item_in_name_order() {
        let (_home, library) = library_with(&["b.jpg", "2019/Lisbon/c.mov", "2018/a.png"]);

        assert_eq!(
            names(&library, View::All, BY_NAME),
            ["a.png", "b.jpg", "c.mov"]
        );
        assert_eq!(
            names(&library, View::All, BY_NAME_REVERSED),
            ["c.mov", "b.jpg", "a.png"]
        );
    }

    #[test]
    fn a_folder_view_lists_only_what_is_directly_inside() {
        let (_home, library) = library_with(&[
            "top.jpg",
            "2019/Lisbon/b.jpg",
            "2019/Lisbon/a.jpg",
            "2019/Lisbon/Day 2/z.jpg",
            "2018/other.jpg",
        ]);

        let lisbon = View::Folder {
            folder_id: folder_id(&library, "2019/Lisbon"),
        };
        assert_eq!(names(&library, lisbon, BY_NAME), ["a.jpg", "b.jpg"]);
    }

    #[test]
    fn names_sort_like_a_file_manager() {
        let (_home, library) = library_with(&[
            "IMG_10.jpg",
            "IMG_9.jpg",
            "IMG_100.jpg",
            "img_11.jpg",
            "IMG_0012.jpg",
            "Zebra.jpg",
            "apple.jpg",
            "Élan.jpg",
            "2 cats.jpg",
            "10 cats.jpg",
            "_draft.jpg",
        ]);

        assert_eq!(
            names(&library, View::All, BY_NAME),
            [
                "2 cats.jpg",
                "10 cats.jpg",
                "_draft.jpg",
                "apple.jpg",
                "IMG_9.jpg",
                "IMG_10.jpg",
                "img_11.jpg",
                "IMG_0012.jpg",
                "IMG_100.jpg",
                "Zebra.jpg",
                "Élan.jpg",
            ]
        );
    }

    #[test]
    fn reversing_the_sort_reverses_the_whole_list() {
        let (_home, library) = library_with(&[
            "a/IMG_1.jpg",
            "b/IMG_1.jpg",
            "c/img_01.jpg",
            "a/IMG_2.jpg",
            "b/clip.mp4",
        ]);

        let forwards = library.view_items(View::All, BY_NAME).unwrap();
        let mut backwards = library.view_items(View::All, BY_NAME_REVERSED).unwrap();
        backwards.reverse();
        assert_eq!(forwards, backwards);
        assert_eq!(forwards.len(), 5);
    }

    #[test]
    fn sorting_by_size_puts_the_smallest_first_and_equal_sizes_in_name_order() {
        let home = tempfile::tempdir().unwrap();
        let photos = home.path().join("Photos");
        fs::create_dir_all(photos.join("deeper")).unwrap();
        for (name, size) in [
            ("large.jpg", 3000),
            ("small.jpg", 10),
            ("same_10.jpg", 500),
            ("same_9.jpg", 500),
            ("deeper/Same_1.mov", 500),
            ("medium.png", 800),
        ] {
            fs::write(photos.join(name), vec![0u8; size]).unwrap();
        }
        let library = Library::open(&home.path().join("index.db"), Arc::new(|| {})).unwrap();
        library.add_folder(&photos).unwrap();
        library.wait_for_scans();

        let by_size = |descending| Sort {
            by: SortBy::Size,
            descending,
        };
        assert_eq!(
            names(&library, View::All, by_size(false)),
            [
                "small.jpg",
                "Same_1.mov",
                "same_9.jpg",
                "same_10.jpg",
                "medium.png",
                "large.jpg"
            ]
        );
        assert_eq!(
            names(&library, View::All, by_size(true)),
            [
                "large.jpg",
                "medium.png",
                "same_10.jpg",
                "same_9.jpg",
                "Same_1.mov",
                "small.jpg"
            ]
        );
    }

    #[test]
    fn before_any_file_is_read_sorting_by_date_goes_by_modified_time() {
        let (home, library) = library_with(&["c.jpg", "a.jpg", "b.jpg"]);
        for (name, year) in [("a.jpg", 2010), ("b.jpg", 2001), ("c.jpg", 2020)] {
            fs::File::options()
                .write(true)
                .open(home.path().join("Photos").join(name))
                .unwrap()
                .set_modified(
                    std::time::UNIX_EPOCH
                        + std::time::Duration::from_secs((year - 1970) * 31_557_600),
                )
                .unwrap();
        }
        // The folder is listed again, as it is when the app next starts.
        let library_folder = library.snapshot().unwrap().library_folders[0].id;
        library.rescan_for_tests(library_folder);
        library.wait_for_scans();

        let by_date = |descending| Sort {
            by: SortBy::Date,
            descending,
        };
        assert_eq!(
            names(&library, View::All, by_date(false)),
            ["b.jpg", "a.jpg", "c.jpg"]
        );
        assert_eq!(
            names(&library, View::All, by_date(true)),
            ["c.jpg", "a.jpg", "b.jpg"]
        );
    }

    #[test]
    fn an_empty_or_unknown_view_is_an_empty_list() {
        let (_home, library) = library_with(&["notes.txt"]);

        assert!(library.view_items(View::All, BY_NAME).unwrap().is_empty());
        let unknown = View::Folder { folder_id: 12345 };
        assert!(library.view_items(unknown, BY_NAME).unwrap().is_empty());
    }

    #[test]
    fn details_come_back_in_the_order_asked_and_skip_missing_items() {
        let (_home, library) = library_with(&["a.jpg", "b.mov", "c.heic"]);
        let ids = library.view_items(View::All, BY_NAME).unwrap();
        library
            .index
            .write(|transaction| {
                transaction.execute(
                    "UPDATE items SET duration_ms = 42500 WHERE name = 'b.mov'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();

        let details = library
            .item_details(&[ids[2], 4_000_000, ids[1], ids[0]])
            .unwrap();

        assert_eq!(
            details,
            [
                ItemDetails {
                    id: ids[2],
                    name: "c.heic".into(),
                    kind: MediaKind::Photo,
                    duration_ms: None,
                    starred: false,
                    hidden: false,
                },
                ItemDetails {
                    id: ids[1],
                    name: "b.mov".into(),
                    kind: MediaKind::Video,
                    duration_ms: Some(42_500),
                    starred: false,
                    hidden: false,
                },
                ItemDetails {
                    id: ids[0],
                    name: "a.jpg".into(),
                    kind: MediaKind::Photo,
                    duration_ms: None,
                    starred: false,
                    hidden: false,
                },
            ]
        );
    }

    #[test]
    fn an_items_file_is_found_from_its_number() {
        let (home, library) = library_with(&["a.jpg", "2019/Lisbon/b.mov"]);
        let ids = library.view_items(View::All, BY_NAME).unwrap();
        let photos = dunce::canonicalize(home.path()).unwrap().join("Photos");

        assert_eq!(
            library.item_file(ids[0]).unwrap(),
            Some((MediaKind::Photo, photos.join("a.jpg")))
        );
        assert_eq!(
            library.item_file(ids[1]).unwrap(),
            Some((
                MediaKind::Video,
                photos.join("2019").join("Lisbon").join("b.mov")
            ))
        );
        assert_eq!(library.item_file(4_000_000).unwrap(), None);
    }

    #[test]
    fn views_and_details_cross_to_the_ui_in_the_agreed_shape() {
        let view: View = serde_json::from_str(r#"{ "kind": "all" }"#).unwrap();
        assert_eq!(view, View::All);
        let view: View = serde_json::from_str(r#"{ "kind": "folder", "folderId": 7 }"#).unwrap();
        assert_eq!(view, View::Folder { folder_id: 7 });
        let sort: Sort = serde_json::from_str(r#"{ "by": "name", "descending": true }"#).unwrap();
        assert_eq!(sort, BY_NAME_REVERSED);
        let sort: Sort = serde_json::from_str(r#"{ "by": "date", "descending": false }"#).unwrap();
        assert_eq!(sort.by, SortBy::Date);
        let sort: Sort = serde_json::from_str(r#"{ "by": "size", "descending": false }"#).unwrap();
        assert_eq!(sort.by, SortBy::Size);

        let details = ItemDetails {
            id: 3,
            name: "clip.mov".into(),
            kind: MediaKind::Video,
            duration_ms: Some(42_500),
            starred: false,
            hidden: false,
        };
        assert_eq!(
            serde_json::to_value(details).unwrap(),
            serde_json::json!({ "id": 3, "name": "clip.mov", "kind": "video", "durationMs": 42_500, "starred": false, "hidden": false })
        );
    }

    #[test]
    fn a_large_view_is_sorted_correctly() {
        let rows: Vec<(i64, String, i64)> = (1..=20_000)
            .rev()
            .map(|number| (number, format!("IMG_{number}.jpg"), 0))
            .collect();

        let sorted = sorted_by_name(rows, false).unwrap();

        assert_eq!(sorted, (1..=20_000).collect::<Vec<u32>>());
    }

    #[test]
    fn starring_and_hiding_leave_the_files_alone_and_change_the_view() {
        let (home, library) = library_with(&["a.jpg", "b.jpg", "2019/Lisbon/c.jpg"]);
        let ids = library.view_items(View::All, BY_NAME).unwrap();
        let before = fs::read(home.path().join("Photos/a.jpg")).unwrap();

        library.set_starred(&[ids[0]], true).unwrap();
        let details = library.item_details(&[ids[0]]).unwrap();
        assert!(details[0].starred);
        assert!(!details[0].hidden);

        library.set_hidden(&[ids[1]], true).unwrap();
        assert_eq!(names(&library, View::All, BY_NAME), ["a.jpg", "c.jpg"]);
        assert_eq!(names_showing(&library, true), ["a.jpg", "b.jpg", "c.jpg"]);
        let shown = library.item_details(&[ids[1]]).unwrap();
        assert!(shown[0].hidden);

        let folders = &library.snapshot().unwrap().library_folders[0].folders;
        let lisbon = folders
            .iter()
            .find(|folder| folder.rel_path == "2019/Lisbon")
            .unwrap();
        library.set_folder_hidden(lisbon.id, true).unwrap();
        assert_eq!(names(&library, View::All, BY_NAME), ["a.jpg"]);
        assert!(library.item_details(&[ids[2]]).unwrap()[0].hidden);
        assert_eq!(fs::read(home.path().join("Photos/a.jpg")).unwrap(), before);
    }

    #[test]
    fn a_star_survives_a_new_index_and_a_copied_folder() {
        let (home, library) = library_with(&["a.jpg", "b.jpg"]);
        let photos = home.path().join("Photos");
        let ids = library.view_items(View::All, BY_NAME).unwrap();
        let bytes = fs::read(photos.join("a.jpg")).unwrap();
        library.set_starred(&[ids[0]], true).unwrap();
        library.set_hidden(&[ids[1]], true).unwrap();
        let ini = fs::read_to_string(photos.join(".lightfolder.ini")).unwrap();
        assert!(ini.contains("[a.jpg]\nstar=yes\n"), "{ini}");
        assert!(ini.contains("[b.jpg]\nhidden=yes\n"), "{ini}");
        assert_eq!(fs::read(photos.join("a.jpg")).unwrap(), bytes);
        drop(library);
        fs::remove_file(home.path().join("index.db")).unwrap();
        let _ = fs::remove_file(home.path().join("index.db-wal"));
        let _ = fs::remove_file(home.path().join("index.db-shm"));

        let again = Library::open(&home.path().join("index.db"), Arc::new(|| {})).unwrap();
        again.add_folder(&photos).unwrap();
        again.wait_for_scans();
        let details = again
            .item_details(
                &again
                    .items_in_view(View::All, BY_NAME, true, Filter::default())
                    .unwrap(),
            )
            .unwrap();
        assert!(
            details
                .iter()
                .any(|item| item.name == "a.jpg" && item.starred)
        );
        assert!(
            details
                .iter()
                .any(|item| item.name == "b.jpg" && item.hidden)
        );

        let elsewhere = tempfile::tempdir().unwrap();
        let copied = elsewhere.path().join("Holiday");
        copy_folder(&photos, &copied);
        let third = Library::open(&elsewhere.path().join("index.db"), Arc::new(|| {})).unwrap();
        third.add_folder(&copied).unwrap();
        third.wait_for_scans();
        let details = third
            .item_details(
                &third
                    .items_in_view(View::All, BY_NAME, true, Filter::default())
                    .unwrap(),
            )
            .unwrap();
        assert!(
            details
                .iter()
                .any(|item| item.name == "a.jpg" && item.starred)
        );
        assert!(
            details
                .iter()
                .any(|item| item.name == "b.jpg" && item.hidden)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_written_keeps_the_mark_in_the_index() {
        use std::os::unix::fs::PermissionsExt;
        let (home, library) = library_with(&["a.jpg"]);
        let photos = home.path().join("Photos");
        let mode = fs::metadata(&photos).unwrap().permissions().mode();
        let mut permissions = fs::metadata(&photos).unwrap().permissions();
        permissions.set_mode(mode & !0o222);
        fs::set_permissions(&photos, permissions).unwrap();
        let id = library.view_items(View::All, BY_NAME).unwrap()[0];
        library.set_starred(&[id], true).unwrap();
        assert!(library.item_details(&[id]).unwrap()[0].starred);
        assert!(library.snapshot().unwrap().library_folders[0].marks_in_index_only);
        assert!(!photos.join(".lightfolder.ini").exists());
        let mut permissions = fs::metadata(&photos).unwrap().permissions();
        permissions.set_mode(mode);
        fs::set_permissions(&photos, permissions).unwrap();
    }

    fn copy_folder(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let dest = to.join(entry.file_name());
            if entry.path().is_dir() {
                copy_folder(&entry.path(), &dest);
            } else {
                fs::copy(entry.path(), dest).unwrap();
            }
        }
    }

    #[test]
    fn filters_keep_photos_stars_and_places() {
        let (home, library) = library_with(&["a.jpg", "b.jpg", "c.mov"]);
        let ids = library.view_items(View::All, BY_NAME).unwrap();
        library.set_starred(&[ids[0]], true).unwrap();
        library
            .index
            .write(|transaction| {
                transaction.execute(
                    "UPDATE items SET latitude = ?1, longitude = ?2 WHERE name = 'a.jpg'",
                    rusqlite::params![1.0, 2.0],
                )?;
                transaction.execute(
                    "UPDATE items SET latitude = 3.0, longitude = 4.0 WHERE name = 'c.mov'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();

        let photos = Filter {
            media: MediaFilter::Photos,
            ..Filter::default()
        };
        assert_eq!(names_filtered(&library, photos), ["a.jpg", "b.jpg"]);
        let videos = Filter {
            media: MediaFilter::Videos,
            ..Filter::default()
        };
        assert_eq!(names_filtered(&library, videos), ["c.mov"]);
        let starred = Filter {
            starred_only: true,
            ..Filter::default()
        };
        assert_eq!(names_filtered(&library, starred), ["a.jpg"]);
        let placed = Filter {
            geotagged_only: true,
            ..Filter::default()
        };
        assert_eq!(names_filtered(&library, placed), ["a.jpg", "c.mov"]);
        let _ = home;
    }

    fn names_filtered(library: &Library, filter: Filter) -> Vec<String> {
        let ids = library
            .items_in_view(View::All, BY_NAME, false, filter)
            .unwrap();
        library
            .item_details(&ids)
            .unwrap()
            .into_iter()
            .map(|item| item.name)
            .collect()
    }

    #[test]
    fn continuous_items_keep_each_folder_together() {
        let (_home, library) = library_with(&[
            "2019/Lisbon/b.jpg",
            "2019/Lisbon/a.jpg",
            "2018/Skiing/c.jpg",
            "2018/Skiing/a.jpg",
        ]);
        let sections = library
            .continuous_items(BY_NAME, false, Filter::default())
            .unwrap();
        let names_of = |ids: &[u32]| {
            library
                .item_details(ids)
                .unwrap()
                .into_iter()
                .map(|item| item.name)
                .collect::<Vec<_>>()
        };
        // Each folder is sorted on its own. They are not woven into one
        // name order, which would put both a.jpg together.
        assert_eq!(sections.len(), 2);
        assert!(
            sections
                .iter()
                .all(|section| names_of(&section.ids) == ["a.jpg", "b.jpg"]
                    || names_of(&section.ids) == ["a.jpg", "c.jpg"])
        );
        let bytes = continuous_item_bytes(&sections).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 2);
        let first_count = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        assert_eq!(first_count, 2);
    }

    fn names_showing(library: &Library, show_hidden: bool) -> Vec<String> {
        let ids = library
            .items_in_view(View::All, BY_NAME, show_hidden, Filter::default())
            .unwrap();
        library
            .item_details(&ids)
            .unwrap()
            .into_iter()
            .map(|item| item.name)
            .collect()
    }
}
