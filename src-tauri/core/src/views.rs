//! What the grid shows: the ordered list of items in a view, and the details
//! of the few items that are on screen (v1 plan, section 9).

use std::cmp::Ordering;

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sort {
    pub by: SortBy,
    pub descending: bool,
}

/// What a tile shows about one item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDetails {
    pub id: u32,
    pub name: String,
    pub kind: MediaKind,
}

impl Library {
    /// The item numbers of everything in `view`, in the order `sort` asks
    /// for. Four bytes per item, so 50,000 items is 200 KB.
    pub fn view_items(&self, view: View, sort: Sort) -> Result<Vec<u32>> {
        let rows: Vec<(i64, String)> = self.index.read(|connection| match view {
            View::All => connection
                .prepare_cached("SELECT id, name FROM items")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect(),
            View::Folder { folder_id } => connection
                .prepare_cached("SELECT id, name FROM items WHERE folder_id = ?1")?
                .query_map([folder_id], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect(),
        })?;

        match sort.by {
            SortBy::Name => sorted_by_name(rows, sort.descending),
        }
    }

    /// Details of the given items, in the order asked. Items that no longer
    /// exist are left out.
    pub fn item_details(&self, ids: &[u32]) -> Result<Vec<ItemDetails>> {
        self.index.read(|connection| {
            let mut find =
                connection.prepare_cached("SELECT name, kind FROM items WHERE id = ?1")?;
            let mut details = Vec::with_capacity(ids.len());
            for &id in ids {
                let mut rows = find.query([id])?;
                if let Some(row) = rows.next()? {
                    let kind: i64 = row.get(1)?;
                    details.push(ItemDetails {
                        id,
                        name: row.get(0)?,
                        kind: MediaKind::from_index_value(kind),
                    });
                }
            }
            Ok(details)
        })
    }
}

/// Orders items the way a file manager does: ignoring upper and lower case,
/// and with numbers in number order, so "IMG_9" comes before "IMG_10".
/// Items with equal names are ordered by when they were found.
fn sorted_by_name(rows: Vec<(i64, String)>, descending: bool) -> Result<Vec<u32>> {
    // All the sort keys live end to end in one buffer; each entry notes
    // where its key starts and ends. This avoids 50,000 small allocations.
    let mut keys: Vec<u8> = Vec::with_capacity(rows.len() * 16);
    let mut entries: Vec<(usize, usize, u32)> = Vec::with_capacity(rows.len());
    for (id, name) in &rows {
        let id = u32::try_from(*id).map_err(|_| Error::TooManyItems)?;
        let start = keys.len();
        push_name_sort_key(&mut keys, name);
        entries.push((start, keys.len(), id));
    }

    let compare = |a: &(usize, usize, u32), b: &(usize, usize, u32)| -> Ordering {
        keys[a.0..a.1].cmp(&keys[b.0..b.1]).then(a.2.cmp(&b.2))
    };
    if descending {
        entries.sort_unstable_by(|a, b| compare(b, a));
    } else {
        entries.sort_unstable_by(compare);
    }
    Ok(entries.into_iter().map(|(_, _, id)| id).collect())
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

        let details = library
            .item_details(&[ids[2], 4_000_000, ids[1], ids[0]])
            .unwrap();

        assert_eq!(
            details,
            [
                ItemDetails {
                    id: ids[2],
                    name: "c.heic".into(),
                    kind: MediaKind::Photo
                },
                ItemDetails {
                    id: ids[1],
                    name: "b.mov".into(),
                    kind: MediaKind::Video
                },
                ItemDetails {
                    id: ids[0],
                    name: "a.jpg".into(),
                    kind: MediaKind::Photo
                },
            ]
        );
    }

    #[test]
    fn views_and_details_cross_to_the_ui_in_the_agreed_shape() {
        let view: View = serde_json::from_str(r#"{ "kind": "all" }"#).unwrap();
        assert_eq!(view, View::All);
        let view: View = serde_json::from_str(r#"{ "kind": "folder", "folderId": 7 }"#).unwrap();
        assert_eq!(view, View::Folder { folder_id: 7 });
        let sort: Sort = serde_json::from_str(r#"{ "by": "name", "descending": true }"#).unwrap();
        assert_eq!(sort, BY_NAME_REVERSED);

        let details = ItemDetails {
            id: 3,
            name: "clip.mov".into(),
            kind: MediaKind::Video,
        };
        assert_eq!(
            serde_json::to_value(details).unwrap(),
            serde_json::json!({ "id": 3, "name": "clip.mov", "kind": "video" })
        );
    }

    #[test]
    fn a_large_view_is_sorted_correctly() {
        let rows: Vec<(i64, String)> = (1..=20_000)
            .rev()
            .map(|number| (number, format!("IMG_{number}.jpg")))
            .collect();

        let sorted = sorted_by_name(rows, false).unwrap();

        assert_eq!(sorted, (1..=20_000).collect::<Vec<u32>>());
    }
}
