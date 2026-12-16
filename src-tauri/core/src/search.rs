//! Finding a folder or a file by its name.
//!
//! The names already sit in the index, so a search never lists a disk and
//! never opens a file. Online-only files stay online-only. There is no
//! second copy of the names: a rename cannot leave the search behind, and
//! nothing is written back.

use std::cmp::Ordering;
use std::collections::HashSet;

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use crate::Result;
use crate::library::Library;

/// How many folders, and how many files, a search hands back. The best
/// matches are the ones kept.
const FOLDER_LIMIT: usize = 12;
const FILE_LIMIT: usize = 12;

/// A word shorter than this is taken only as written. "art" must not also
/// match "arm".
const FUZZY_MIN_CHARS: usize = 4;

/// Bands sit far enough apart that a bonus for a shorter name cannot lift
/// a typo over a plain match.
const EXACT: i32 = 900_000;
const PREFIX: i32 = 800_000;
const WORD: i32 = 700_000;
const WORD_PREFIX: i32 = 600_000;
const SUBSTRING: i32 = 500_000;
const FUZZY: i32 = 200_000;

/// One folder or file the search found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NameHit {
    pub kind: NameHitKind,
    /// The folder's own number, or the file's. A folder that only holds
    /// other folders has no row of its own, so this is the folder the grid
    /// opens instead.
    pub id: i64,
    /// The folder's own name, or the file's name, as stored.
    pub name: String,
    /// Where it sits, for the line under the name. Empty for an added folder.
    pub place: String,
    /// The folder a file is in. For a folder, the same as `jump_folder_id`
    /// when that folder has photos of its own.
    pub folder_id: i64,
    pub library_folder_id: i64,
    /// Path below the added folder. For a file, the path of the folder it
    /// is in. Empty for the added folder itself.
    pub rel_path: String,
    /// The folder the grid scrolls to. For a folder that only holds other
    /// folders, the first folder inside it that has photos.
    pub jump_folder_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NameHitKind {
    Folder,
    File,
}

struct Ranked {
    score: i32,
    hit: NameHit,
}

struct Prepared {
    /// The whole query, folded, for an exact or prefix match.
    raw: String,
    tokens: Vec<String>,
}

struct FolderRec {
    id: i64,
    library_folder_id: i64,
    rel_path: String,
    item_count: i64,
    root: String,
}

impl Library {
    /// Folders whose names match `query`, then files. Best match first in
    /// each group. Reads the index only.
    pub fn search_names(&self, query: &str, show_hidden: bool) -> Result<Vec<NameHit>> {
        let Some(prepared) = prepare(query) else {
            return Ok(Vec::new());
        };
        self.index.read(|connection| {
            let covers = if show_hidden {
                Vec::new()
            } else {
                hidden_covers(connection)?
            };
            let folders = load_folders(connection, &covers)?;
            let mut found = rank_folders(&folders, &prepared);
            found.extend(rank_files(
                connection,
                &folders,
                &covers,
                show_hidden,
                &prepared,
            )?);
            Ok(found)
        })
    }
}

fn prepare(query: &str) -> Option<Prepared> {
    let folded = fold(query.trim());
    let raw: String = folded.chars().take(80).collect();
    let tokens: Vec<String> = raw.split_whitespace().take(8).map(str::to_owned).collect();
    if tokens.is_empty() {
        None
    } else {
        Some(Prepared { raw, tokens })
    }
}

fn hidden_covers(connection: &rusqlite::Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    let mut statement =
        connection.prepare("SELECT library_folder_id, rel_path FROM folders WHERE hidden = 1")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

fn load_folders(
    connection: &rusqlite::Connection,
    covers: &[(i64, String)],
) -> rusqlite::Result<Vec<FolderRec>> {
    let mut statement = connection.prepare(
        "SELECT folders.id, folders.library_folder_id, folders.rel_path,
                folders.item_count, library_folders.path
         FROM folders
         JOIN library_folders ON library_folders.id = folders.library_folder_id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(FolderRec {
            id: row.get(0)?,
            library_folder_id: row.get(1)?,
            rel_path: row.get(2)?,
            item_count: row.get(3)?,
            root: row.get(4)?,
        })
    })?;
    let mut folders = Vec::new();
    for folder in rows {
        let folder = folder?;
        if !covered(covers, folder.library_folder_id, &folder.rel_path) {
            folders.push(folder);
        }
    }
    Ok(folders)
}

/// A hidden folder covers itself and everything inside it.
fn covered(covers: &[(i64, String)], library_id: i64, rel: &str) -> bool {
    covers.iter().any(|(id, path)| {
        *id == library_id
            && (path.is_empty()
                || rel == path
                || (rel.len() > path.len()
                    && rel.starts_with(path.as_str())
                    && rel.as_bytes()[path.len()] == b'/'))
    })
}

fn rank_folders(folders: &[FolderRec], query: &Prepared) -> Vec<NameHit> {
    let mut seen = HashSet::new();
    let mut ranked = Vec::new();
    for folder in folders {
        seen.insert((folder.library_folder_id, folder.rel_path.clone()));
        push_folder(
            &mut ranked,
            folders,
            query,
            folder.library_folder_id,
            &folder.rel_path,
            &folder.root,
            Some(folder.id),
        );
    }
    // The tree shows a folder that only holds other folders, even though
    // the index has no row for it. Its name is the front of a child's path.
    let mut extras = Vec::new();
    for folder in folders {
        let mut prefix = String::new();
        let parts: Vec<&str> = folder
            .rel_path
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        if parts.len() <= 1 {
            continue;
        }
        for part in &parts[..parts.len() - 1] {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if seen.insert((folder.library_folder_id, prefix.clone())) {
                extras.push((
                    folder.library_folder_id,
                    prefix.clone(),
                    folder.root.clone(),
                ));
            }
        }
    }
    for (library_folder_id, rel_path, root) in extras {
        push_folder(
            &mut ranked,
            folders,
            query,
            library_folder_id,
            &rel_path,
            &root,
            None,
        );
    }
    // The added folder's own name, when nothing sits directly in it.
    let mut roots = Vec::new();
    for folder in folders {
        if roots.iter().any(|(id, _)| *id == folder.library_folder_id) {
            continue;
        }
        roots.push((folder.library_folder_id, folder.root.clone()));
    }
    for (library_folder_id, root) in roots {
        if seen.contains(&(library_folder_id, String::new())) {
            continue;
        }
        push_folder(
            &mut ranked,
            folders,
            query,
            library_folder_id,
            "",
            &root,
            None,
        );
    }
    finish(&mut ranked, FOLDER_LIMIT)
}

fn push_folder(
    ranked: &mut Vec<Ranked>,
    folders: &[FolderRec],
    query: &Prepared,
    library_folder_id: i64,
    rel_path: &str,
    root: &str,
    own_id: Option<i64>,
) {
    let name = display_name(rel_path, root);
    if name.is_empty() {
        return;
    }
    let folded = fold(&name);
    let Some(score) = score_folded(query, &folded) else {
        return;
    };
    // Nothing to open when no folder under this name has a photo.
    let Some(jump_folder_id) = jump_target(folders, library_folder_id, rel_path) else {
        return;
    };
    let id = own_id.unwrap_or(jump_folder_id);
    ranked.push(Ranked {
        score,
        hit: NameHit {
            kind: NameHitKind::Folder,
            id,
            name,
            place: place(root, rel_path, false),
            folder_id: jump_folder_id,
            library_folder_id,
            rel_path: rel_path.to_owned(),
            jump_folder_id: Some(jump_folder_id),
        },
    });
}

/// The first folder under `rel` that has photos of its own.
fn jump_target(folders: &[FolderRec], library_id: i64, rel: &str) -> Option<i64> {
    let mut best: Option<&FolderRec> = None;
    for folder in folders {
        if folder.library_folder_id != library_id || folder.item_count <= 0 {
            continue;
        }
        if !under(folder.rel_path.as_str(), rel) {
            continue;
        }
        best = Some(match best {
            None => folder,
            Some(current) if folder.rel_path.to_lowercase() < current.rel_path.to_lowercase() => {
                folder
            }
            Some(current) => current,
        });
    }
    best.map(|folder| folder.id)
}

fn under(path: &str, prefix: &str) -> bool {
    if prefix.is_empty() {
        return true;
    }
    path == prefix
        || (path.len() > prefix.len()
            && path.starts_with(prefix)
            && path.as_bytes()[prefix.len()] == b'/')
}

fn rank_files(
    connection: &rusqlite::Connection,
    folders: &[FolderRec],
    covers: &[(i64, String)],
    show_hidden: bool,
    query: &Prepared,
) -> rusqlite::Result<Vec<NameHit>> {
    let visible: HashSet<i64> = folders.iter().map(|folder| folder.id).collect();
    let mut statement = connection.prepare(
        "SELECT items.id, items.name, items.hidden, items.folder_id,
                folders.rel_path, folders.library_folder_id, library_folders.path
         FROM items
         JOIN folders ON folders.id = items.folder_id
         JOIN library_folders ON library_folders.id = folders.library_folder_id",
    )?;
    let mut rows = statement.query([])?;
    let mut folded = String::new();
    let mut ranked = Vec::new();
    while let Some(row) = rows.next()? {
        let hidden: i64 = row.get(2)?;
        if hidden != 0 && !show_hidden {
            continue;
        }
        let folder_id: i64 = row.get(3)?;
        if !visible.contains(&folder_id) {
            continue;
        }
        let library_folder_id: i64 = row.get(5)?;
        let rel_path: String = row.get(4)?;
        if covered(covers, library_folder_id, &rel_path) {
            continue;
        }
        let name: String = row.get(1)?;
        fold_into(&mut folded, &name);
        let Some(score) = score_file(query, &folded) else {
            continue;
        };
        let id: i64 = row.get(0)?;
        let root: String = row.get(6)?;
        keep_best(
            &mut ranked,
            FILE_LIMIT,
            Ranked {
                score,
                hit: NameHit {
                    kind: NameHitKind::File,
                    id,
                    name,
                    place: place(&root, &rel_path, true),
                    folder_id,
                    library_folder_id,
                    rel_path,
                    jump_folder_id: Some(folder_id),
                },
            },
        );
    }
    Ok(finish(&mut ranked, FILE_LIMIT))
}

fn finish(ranked: &mut Vec<Ranked>, limit: usize) -> Vec<NameHit> {
    ranked.sort_by(cmp_ranked);
    ranked.truncate(limit);
    ranked.drain(..).map(|ranked| ranked.hit).collect()
}

fn keep_best(best: &mut Vec<Ranked>, limit: usize, ranked: Ranked) {
    if best.len() < limit {
        best.push(ranked);
        return;
    }
    let Some(worst) = best
        .iter()
        .enumerate()
        .max_by(|(_, left), (_, right)| cmp_ranked(left, right))
        .map(|(index, _)| index)
    else {
        return;
    };
    if cmp_ranked(&ranked, &best[worst]).is_lt() {
        best[worst] = ranked;
    }
}

/// Better matches sort first.
fn cmp_ranked(left: &Ranked, right: &Ranked) -> Ordering {
    right
        .score
        .cmp(&left.score)
        .then_with(|| {
            left.hit
                .name
                .to_lowercase()
                .cmp(&right.hit.name.to_lowercase())
        })
        .then_with(|| left.hit.rel_path.cmp(&right.hit.rel_path))
        .then_with(|| left.hit.id.cmp(&right.hit.id))
}

fn display_name(rel: &str, root: &str) -> String {
    if rel.is_empty() {
        last_segment(root).to_owned()
    } else {
        last_segment(rel).to_owned()
    }
}

fn last_segment(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

/// `leaf` includes the folder's own name. A folder's place is its parent.
fn place(root: &str, rel: &str, leaf: bool) -> String {
    if rel.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    let root_name = last_segment(root);
    if !root_name.is_empty() {
        parts.push(root_name);
    }
    let segments: Vec<&str> = rel.split('/').filter(|part| !part.is_empty()).collect();
    let shown = if leaf || segments.is_empty() {
        segments.as_slice()
    } else {
        &segments[..segments.len() - 1]
    };
    parts.extend(shown.iter().copied());
    parts.join(" / ")
}

fn score_file(query: &Prepared, folded_name: &str) -> Option<i32> {
    let mut best = score_folded(query, folded_name);
    if let Some(stem) = file_stem(folded_name)
        && let Some(stem_score) = score_folded(query, stem)
    {
        best = Some(best.map_or(stem_score, |have| have.max(stem_score)));
    }
    best
}

/// The name without a short ending such as `.jpg`, so "cat" matches `cat.JPG`.
fn file_stem(folded: &str) -> Option<&str> {
    let dot = folded.rfind('.')?;
    if dot == 0 {
        return None;
    }
    let extension = &folded[dot + 1..];
    if (1..=5).contains(&extension.len())
        && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
    {
        Some(&folded[..dot])
    } else {
        None
    }
}

fn score_folded(query: &Prepared, name: &str) -> Option<i32> {
    if name.is_empty() {
        return None;
    }
    if name == query.raw {
        return Some(rank(EXACT, 0, name));
    }
    if query.tokens.len() == 1 {
        return score_token(&query.tokens[0], name);
    }
    if name.starts_with(&query.raw) {
        return Some(rank(PREFIX, 0, name));
    }
    let mut worst: Option<i32> = None;
    for token in &query.tokens {
        let score = score_token(token, name)?;
        worst = Some(worst.map_or(score, |have| have.min(score)));
    }
    worst
}

fn score_token(token: &str, name: &str) -> Option<i32> {
    if token.is_empty() || name.is_empty() {
        return None;
    }
    if name == token {
        return Some(rank(EXACT, 0, name));
    }
    if name.starts_with(token) {
        return Some(rank(PREFIX, 0, name));
    }
    let mut best: Option<i32> = None;
    for_each_word(name, |at, word| {
        if word == token {
            best = Some(max_score(best, rank(WORD, at, name)));
        } else if word.starts_with(token) {
            best = Some(max_score(best, rank(WORD_PREFIX, at, name)));
        }
    });
    if let Some(at) = name.find(token) {
        best = Some(max_score(best, rank(SUBSTRING, at, name)));
    }
    if best.is_some() {
        return best;
    }
    let allowance = fuzzy_limit(token);
    if allowance == 0 {
        return None;
    }
    let distance = fuzzy_distance(token, name, allowance)?;
    let penalty = i32::try_from(distance).unwrap_or(2) * 40;
    Some(rank(FUZZY, 0, name) - penalty)
}

fn max_score(best: Option<i32>, score: i32) -> i32 {
    best.map_or(score, |have| have.max(score))
}

fn rank(base: i32, at: usize, name: &str) -> i32 {
    let earlier = 400 - i32::try_from(at.min(400)).unwrap_or(400);
    let shorter = 200 - i32::try_from(name.chars().count().min(200)).unwrap_or(200);
    base + earlier + shorter
}

fn fuzzy_limit(token: &str) -> usize {
    // A symbol is taken as written. "100%" must not also match "1000",
    // the way a SQL LIKE pattern would.
    if !token.chars().all(char::is_alphanumeric) {
        return 0;
    }
    let count = token.chars().count();
    if count < FUZZY_MIN_CHARS {
        0
    } else if count < 8 {
        1
    } else {
        2
    }
}

fn for_each_word(name: &str, mut visit: impl FnMut(usize, &str)) {
    let mut start: Option<usize> = None;
    for (index, character) in name.char_indices() {
        if character.is_alphanumeric() {
            if start.is_none() {
                start = Some(index);
            }
        } else if let Some(from) = start.take() {
            visit(from, &name[from..index]);
        }
    }
    if let Some(from) = start {
        visit(from, &name[from..]);
    }
}

fn fuzzy_distance(token: &str, name: &str, max: usize) -> Option<usize> {
    if !shares_bigram(token, name) {
        return None;
    }
    let token_chars: Vec<char> = token.chars().collect();
    let name_chars: Vec<char> = name.chars().collect();
    let mut best: Option<usize> = None;
    let mut word_start: Option<usize> = None;
    for (index, character) in name_chars.iter().enumerate() {
        if character.is_alphanumeric() {
            if word_start.is_none() {
                word_start = Some(index);
            }
        } else if let Some(from) = word_start.take() {
            note_distance(&mut best, &token_chars, &name_chars[from..index], max);
        }
    }
    if let Some(from) = word_start {
        note_distance(&mut best, &token_chars, &name_chars[from..], max);
    }
    if best.is_some() {
        return best;
    }
    // A typo inside a longer name, such as "artwrk" in "myartwork".
    if name_chars.len() > 48 {
        return None;
    }
    let length = token_chars.len();
    let shortest = length.saturating_sub(max).max(1);
    let longest = (length + max).min(name_chars.len());
    for window in shortest..=longest {
        if name_chars.len() < window {
            continue;
        }
        for start in 0..=name_chars.len() - window {
            if note_distance(
                &mut best,
                &token_chars,
                &name_chars[start..start + window],
                max,
            ) {
                return best;
            }
        }
    }
    best
}

/// Records how far `slice` is from `token`. True when the distance is zero,
/// so the caller can stop.
fn note_distance(best: &mut Option<usize>, token: &[char], slice: &[char], max: usize) -> bool {
    if slice.len().abs_diff(token.len()) > max {
        return false;
    }
    let Some(distance) = damerau(token, slice, max) else {
        return false;
    };
    let next = match *best {
        Some(have) => have.min(distance),
        None => distance,
    };
    *best = Some(next);
    next == 0
}

fn shares_bigram(token: &str, name: &str) -> bool {
    let token: Vec<char> = token.chars().collect();
    if token.len() < 2 {
        return true;
    }
    let name: Vec<char> = name.chars().collect();
    if name.len() < 2 {
        return false;
    }
    for index in 0..token.len() - 1 {
        let first = token[index];
        let second = token[index + 1];
        for at in 0..name.len() - 1 {
            if name[at] == first && name[at + 1] == second {
                return true;
            }
        }
    }
    false
}

/// Insert, delete, substitute, or an adjacent swap, counted as one. Stops
/// once every way to finish is already past `max`.
fn damerau(left: &[char], right: &[char], max: usize) -> Option<usize> {
    let rows = left.len();
    let cols = right.len();
    if rows.abs_diff(cols) > max {
        return None;
    }
    let mut previous_previous = vec![0usize; cols + 1];
    let mut previous = vec![0usize; cols + 1];
    let mut current = vec![0usize; cols + 1];
    for (column, cell) in previous.iter_mut().enumerate() {
        *cell = column;
    }
    for row in 1..=rows {
        current[0] = row;
        let mut best_in_row = current[0];
        for column in 1..=cols {
            let cost = usize::from(left[row - 1] != right[column - 1]);
            let mut distance = (previous[column] + 1)
                .min(current[column - 1] + 1)
                .min(previous[column - 1] + cost);
            if row > 1
                && column > 1
                && left[row - 1] == right[column - 2]
                && left[row - 2] == right[column - 1]
            {
                distance = distance.min(previous_previous[column - 2] + 1);
            }
            current[column] = distance;
            best_in_row = best_in_row.min(distance);
        }
        if best_in_row > max {
            return None;
        }
        std::mem::swap(&mut previous_previous, &mut previous);
        std::mem::swap(&mut previous, &mut current);
    }
    let distance = previous[cols];
    if distance <= max {
        Some(distance)
    } else {
        None
    }
}

fn is_combining(character: char) -> bool {
    matches!(
        character,
        '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE20}'..='\u{FE2F}'
    )
}

fn fold(text: &str) -> String {
    let mut out = String::new();
    fold_into(&mut out, text);
    out
}

fn fold_into(out: &mut String, text: &str) {
    out.clear();
    if text.is_ascii() {
        out.extend(text.chars().map(|character| character.to_ascii_lowercase()));
        return;
    }
    let lowered = text.to_lowercase();
    for character in lowered.nfd() {
        if is_combining(character) {
            continue;
        }
        match character {
            'ø' => out.push('o'),
            'ł' => out.push('l'),
            'đ' | 'ð' => out.push('d'),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            'ß' => out.push_str("ss"),
            'þ' => out.push_str("th"),
            'ı' => out.push('i'),
            other => out.push(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::Arc;

    use rusqlite::params;

    fn names_of(kind: NameHitKind, hits: &[NameHit]) -> Vec<&str> {
        hits.iter()
            .filter(|hit| hit.kind == kind)
            .map(|hit| hit.name.as_str())
            .collect()
    }

    /// An index with these folders and files, and no files on disk.
    /// `folders` is `(rel_path, file names)`.
    fn index_with(folders: &[(&str, &[&str])]) -> (tempfile::TempDir, Arc<Library>) {
        let home = tempfile::tempdir().unwrap();
        let library = Library::open(&home.path().join("index.db"), Arc::new(|| {})).unwrap();
        let stored: Vec<(String, Vec<String>)> = folders
            .iter()
            .map(|(rel, names)| {
                (
                    (*rel).to_owned(),
                    names.iter().map(|name| (*name).to_owned()).collect(),
                )
            })
            .collect();
        library
            .index
            .write(move |transaction| {
                transaction.execute(
                    "INSERT INTO library_folders (path, added_at_ms)
                     VALUES ('/lightfolder-search-test/does-not-exist/Pictures', 0)",
                    [],
                )?;
                let library_id: i64 =
                    transaction
                        .query_row("SELECT id FROM library_folders", [], |row| row.get(0))?;
                for (rel, names) in stored {
                    transaction.execute(
                        "INSERT INTO folders (library_folder_id, rel_path, item_count)
                         VALUES (?1, ?2, ?3)",
                        params![library_id, rel, i64::try_from(names.len()).unwrap()],
                    )?;
                    let folder_id = transaction.last_insert_rowid();
                    for name in names {
                        transaction.execute(
                            "INSERT INTO items (folder_id, name, kind, size, modified_ns)
                             VALUES (?1, ?2, 0, 10, 0)",
                            params![folder_id, name],
                        )?;
                    }
                }
                Ok(())
            })
            .unwrap();
        (home, library)
    }

    #[test]
    fn art_finds_those_folders_best_match_first_and_not_the_disk() {
        let root = Path::new("/lightfolder-search-test/does-not-exist/Pictures");
        assert!(
            !root.exists(),
            "this test is the proof search does not need the folders to be on disk"
        );
        let (_home, library) = index_with(&[
            ("Art", &["a.jpg"]),
            ("Artwork", &["a.jpg"]),
            ("My Art Stuff", &["a.jpg"]),
            ("Martial arts 2019", &["a.jpg"]),
            ("Skiing", &["a.jpg"]),
            ("Arm", &["a.jpg"]),
        ]);
        let hits = library.search_names("Art", false).unwrap();
        assert_eq!(
            names_of(NameHitKind::Folder, &hits),
            ["Art", "Artwork", "My Art Stuff", "Martial arts 2019"]
        );
        assert!(
            names_of(NameHitKind::Folder, &hits)
                .iter()
                .all(|name| *name != "Skiing")
        );
        assert!(
            names_of(NameHitKind::Folder, &hits)
                .iter()
                .all(|name| *name != "Arm")
        );
        // Capitals do not matter, and the same order comes back.
        let again = library.search_names("art", false).unwrap();
        assert_eq!(
            names_of(NameHitKind::Folder, &again),
            names_of(NameHitKind::Folder, &hits)
        );
    }

    #[test]
    fn a_typo_and_words_out_of_order_still_find_the_folder() {
        let (_home, library) = index_with(&[
            ("Artwork", &["a.jpg"]),
            ("Art", &["a.jpg"]),
            ("Martial arts 2019", &["a.jpg"]),
            ("Skiing", &["a.jpg"]),
        ]);
        assert_eq!(
            names_of(
                NameHitKind::Folder,
                &library.search_names("artwrk", false).unwrap()
            ),
            ["Artwork"]
        );
        // A swapped pair of letters is the same kind of small typo.
        assert_eq!(
            names_of(
                NameHitKind::Folder,
                &library.search_names("artwrok", false).unwrap()
            ),
            ["Artwork"]
        );
        assert_eq!(
            names_of(
                NameHitKind::Folder,
                &library.search_names("2019 art", false).unwrap()
            ),
            ["Martial arts 2019"]
        );
        assert!(
            library
                .search_names("artwrk", false)
                .unwrap()
                .iter()
                .all(|hit| hit.name != "Art" && hit.name != "Skiing")
        );
    }

    #[test]
    fn accents_are_ignored_and_a_percent_sign_is_not_a_wildcard() {
        let (_home, library) = index_with(&[
            ("Café", &["Café.jpg", "100%.jpg", "1000.jpg"]),
            ("Strasse", &["Straße.png"]),
        ]);
        let cafe = library.search_names("cafe", false).unwrap();
        assert_eq!(names_of(NameHitKind::Folder, &cafe), ["Café"]);
        assert_eq!(names_of(NameHitKind::File, &cafe), ["Café.jpg"]);
        assert_eq!(
            names_of(
                NameHitKind::File,
                &library.search_names("100%", false).unwrap()
            ),
            ["100%.jpg"]
        );
        assert_eq!(
            names_of(
                NameHitKind::File,
                &library.search_names("strasse", false).unwrap()
            ),
            ["Straße.png"]
        );
    }

    #[test]
    fn a_folder_that_only_holds_other_folders_is_found() {
        let (_home, library) = index_with(&[("Art/Sketches", &["pencil.jpg"])]);
        let hits = library.search_names("art", false).unwrap();
        let art = hits
            .iter()
            .find(|hit| hit.kind == NameHitKind::Folder && hit.name == "Art")
            .expect("Art");
        assert_eq!(art.rel_path, "Art");
        assert_eq!(art.place, "Pictures");
        let jump = art.jump_folder_id.expect("a folder of photos inside Art");
        let rel: String = library
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT rel_path FROM folders WHERE id = ?1",
                    [jump],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(rel, "Art/Sketches");
        assert!(hits.iter().all(|hit| hit.name != "Sketches"));
    }

    #[test]
    fn folders_are_listed_before_files() {
        let (_home, library) = index_with(&[("Art", &["Art.jpg", "other.jpg"])]);
        let hits = library.search_names("art", false).unwrap();
        assert!(hits.len() >= 2);
        assert_eq!(hits[0].kind, NameHitKind::Folder);
        assert!(
            hits.iter()
                .any(|hit| hit.kind == NameHitKind::File && hit.name == "Art.jpg")
        );
        let mut seen_file = false;
        for hit in &hits {
            if hit.kind == NameHitKind::File {
                seen_file = true;
            }
            if hit.kind == NameHitKind::Folder {
                assert!(!seen_file, "a folder came after a file");
            }
        }
    }

    #[test]
    fn hidden_folders_and_files_stay_out_until_asked_for() {
        let (_home, library) = index_with(&[
            ("Art", &["shown.jpg", "secret.jpg"]),
            ("Art/Sketches", &["pencil.jpg"]),
        ]);
        library
            .index
            .write(|transaction| {
                transaction.execute(
                    "UPDATE folders SET hidden = 1 WHERE rel_path = 'Art/Sketches'",
                    [],
                )?;
                transaction.execute("UPDATE items SET hidden = 1 WHERE name = 'secret.jpg'", [])?;
                Ok(())
            })
            .unwrap();
        let plain = library.search_names("art", false).unwrap();
        assert!(names_of(NameHitKind::Folder, &plain).contains(&"Art"));
        assert!(!names_of(NameHitKind::Folder, &plain).contains(&"Sketches"));
        let shown = library.search_names("shown", false).unwrap();
        assert!(names_of(NameHitKind::File, &shown).contains(&"shown.jpg"));
        let secret = library.search_names("secret", false).unwrap();
        assert!(names_of(NameHitKind::File, &secret).is_empty());
        let pencil = library.search_names("pencil", false).unwrap();
        assert!(names_of(NameHitKind::File, &pencil).is_empty());

        let everything = library.search_names("sketches", true).unwrap();
        assert!(names_of(NameHitKind::Folder, &everything).contains(&"Sketches"));
        let secret_shown = library.search_names("secret", true).unwrap();
        assert!(names_of(NameHitKind::File, &secret_shown).contains(&"secret.jpg"));
        let pencil_shown = library.search_names("pencil", true).unwrap();
        assert!(names_of(NameHitKind::File, &pencil_shown).contains(&"pencil.jpg"));
    }

    #[test]
    fn hiding_a_parent_hides_the_folders_inside_it() {
        let (_home, library) =
            index_with(&[("Art", &["a.jpg"]), ("Art/Sketches", &["pencil.jpg"])]);
        library
            .index
            .write(|transaction| {
                transaction.execute("UPDATE folders SET hidden = 1 WHERE rel_path = 'Art'", [])?;
                Ok(())
            })
            .unwrap();
        assert!(library.search_names("sketch", false).unwrap().is_empty());
        assert!(
            library
                .search_names("art", false)
                .unwrap()
                .iter()
                .all(|hit| hit.rel_path != "Art" && !hit.rel_path.starts_with("Art/"))
        );
        let shown = library.search_names("art", true).unwrap();
        assert!(names_of(NameHitKind::Folder, &shown).contains(&"Art"));
    }

    #[test]
    fn only_the_best_dozen_folders_are_kept() {
        let many: Vec<(String, Vec<&str>)> = (0..15)
            .map(|number| (format!("Art {number:02}"), vec!["a.jpg"]))
            .collect();
        let borrowed: Vec<(&str, Vec<&str>)> = many
            .iter()
            .map(|(rel, names)| (rel.as_str(), names.clone()))
            .collect();
        let refs: Vec<(&str, &[&str])> = borrowed
            .iter()
            .map(|(rel, names)| (*rel, names.as_slice()))
            .collect();
        let (_home, library) = index_with(&refs);
        let hits = library.search_names("art", false).unwrap();
        assert_eq!(names_of(NameHitKind::Folder, &hits).len(), FOLDER_LIMIT);
    }

    #[test]
    fn an_empty_query_finds_nothing() {
        let (_home, library) = index_with(&[("Art", &["a.jpg"])]);
        assert!(library.search_names("   ", false).unwrap().is_empty());
    }

    #[test]
    fn folding_drops_accents_and_case() {
        assert_eq!(fold("Café"), "cafe");
        assert_eq!(fold("ART"), "art");
        assert_eq!(fold("Straße"), "strasse");
        assert_eq!(fold("Łódź"), "lodz");
        assert_eq!(fold("Åland"), "aland");
    }
}
