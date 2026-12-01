use std::fs::OpenOptions;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows_sys::Win32::Foundation::ERROR_NO_MORE_FILES;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_ATTRIBUTE_SYSTEM, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_BOTH_DIR_INFO, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdBothDirectoryInfo, GetFileInformationByHandleEx,
};

use super::{FileEntry, FolderListing, Subfolder, is_dot_name};
use crate::media::media_kind;

/// Windows counts time in 100-nanosecond steps from 1 January 1601.
const WINDOWS_TO_UNIX_EPOCH: i64 = 116_444_736_000_000_000;

/// Set in the tag of links (symbolic links and junctions) and in no other
/// kind of special file. Files kept in OneDrive carry a different tag and
/// must still be listed.
const NAME_SURROGATE_BIT: u32 = 0x2000_0000;

pub fn list_folder(folder: &Path) -> io::Result<FolderListing> {
    // Opening the folder (not its files) lets Windows hand back every entry's
    // size, time, and file ID in a few large answers.
    let directory = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(folder)?;

    let mut listing = FolderListing::default();
    // u64 elements keep the buffer aligned for FILE_ID_BOTH_DIR_INFO.
    let mut buffer = vec![0u64; 8 * 1024];
    let buffer_bytes = (buffer.len() * size_of::<u64>()) as u32;

    loop {
        // SAFETY: the handle is open for the whole call and the buffer is
        // writable for `buffer_bytes` bytes.
        let filled = unsafe {
            GetFileInformationByHandleEx(
                directory.as_raw_handle(),
                FileIdBothDirectoryInfo,
                buffer.as_mut_ptr().cast(),
                buffer_bytes,
            )
        };
        if filled == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                break;
            }
            return Err(error);
        }

        let start = buffer.as_ptr().cast::<u8>();
        let mut offset = 0usize;
        loop {
            // SAFETY: Windows filled the buffer with a chain of entries, each
            // 8-byte aligned and wholly inside the buffer; `NextEntryOffset`
            // leads from one to the next.
            let (info, name) = unsafe {
                let entry = start.add(offset);
                let info = &*entry.cast::<FILE_ID_BOTH_DIR_INFO>();
                let name = std::slice::from_raw_parts(
                    entry
                        .add(std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName))
                        .cast::<u16>(),
                    info.FileNameLength as usize / size_of::<u16>(),
                );
                (info, name)
            };
            add_entry(&mut listing, info, name);

            if info.NextEntryOffset == 0 {
                break;
            }
            offset += info.NextEntryOffset as usize;
        }
    }

    Ok(listing)
}

fn add_entry(listing: &mut FolderListing, info: &FILE_ID_BOTH_DIR_INFO, name: &[u16]) {
    // A name that is not valid Unicode cannot be stored in the index.
    let Ok(name) = String::from_utf16(name) else {
        return;
    };
    if is_dot_name(&name) {
        return;
    }
    let attributes = info.FileAttributes;
    // For special files, this field holds the tag that says which kind.
    let is_link =
        attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && info.EaSize & NAME_SURROGATE_BIT != 0;
    if is_link {
        return;
    }

    if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        if attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) == 0 {
            listing.subfolders.push(Subfolder {
                name,
                file_id: Some(info.FileId as u64),
            });
        }
    } else if let Some(kind) = media_kind(&name) {
        listing.files.push(FileEntry {
            name,
            kind,
            size: info.EndOfFile.max(0) as u64,
            modified_ns: (info.LastWriteTime - WINDOWS_TO_UNIX_EPOCH).saturating_mul(100),
            file_id: Some(info.FileId as u64),
        });
    }
}
