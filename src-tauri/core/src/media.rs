//! Which files count as photos and videos. Files are recognised by extension
//! only, so nothing has to be opened to decide (v1 plan, sections 6 and 8).

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKind {
    Photo,
    Video,
}

impl MediaKind {
    /// The number stored in the index's `items.kind` column.
    pub fn as_index_value(self) -> i64 {
        match self {
            MediaKind::Photo => 0,
            MediaKind::Video => 1,
        }
    }

    pub fn from_index_value(value: i64) -> MediaKind {
        match value {
            1 => MediaKind::Video,
            _ => MediaKind::Photo,
        }
    }
}

/// The formats the core decodes itself (v1 plan, section 8).
const COMMON_PHOTO_EXTENSIONS: &[&str] =
    &["jpg", "jpeg", "png", "gif", "bmp", "tif", "tiff", "webp"];

/// iPhone photos and camera RAW files. Listed now; their thumbnails arrive
/// in a later milestone.
const OTHER_PHOTO_EXTENSIONS: &[&str] = &[
    "heic", "heif", "cr2", "cr3", "nef", "arw", "dng", "orf", "rw2", "raf",
];

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "avi", "wmv", "mpg", "mpeg", "mts", "m2ts", "mkv", "3gp", "webm",
];

/// Says whether a file name is a photo, a video, or neither.
pub fn media_kind(file_name: &str) -> Option<MediaKind> {
    let (stem, extension) = file_name.rsplit_once('.')?;
    if stem.is_empty() || extension.len() > 4 {
        return None;
    }
    let extension = extension.to_ascii_lowercase();
    let extension = extension.as_str();
    if COMMON_PHOTO_EXTENSIONS.contains(&extension) || OTHER_PHOTO_EXTENSIONS.contains(&extension) {
        Some(MediaKind::Photo)
    } else if VIDEO_EXTENSIONS.contains(&extension) {
        Some(MediaKind::Video)
    } else {
        None
    }
}

/// Says whether a file name is a photo in one of the common formats, the
/// ones that can have a thumbnail today.
pub fn is_common_photo(file_name: &str) -> bool {
    file_name.rsplit_once('.').is_some_and(|(stem, extension)| {
        !stem.is_empty()
            && COMMON_PHOTO_EXTENSIONS
                .iter()
                .any(|common| extension.eq_ignore_ascii_case(common))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_every_format_the_plan_lists() {
        for name in [
            "a.jpg", "a.JPEG", "a.png", "a.gif", "a.bmp", "a.tiff", "a.webp", "a.HEIC", "a.cr2",
            "a.cr3", "a.nef", "a.arw", "a.dng", "a.orf", "a.rw2", "a.raf",
        ] {
            assert_eq!(media_kind(name), Some(MediaKind::Photo), "{name}");
        }
        for name in [
            "a.mp4", "a.MOV", "a.avi", "a.wmv", "a.mpg", "a.mts", "a.mkv", "a.3gp", "a.webm",
        ] {
            assert_eq!(media_kind(name), Some(MediaKind::Video), "{name}");
        }
    }

    #[test]
    fn ignores_everything_else() {
        for name in [
            "notes.txt",
            "IMG_0001.xmp",
            "IMG_0001.aae",
            "Thumbs.db",
            ".DS_Store",
            ".lightfolder.ini",
            "jpg",
            ".jpg",
            "archive.jpg.zip",
            "no extension",
        ] {
            assert_eq!(media_kind(name), None, "{name}");
        }
    }

    #[test]
    fn uses_only_the_last_extension() {
        assert_eq!(media_kind("holiday.2019.jpg"), Some(MediaKind::Photo));
        assert_eq!(media_kind("clip.final.mp4"), Some(MediaKind::Video));
    }
}
