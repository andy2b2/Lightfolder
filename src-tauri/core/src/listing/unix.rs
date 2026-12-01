use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::{FileEntry, FolderListing, Subfolder, is_dot_name};
use crate::media::media_kind;

pub fn list_folder(folder: &Path) -> io::Result<FolderListing> {
    let mut listing = FolderListing::default();

    for entry in fs::read_dir(folder)? {
        let Ok(entry) = entry else { continue };
        // A name that is not valid Unicode cannot be stored in the index.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if is_dot_name(&name) {
            continue;
        }
        // Reported by the folder itself; it does not follow links.
        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        if file_type.is_dir() {
            if !is_hidden_folder(&entry) {
                let file_id = entry.metadata().ok().map(|metadata| metadata.ino());
                listing.subfolders.push(Subfolder { name, file_id });
            }
        } else if file_type.is_file() {
            let Some(kind) = media_kind(&name) else {
                continue;
            };
            // Asks the folder about the file; the file itself is not opened.
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            listing.files.push(FileEntry {
                name,
                kind,
                size: metadata.len(),
                modified_ns: metadata
                    .mtime()
                    .saturating_mul(1_000_000_000)
                    .saturating_add(metadata.mtime_nsec()),
                file_id: Some(metadata.ino()),
            });
        }
    }

    Ok(listing)
}

/// Finder's "hidden" mark, which a folder can carry without a dot in its name.
#[cfg(target_os = "macos")]
fn is_hidden_folder(entry: &fs::DirEntry) -> bool {
    use std::os::macos::fs::MetadataExt as _;
    const UF_HIDDEN: u32 = 0x8000;
    entry
        .metadata()
        .is_ok_and(|metadata| metadata.st_flags() & UF_HIDDEN != 0)
}

#[cfg(not(target_os = "macos"))]
fn is_hidden_folder(_entry: &fs::DirEntry) -> bool {
    false
}
