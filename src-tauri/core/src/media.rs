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

/// The kinds of picture that programs of every sort read and write, and
/// the less common kinds the core's own picture library reads.
const COMMON_PHOTO_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "apng", "gif", "bmp", "tif", "tiff", "webp",
    // Other names for JPEG and BMP, and two JPEGs in one file from
    // cameras with two lenses (the first is shown).
    "jpe", "jfif", "jif", "mpo", "dib",
    // Icons, and kinds from other programs and other decades.
    "ico", "tga", "icb", "vda", "vst", "pbm", "pgm", "ppm", "pnm", "pam", "qoi", "hdr", "exr",
];

/// iPhone photos (HEIC), the same from cameras (HEIF, HIF), and AVIF.
/// The helper program opens them.
const HEIF_EXTENSIONS: &[&str] = &["heic", "heif", "hif", "heics", "heifs", "avif", "avifs"];

/// Kinds with a reader of their own in the core: JPEG XL, Photoshop,
/// and drawings (SVG and the first page of a PDF).
const OWN_READER_EXTENSIONS: &[&str] = &["jxl", "psd", "psb", "svg", "pdf"];

/// Kinds only the helper program reads: JPEG 2000, and pictures from old
/// paint programs, scanners, Macs, workstations, games and Kodak's Photo
/// CD.
const HELPER_PHOTO_EXTENSIONS: &[&str] = &[
    "jp2", "j2k", "jpf", "jpx", "j2c", "jpc", "pcx", "sgi", "ras", "dpx", "pict", "pct", "pcd",
    "xbm", "xpm", "xwd", "dds",
];

/// Camera RAW files, from every maker in common use. The picture the
/// camera stored inside is what is shown.
const RAW_EXTENSIONS: &[&str] = &[
    // Canon, Nikon, Sony.
    "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "arq",
    // Adobe's kind, which phones, drones, Leica, Pentax and others also
    // write, and GoPro's variety of it.
    "dng", "gpr",
    // Olympus and OM System, Panasonic and Leica, Fujifilm, Pentax,
    // Samsung, Sigma.
    "orf", "ori", "rw2", "rwl", "raw", "raf", "pef", "srw", "x3f",
    // Hasselblad, Phase One, Mamiya, Leaf, Epson, Minolta, Kodak.
    "3fr", "fff", "iiq", "mef", "mos", "erf", "mrw", "dcr", "kdc",
];

const TARGA_EXTENSIONS: &[&str] = &["tga", "icb", "vda", "vst"];

/// What phones, cameras and camcorders record, what video programs save,
/// and what came from the web, from DVDs and from television over the
/// years. The helper program opens them all.
const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "avi", "wmv", "mpg", "mpeg", "mts", "m2ts", "mkv", "3gp", "webm",
    // Added with the wider helper. `.ts` and `.mod` are left out on purpose:
    // those endings are also used for program code and an old music format,
    // and Andrew asked (1 December 2026) that such files not be listed.
    // `.m2t` and `.tod` stay; those endings are video.
    "3g2", "asf", "divx", "dv", "f4v", "flv", "m2t", "m2v", "mpe", "mxf", "ogm", "ogv", "qt", "rm",
    "rmvb", "tod", "vob", "wtv",
];

/// The part of a file name after its last dot, if the name has one and
/// something before it.
fn extension_of(file_name: &str) -> Option<&str> {
    let (stem, extension) = file_name.rsplit_once('.')?;
    (!stem.is_empty()).then_some(extension)
}

fn has_extension_in(file_name: &str, list: &[&str]) -> bool {
    extension_of(file_name).is_some_and(|extension| {
        list.iter()
            .any(|listed| extension.eq_ignore_ascii_case(listed))
    })
}

/// Says whether a file name is a photo, a video, or neither.
pub fn media_kind(file_name: &str) -> Option<MediaKind> {
    let photo = [
        COMMON_PHOTO_EXTENSIONS,
        HEIF_EXTENSIONS,
        OWN_READER_EXTENSIONS,
        HELPER_PHOTO_EXTENSIONS,
        RAW_EXTENSIONS,
    ]
    .iter()
    .any(|list| has_extension_in(file_name, list));
    if photo {
        Some(MediaKind::Photo)
    } else if has_extension_in(file_name, VIDEO_EXTENSIONS) {
        Some(MediaKind::Video)
    } else {
        None
    }
}

/// Says whether a file name is that of a camera RAW file.
pub fn is_camera_raw(file_name: &str) -> bool {
    has_extension_in(file_name, RAW_EXTENSIONS)
}

/// Says whether a file name is that of a TGA picture, which has nothing
/// else to be known by.
pub(crate) fn is_targa(file_name: &str) -> bool {
    has_extension_in(file_name, TARGA_EXTENSIONS)
}

/// Says whether a file name is that of a PDF.
pub(crate) fn is_pdf(file_name: &str) -> bool {
    has_extension_in(file_name, &["pdf"])
}

/// Says whether a file name is that of an SVG drawing.
pub(crate) fn is_svg(file_name: &str) -> bool {
    has_extension_in(file_name, &["svg"])
}

/// Says whether a photo of this name is of a kind that only the helper
/// program can open. (A file's contents have the last word on its kind;
/// this is for knowing beforehand, without opening anything.)
pub fn needs_helper(file_name: &str) -> bool {
    has_extension_in(file_name, HEIF_EXTENSIONS)
        || has_extension_in(file_name, HELPER_PHOTO_EXTENSIONS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_every_format_the_plan_lists() {
        for name in [
            "a.jpg", "a.JPEG", "a.png", "a.gif", "a.bmp", "a.tiff", "a.webp", "a.HEIC", "a.cr2",
            "a.cr3", "a.nef", "a.arw", "a.dng", "a.orf", "a.rw2", "a.raf",
            // Added with the wider support for still pictures.
            "a.heif", "a.HIF", "a.avif", "a.heics", "a.jxl", "a.psd", "a.PSB", "a.ico", "a.tga",
            "a.ppm", "a.jp2", "a.pcx", "a.jfif", "a.mpo", "a.exr", "a.pef", "a.srw", "a.x3f",
            "a.3fr", "a.iiq", "a.CRW", "a.nrw", "a.mrw", "a.kdc", "a.erf", "a.rwl", "a.fff",
            "a.svg", "a.SVG", "a.pdf", "a.PDF",
        ] {
            assert_eq!(media_kind(name), Some(MediaKind::Photo), "{name}");
        }
        for name in [
            "a.mp4", "a.MOV", "a.avi", "a.wmv", "a.mpg", "a.mts", "a.mkv", "a.3gp", "a.webm",
            "a.flv", "a.ogv", "a.VOB", "a.divx", "a.rmvb", "a.mxf", "a.3g2", "a.dv", "a.m2t",
            "a.tod",
        ] {
            assert_eq!(media_kind(name), Some(MediaKind::Video), "{name}");
        }
        // Program code and an old music format share these endings.
        for name in ["a.ts", "a.TS", "a.mod", "a.MOD", "notes.ts"] {
            assert_eq!(media_kind(name), None, "{name}");
        }
    }

    #[test]
    fn kinds_that_need_something_special_are_told_by_name() {
        assert!(is_camera_raw("IMG_0001.CR2"));
        assert!(is_camera_raw("a.dng"));
        assert!(!is_camera_raw("a.tif"));
        assert!(!is_camera_raw("cr2"));
        assert!(is_targa("a.TGA"));
        assert!(!is_targa("a.jpg"));
        assert!(needs_helper("IMG_0001.HEIC"));
        assert!(needs_helper("a.avif"));
        assert!(needs_helper("a.jp2"));
        assert!(!needs_helper("a.jpg"));
        assert!(!needs_helper("a.cr2"));
        assert!(!needs_helper("a.psd"));
        assert!(!needs_helper("a.svg"));
        assert!(!needs_helper("a.pdf"));
        assert!(is_pdf("notes.PDF"));
        assert!(!is_pdf("a.svg"));
        assert!(is_svg("icon.SVG"));
        assert!(!is_svg("a.pdf"));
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
            // Illustrator and PostScript drawings stay out: only SVG and PDF
            // have a reader that cannot be pointed at another file.
            "logo.ai",
            "logo.eps",
            "logo.svgz",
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
