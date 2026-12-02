//! The small hidden file a folder keeps so stars and hidden marks survive
//! a new index or a copied folder. Photos and videos are never opened here.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Marks for one folder, as `.lightfolder.ini` records them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderMarks {
    /// The folder itself is hidden, and so is everything inside it.
    pub hidden: bool,
    /// File name to (starred, hidden). Only names with a mark are listed.
    pub files: Vec<(String, bool, bool)>,
    /// A turn Lightfolder remembers, 1 to 8, for a file it did not change.
    pub turns: Vec<(String, u8)>,
}

impl FolderMarks {
    pub fn is_empty(&self) -> bool {
        !self.hidden && self.files.is_empty() && self.turns.is_empty()
    }

    pub fn turn(&self, name: &str) -> Option<u8> {
        self.turns
            .iter()
            .find(|(file, _)| file == name)
            .map(|(_, turn)| *turn)
    }

    pub fn file(&self, name: &str) -> Option<(bool, bool)> {
        self.files
            .iter()
            .find(|(file, _, _)| file == name)
            .map(|(_, starred, hidden)| (*starred, *hidden))
    }
}

/// Reads the folder file. A missing file is no marks. A file that cannot
/// be read, or that is not the form this app writes, is also no marks:
/// a stranger's text must not hide a photo.
pub fn read_marks(directory: &Path) -> FolderMarks {
    let text = match fs::read_to_string(directory.join(".lightfolder.ini")) {
        Ok(text) => text,
        Err(_) => return FolderMarks::default(),
    };
    parse(&text).unwrap_or_default()
}

/// Writes the folder file, or removes it when nothing is marked.
/// A new file is written and then swapped in, so the folder file is never
/// left half-written. The photo files in the folder are not opened.
pub fn write_marks(directory: &Path, marks: &FolderMarks) -> io::Result<()> {
    let path = directory.join(".lightfolder.ini");
    let temporary = directory.join(".lightfolder.ini.new");
    if marks.is_empty() {
        let _ = fs::remove_file(&temporary);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    } else {
        fs::write(&temporary, render(marks))?;
        fs::rename(&temporary, &path)?;
        hide_on_windows(&path);
        Ok(())
    }
}

pub fn directory_of(root: &Path, rel_path: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    for part in rel_path.split('/').filter(|part| !part.is_empty()) {
        path.push(part);
    }
    path
}

fn parse(text: &str) -> Option<FolderMarks> {
    let mut marks = FolderMarks::default();
    let mut section: Option<String> = None;
    let mut starred = false;
    let mut hidden = false;
    let mut turn: Option<u8> = None;
    let finish = |section: &mut Option<String>,
                  starred: &mut bool,
                  hidden: &mut bool,
                  turn: &mut Option<u8>,
                  marks: &mut FolderMarks| {
        if let Some(name) = section.take() {
            if name == "Lightfolder" {
                marks.hidden = *hidden;
            } else {
                if *starred || *hidden {
                    marks.files.push((name.clone(), *starred, *hidden));
                }
                if let Some(turn) = *turn {
                    marks.turns.push((name, turn));
                }
            }
        }
        *starred = false;
        *hidden = false;
        *turn = None;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            finish(
                &mut section,
                &mut starred,
                &mut hidden,
                &mut turn,
                &mut marks,
            );
            section = Some(decode_name(name)?);
            continue;
        }
        let (key, value) = line.split_once('=')?;
        section.as_ref()?;
        let on = value.trim() == "yes";
        match key.trim() {
            "star" => starred = on,
            "hidden" => hidden = on,
            "rotate" => {
                turn = value
                    .trim()
                    .parse::<u8>()
                    .ok()
                    .filter(|turn| (1..=8).contains(turn));
            }
            // Anything a later version writes is not a reason to ignore the rest.
            _ => {}
        }
    }
    finish(
        &mut section,
        &mut starred,
        &mut hidden,
        &mut turn,
        &mut marks,
    );
    Some(marks)
}

fn render(marks: &FolderMarks) -> String {
    let mut text = String::new();
    if marks.hidden {
        text.push_str("[Lightfolder]\nhidden=yes\n");
    }
    let mut names: Vec<&str> = marks
        .files
        .iter()
        .map(|(name, _, _)| name.as_str())
        .chain(marks.turns.iter().map(|(name, _)| name.as_str()))
        .collect();
    names.sort_unstable();
    names.dedup();
    for name in names {
        text.push('[');
        text.push_str(&encode_name(name));
        text.push_str("]\n");
        if let Some((_, starred, hidden)) = marks.files.iter().find(|(file, _, _)| file == name) {
            if *starred {
                text.push_str("star=yes\n");
            }
            if *hidden {
                text.push_str("hidden=yes\n");
            }
        }
        if let Some(turn) = marks.turn(name) {
            text.push_str(&format!("rotate={turn}\n"));
        }
    }
    text
}

/// A file name is written as itself. `%`, `[`, `]`, and a line break are
/// written as `%25`, `%5B`, `%5D`, `%0A`, and `%0D`, so a name cannot break
/// the file.
fn encode_name(name: &str) -> String {
    let mut out = String::new();
    for character in name.chars() {
        match character {
            '%' => out.push_str("%25"),
            '[' => out.push_str("%5B"),
            ']' => out.push_str("%5D"),
            '\n' => out.push_str("%0A"),
            '\r' => out.push_str("%0D"),
            _ => out.push(character),
        }
    }
    out
}

fn decode_name(name: &str) -> Option<String> {
    let raw = name.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut index = 0;
    while index < raw.len() {
        if raw[index] == b'%' {
            if index + 3 > raw.len() {
                return None;
            }
            let hex = std::str::from_utf8(&raw[index + 1..index + 3]).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            bytes.push(raw[index]);
            index += 1;
        }
    }
    String::from_utf8(bytes).ok()
}

fn hide_on_windows(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);
        // 2 is FILE_ATTRIBUTE_HIDDEN.
        unsafe {
            windows_sys::Win32::Storage::FileSystem::SetFileAttributesW(wide.as_ptr(), 2);
        }
    }
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_star_and_a_hidden_file_round_trip() {
        let directory = tempfile::tempdir().unwrap();
        let marks = FolderMarks {
            hidden: true,
            files: vec![("a.jpg".into(), true, false), ("b.jpg".into(), false, true)],
            turns: vec![("a.jpg".into(), 6)],
        };
        write_marks(directory.path(), &marks).unwrap();
        assert_eq!(read_marks(directory.path()), marks);
        let text = fs::read_to_string(directory.path().join(".lightfolder.ini")).unwrap();
        assert!(text.contains("[a.jpg]\nstar=yes\n"));
        assert!(!text.contains("b.jpg]\nstar"));

        write_marks(directory.path(), &FolderMarks::default()).unwrap();
        assert!(!directory.path().join(".lightfolder.ini").exists());
    }

    #[test]
    fn a_name_with_a_bracket_survives() {
        let marks = FolderMarks {
            hidden: false,
            files: vec![("a]b.jpg".into(), true, false)],
            turns: Vec::new(),
        };
        let text = render(&marks);
        assert_eq!(parse(&text).unwrap(), marks);
    }

    #[test]
    fn text_that_is_not_this_file_hides_nothing() {
        assert!(parse("hello").is_none());
        assert_eq!(parse("").unwrap(), FolderMarks::default());
    }
}
