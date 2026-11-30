//! Turning one picture file into a thumbnail: a small JPEG, upright, at most
//! 320 pixels on its long side (v1 plan, section 8).

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Cursor, Read, Seek};
use std::sync::Mutex;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::metadata::Orientation;
use image::{
    DynamicImage, GrayImage, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits, RgbImage,
};
use jpeg_decoder::{CodingProcess, PixelFormat};

use super::{giant, quick_jpeg};
use crate::memory;

/// The long side of a stored thumbnail, in pixels.
pub const THUMBNAIL_SIDE: u32 = 320;
const JPEG_QUALITY: u8 = 82;

/// A picture that would need more memory than this to open whole is a
/// giant: about 80 megapixels for a PNG or TIFF. JPEGs from cameras are
/// opened at reduced size and never come near it. A giant PNG or TIFF is
/// read a little at a time where the file allows (see `giant`); any other
/// giant is opened whole if this computer has the memory for it.
const GIANT: u64 = 320 * 1024 * 1024;
/// Pictures needing more than this are opened one at a time, so that
/// several large ones cannot add up.
const LARGE: u64 = 48 * 1024 * 1024;
/// The most memory one picture may take, as a share of the memory
/// installed in this computer: a quarter.
const SHARE_OF_MEMORY: u64 = 4;
/// What is taken for the installed memory when the system will not say.
const MEMORY_IF_UNKNOWN: u64 = 4 * 1024 * 1024 * 1024;
/// JPEG files up to this size are read into memory in one go, which is the
/// quickest way to read them. Camera photos are 2 to 25 MB.
const WHOLE_FILE: u64 = 64 * 1024 * 1024;

/// Working room larger than this is given back after the photo that
/// needed it, rather than kept for the next one.
const MOST_ROOM_KEPT: usize = 16 * 1024 * 1024;

/// Working room for reading JPEGs: one stretch of memory for the file and
/// one for its picture data.
#[derive(Default)]
struct Room {
    file: Vec<u8>,
    data: Vec<u8>,
}

thread_local! {
    /// Each thread keeps its working room from one photo to the next.
    /// Asking the system for several megabytes of fresh memory for every
    /// photo costs more than might be thought, on a Mac above all.
    static ROOM: RefCell<Room> = RefCell::default();
}

/// Gives back the working room this thread has kept. For a thread that has
/// run out of photos to read.
pub fn release_room() {
    ROOM.with(|room| drop(room.take()));
}

#[derive(Debug)]
pub enum MakeError {
    /// The disk could not be read. Worth trying again another time.
    Disk(io::Error),
    /// The file is not a picture this version can open. Trying again would
    /// give the same answer.
    Picture(String),
    /// Opening the picture would take this many bytes of memory, which is
    /// more than is safe on this computer.
    TooLarge(u64),
}

impl MakeError {
    pub(super) fn from_io(error: io::Error) -> MakeError {
        if is_damage(&error) {
            MakeError::Picture(error.to_string())
        } else {
            MakeError::Disk(error)
        }
    }
}

/// Makes sure only one large picture is being opened at a time, and none
/// that is too large for this computer.
pub struct LargePictures {
    turn: Mutex<()>,
    giant: u64,
    most_memory: u64,
}

impl Default for LargePictures {
    fn default() -> Self {
        LargePictures::with_limits(GIANT, most_memory_for_one_picture())
    }
}

/// The most memory one picture may take on this computer: a quarter of
/// what is installed, and never less than was always allowed.
pub fn most_memory_for_one_picture() -> u64 {
    let installed = memory::installed_bytes().unwrap_or(MEMORY_IF_UNKNOWN);
    (installed / SHARE_OF_MEMORY).max(GIANT)
}

impl LargePictures {
    /// For tests, which cannot make pictures of hundreds of megapixels:
    /// with their own idea of what is a giant, and of the most memory one
    /// picture may take.
    pub fn with_limits(giant: u64, most_memory: u64) -> Self {
        LargePictures {
            turn: Mutex::new(()),
            giant,
            most_memory: most_memory.max(giant),
        }
    }

    /// The most memory one picture may take.
    pub fn most_memory(&self) -> u64 {
        self.most_memory
    }

    fn one_at_a_time<T>(&self, needed: u64, work: impl FnOnce() -> T) -> T {
        if needed > LARGE.min(self.giant) {
            let _turn = self
                .turn
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            work()
        } else {
            work()
        }
    }
}

/// A picture as it was opened: often smaller than the file's own, which
/// is why the size of that is kept beside it.
struct Opened {
    picture: DynamicImage,
    full_size: (u32, u32),
    orientation: Orientation,
}

impl Opened {
    fn at_its_own_size(picture: DynamicImage, orientation: Orientation) -> Opened {
        Opened {
            full_size: (picture.width(), picture.height()),
            picture,
            orientation,
        }
    }
}

/// Reads the picture in `file` and returns its thumbnail as JPEG bytes.
/// The kind of picture is told from its contents, not its name.
pub fn make_thumbnail(file: File, large: &LargePictures) -> Result<Vec<u8>, MakeError> {
    let reader = ImageReader::new(BufReader::with_capacity(64 * 1024, file))
        .with_guessed_format()
        .map_err(MakeError::Disk)?;

    let opened = if reader.format() == Some(ImageFormat::Jpeg) {
        let mut file = reader.into_inner();
        let size = file.get_ref().metadata().map_err(MakeError::Disk)?.len();
        if size <= WHOLE_FILE {
            // Taken out while in use, so that a failure part-way leaves
            // nothing half-used behind.
            let mut room = ROOM.with(|room| room.take());
            room.file.clear();
            room.file.reserve(size as usize);
            let opened = file
                .read_to_end(&mut room.file)
                .map_err(MakeError::Disk)
                .and_then(|_| {
                    drop(file);
                    open_jpeg_in_memory(&room.file, &mut room.data, large)
                });
            if room.file.capacity().max(room.data.capacity()) <= MOST_ROOM_KEPT {
                ROOM.with(|kept| kept.replace(room));
            }
            opened?
        } else {
            match open_jpeg_small(&mut file, large) {
                Ok(opened) => opened,
                Err(MakeError::Picture(_)) => open_any(Some(ImageFormat::Jpeg), file, large)?,
                Err(other) => return Err(other),
            }
        }
    } else {
        let format = reader.format();
        open_any(format, reader.into_inner(), large)?
    };

    encode(upright_and_small(opened))
}

/// Opens a JPEG that has been read into memory, trying the quickest way
/// first.
fn open_jpeg_in_memory(
    jpeg: &[u8],
    scratch: &mut Vec<u8>,
    large: &LargePictures,
) -> Result<Opened, MakeError> {
    // For a large picture, such as a camera photo: straight to an eighth
    // of its size (see `quick_jpeg`).
    if let Some(small) = quick_jpeg::open_at_an_eighth(jpeg, THUMBNAIL_SIDE, scratch) {
        let orientation = small
            .exif
            .and_then(Orientation::from_exif_chunk)
            .unwrap_or(Orientation::NoTransforms);
        let picture = if small.grey {
            GrayImage::from_raw(small.width, small.height, small.pixels)
                .map(DynamicImage::ImageLuma8)
        } else {
            RgbImage::from_raw(small.width, small.height, small.pixels).map(DynamicImage::ImageRgb8)
        };
        if let Some(picture) = picture {
            return Ok(Opened::at_its_own_size(picture, orientation));
        }
    }
    match open_jpeg_small(&mut Cursor::new(jpeg), large) {
        Err(MakeError::Picture(_)) => {
            // The fast JPEG reader does not know every variety of JPEG.
            // The general one is slower but knows more.
            open_any(Some(ImageFormat::Jpeg), Cursor::new(jpeg), large)
        }
        other => other,
    }
}

/// Opens a JPEG at an eighth, a quarter, or half of its size, whichever is
/// the smallest that is still big enough. This is a feature of the format
/// and many times faster than opening the full picture.
fn open_jpeg_small(file: &mut impl Read, large: &LargePictures) -> Result<Opened, MakeError> {
    let mut decoder = jpeg_decoder::Decoder::new(file);
    decoder.set_max_decoding_buffer_size(usize::try_from(large.most_memory).unwrap_or(usize::MAX));
    decoder.read_info()?;
    let info = decoder
        .info()
        .ok_or_else(|| MakeError::Picture("the JPEG has no picture in it".into()))?;
    // Rare kinds (JPEGs made for printing, and 16-bit ones) are left to the
    // general reader.
    if !matches!(info.pixel_format, PixelFormat::RGB24 | PixelFormat::L8) {
        return Err(MakeError::Picture("an unusual kind of JPEG".into()));
    }
    let side = THUMBNAIL_SIDE as u16;
    let (width, height) = decoder.scale(side, side)?;

    // A "progressive" JPEG has to be held whole in memory, whatever size it
    // is opened at.
    let needed = if info.coding_process == CodingProcess::DctProgressive {
        u64::from(info.width) * u64::from(info.height) * 6
    } else {
        u64::from(width) * u64::from(height) * info.pixel_format.pixel_bytes() as u64
    };
    if needed > large.most_memory {
        return Err(MakeError::TooLarge(needed));
    }
    let pixels = large.one_at_a_time(needed, || decoder.decode())?;
    let orientation = decoder
        .exif_data()
        .and_then(Orientation::from_exif_chunk)
        .unwrap_or(Orientation::NoTransforms);

    let (width, height) = (u32::from(width), u32::from(height));
    let wrong_size = || MakeError::Picture("the JPEG is not the size it says".into());
    let picture = match info.pixel_format {
        PixelFormat::RGB24 => DynamicImage::ImageRgb8(
            RgbImage::from_raw(width, height, pixels).ok_or_else(wrong_size)?,
        ),
        PixelFormat::L8 => DynamicImage::ImageLuma8(
            GrayImage::from_raw(width, height, pixels).ok_or_else(wrong_size)?,
        ),
        PixelFormat::L16 | PixelFormat::CMYK32 => {
            return Err(MakeError::Picture("an unusual kind of JPEG".into()));
        }
    };
    Ok(Opened::at_its_own_size(picture, orientation))
}

/// Opens a picture of any format the core knows.
///
/// A picture of ordinary size is opened whole. A large one is opened
/// whole too, one at a time, and shrunk before the next may start, so
/// that two never fill the memory together. A giant PNG or TIFF is read
/// a little at a time instead, if the file allows.
fn open_any(
    format: Option<ImageFormat>,
    mut file: impl BufRead + Seek,
    large: &LargePictures,
) -> Result<Opened, MakeError> {
    file.rewind().map_err(MakeError::Disk)?;
    let mut reader = match format {
        Some(format) => ImageReader::with_format(&mut file, format),
        None => ImageReader::new(&mut file),
    };
    let mut limits = Limits::default();
    limits.max_alloc = Some(large.most_memory);
    reader.limits(limits);

    let mut decoder = reader
        .into_decoder()
        .map_err(|error| too_large_or(error, large))?;
    let full_size = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    // A JPEG that comes this way is of an unusual kind, and may have to
    // be held whole in memory twice over while it is opened.
    let needed = match format {
        Some(ImageFormat::Jpeg) => decoder.total_bytes().saturating_mul(3),
        _ => decoder.total_bytes(),
    };

    if needed > large.giant
        && let Some(format) = format
    {
        drop(decoder);
        file.rewind().map_err(MakeError::Disk)?;
        if let Some(small) = giant::open_small(format, &mut file, THUMBNAIL_SIDE * 2)? {
            return Ok(Opened {
                picture: DynamicImage::ImageRgb8(small),
                full_size,
                orientation,
            });
        }
        if needed > large.most_memory {
            return Err(MakeError::TooLarge(needed));
        }
        file.rewind().map_err(MakeError::Disk)?;
        let mut reader = ImageReader::with_format(&mut file, format);
        let mut limits = Limits::default();
        limits.max_alloc = Some(large.most_memory);
        reader.limits(limits);
        decoder = reader
            .into_decoder()
            .map_err(|error| too_large_or(error, large))?;
    } else if needed > large.most_memory {
        return Err(MakeError::TooLarge(needed));
    }

    let picture = large.one_at_a_time(needed, || {
        // Shrunk while it is still this picture's turn: the large picture
        // is gone from memory before the next large one is opened.
        DynamicImage::from_decoder(decoder).map(|picture| roughly_small(picture, full_size))
    });
    Ok(Opened {
        picture: picture.map_err(|error| too_large_or(error, large))?,
        full_size,
        orientation,
    })
}

/// The reader itself may find that a picture needs more memory than it
/// was allowed.
fn too_large_or(error: ImageError, large: &LargePictures) -> MakeError {
    match error {
        ImageError::Limits(_) => MakeError::TooLarge(large.most_memory.saturating_add(1)),
        other => other.into(),
    }
}

/// A side of the picture, scaled so that its long side becomes `to`.
pub(super) fn scaled(side: u32, long_side: u32, to: u32) -> u32 {
    ((u64::from(side) * u64::from(to) + u64::from(long_side) / 2) / u64::from(long_side)).max(1)
        as u32
}

/// The first of two steps for big pictures: a quick, rough shrink to
/// twice the final size. The careful step follows in `upright_and_small`.
/// One careful step would be slow.
fn roughly_small(picture: DynamicImage, full_size: (u32, u32)) -> DynamicImage {
    let rough_side = THUMBNAIL_SIDE * 2;
    let (width, height) = full_size;
    let long_side = width.max(height);
    if picture.width().max(picture.height()) > rough_side * 2 {
        picture.thumbnail_exact(
            scaled(width, long_side, rough_side),
            scaled(height, long_side, rough_side),
        )
    } else {
        picture
    }
}

/// Shrinks the picture to thumbnail size, puts see-through parts on white,
/// and turns it the way the camera says is up.
fn upright_and_small(opened: Opened) -> RgbImage {
    let Opened {
        picture,
        full_size: (width, height),
        orientation,
    } = opened;
    let long_side = width.max(height);
    let small = if long_side > THUMBNAIL_SIDE {
        let picture = roughly_small(picture, (width, height));
        picture.resize_exact(
            scaled(width, long_side, THUMBNAIL_SIDE),
            scaled(height, long_side, THUMBNAIL_SIDE),
            FilterType::Triangle,
        )
    } else {
        picture
    };

    let flat = if small.color().has_alpha() {
        let mut rgba = small.into_rgba8();
        for pixel in rgba.pixels_mut() {
            let alpha = u32::from(pixel[3]);
            for channel in &mut pixel.0[..3] {
                *channel = ((u32::from(*channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
            }
        }
        DynamicImage::ImageRgba8(rgba).into_rgb8()
    } else {
        small.into_rgb8()
    };

    match orientation {
        Orientation::NoTransforms => flat,
        Orientation::Rotate90 => imageops::rotate90(&flat),
        Orientation::Rotate180 => imageops::rotate180(&flat),
        Orientation::Rotate270 => imageops::rotate270(&flat),
        Orientation::FlipHorizontal => imageops::flip_horizontal(&flat),
        Orientation::FlipVertical => imageops::flip_vertical(&flat),
        Orientation::Rotate90FlipH => imageops::flip_horizontal(&imageops::rotate90(&flat)),
        Orientation::Rotate270FlipH => imageops::flip_horizontal(&imageops::rotate270(&flat)),
    }
}

/// Packs a picture of thumbnail size as the JPEG that is stored.
pub(super) fn encode(picture: RgbImage) -> Result<Vec<u8>, MakeError> {
    let mut jpeg = Vec::with_capacity(24 * 1024);
    JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY).encode_image(&picture)?;
    Ok(jpeg)
}

/// A file that ends too soon is a damaged picture, not a failing disk: it
/// will read the same way next time, unless it changes, and then its size
/// or date changes with it.
fn is_damage(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput
    )
}

impl From<ImageError> for MakeError {
    fn from(error: ImageError) -> Self {
        match error {
            ImageError::IoError(error) if !is_damage(&error) => MakeError::Disk(error),
            other => MakeError::Picture(other.to_string()),
        }
    }
}

impl From<jpeg_decoder::Error> for MakeError {
    fn from(error: jpeg_decoder::Error) -> Self {
        match error {
            jpeg_decoder::Error::Io(error) if !is_damage(&error) => MakeError::Disk(error),
            other => MakeError::Picture(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use image::{Rgb, Rgba, RgbaImage};

    use super::*;

    fn thumbnail_of(contents: &[u8]) -> Result<RgbImage, MakeError> {
        thumbnail_with(contents, &LargePictures::default())
    }

    fn thumbnail_with(contents: &[u8], large: &LargePictures) -> Result<RgbImage, MakeError> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("picture");
        std::fs::write(&path, contents).unwrap();
        let jpeg = make_thumbnail(File::open(&path).unwrap(), large)?;
        assert_eq!(&jpeg[..2], [0xFF, 0xD8], "a thumbnail is always a JPEG");
        Ok(image::load_from_memory(&jpeg).unwrap().into_rgb8())
    }

    fn encoded(picture: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        picture.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    /// Left half red, right half blue.
    fn red_and_blue(width: u32, height: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, _| {
            if x < width / 2 {
                Rgb([220, 20, 20])
            } else {
                Rgb([20, 20, 220])
            }
        }))
    }

    fn is_red(pixel: &Rgb<u8>) -> bool {
        pixel[0] > 150 && pixel[2] < 100
    }

    fn is_blue(pixel: &Rgb<u8>) -> bool {
        pixel[2] > 150 && pixel[0] < 100
    }

    /// Adds the note a camera writes to say which way up it was held.
    fn with_orientation(jpeg: &[u8], orientation: u8) -> Vec<u8> {
        let mut exif = Vec::new();
        exif.extend_from_slice(b"Exif\0\0");
        exif.extend_from_slice(b"II*\0"); // little-endian TIFF
        exif.extend_from_slice(&8u32.to_le_bytes()); // where the list starts
        exif.extend_from_slice(&1u16.to_le_bytes()); // one entry
        exif.extend_from_slice(&0x0112u16.to_le_bytes()); // "Orientation"
        exif.extend_from_slice(&3u16.to_le_bytes()); // a 16-bit number
        exif.extend_from_slice(&1u32.to_le_bytes()); // one of them
        exif.extend_from_slice(&u32::from(orientation).to_le_bytes());
        exif.extend_from_slice(&0u32.to_le_bytes()); // no further list

        let mut out = Vec::new();
        out.extend_from_slice(&jpeg[..2]);
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&(exif.len() as u16 + 2).to_be_bytes());
        out.write_all(&exif).unwrap();
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    #[test]
    fn a_landscape_photo_becomes_320_wide() {
        let thumbnail =
            thumbnail_of(&encoded(&red_and_blue(2816, 2112), ImageFormat::Jpeg)).unwrap();

        assert_eq!(thumbnail.dimensions(), (320, 240));
        assert!(is_red(thumbnail.get_pixel(40, 120)));
        assert!(is_blue(thumbnail.get_pixel(280, 120)));
    }

    #[test]
    fn a_portrait_photo_becomes_320_tall() {
        let thumbnail =
            thumbnail_of(&encoded(&red_and_blue(1200, 1600), ImageFormat::Jpeg)).unwrap();

        assert_eq!(thumbnail.dimensions(), (240, 320));
    }

    #[test]
    fn sizes_that_do_not_divide_evenly_keep_their_shape() {
        // 4:3 and 3:2 cameras, a phone panorama, and a size just over 320.
        for (width, height, expected) in [
            (2592, 1944, (320, 240)),
            (3000, 2000, (320, 213)),
            (3000, 420, (320, 45)),
            (321, 321, (320, 320)),
            (420, 3000, (45, 320)),
        ] {
            let thumbnail =
                thumbnail_of(&encoded(&red_and_blue(width, height), ImageFormat::Jpeg)).unwrap();
            assert_eq!(thumbnail.dimensions(), expected, "{width} x {height}");
        }
    }

    #[test]
    fn a_small_picture_is_not_enlarged() {
        let thumbnail = thumbnail_of(&encoded(&red_and_blue(100, 60), ImageFormat::Jpeg)).unwrap();

        assert_eq!(thumbnail.dimensions(), (100, 60));
    }

    #[test]
    fn a_photo_taken_with_the_camera_on_its_side_comes_out_upright() {
        let stored = encoded(&red_and_blue(800, 400), ImageFormat::Jpeg);

        // "6": the top of the scene is on the stored picture's left.
        let turned = thumbnail_of(&with_orientation(&stored, 6)).unwrap();
        assert_eq!(turned.dimensions(), (160, 320));
        assert!(is_red(turned.get_pixel(80, 40)), "red should be at the top");
        assert!(is_blue(turned.get_pixel(80, 280)));

        // "8": the top of the scene is on the stored picture's right.
        let turned = thumbnail_of(&with_orientation(&stored, 8)).unwrap();
        assert_eq!(turned.dimensions(), (160, 320));
        assert!(
            is_blue(turned.get_pixel(80, 40)),
            "blue should be at the top"
        );

        // "3": upside down.
        let turned = thumbnail_of(&with_orientation(&stored, 3)).unwrap();
        assert_eq!(turned.dimensions(), (320, 160));
        assert!(
            is_blue(turned.get_pixel(40, 80)),
            "blue should be on the left"
        );

        // "1": already upright.
        let upright = thumbnail_of(&with_orientation(&stored, 1)).unwrap();
        assert_eq!(upright.dimensions(), (320, 160));
        assert!(is_red(upright.get_pixel(40, 80)));
    }

    #[test]
    fn a_camera_size_photo_taken_on_its_side_comes_out_upright_too() {
        // Large enough to go by the shortcut for camera photos.
        let stored = encoded(&red_and_blue(2800, 1400), ImageFormat::Jpeg);
        assert!(quick_jpeg::open_at_an_eighth(&stored, THUMBNAIL_SIDE, &mut Vec::new()).is_some());

        let turned = thumbnail_of(&with_orientation(&stored, 6)).unwrap();
        assert_eq!(turned.dimensions(), (160, 320));
        assert!(is_red(turned.get_pixel(80, 40)), "red should be at the top");
        assert!(is_blue(turned.get_pixel(80, 280)));

        let upright = thumbnail_of(&stored).unwrap();
        assert_eq!(upright.dimensions(), (320, 160));
        assert!(is_red(upright.get_pixel(40, 80)));
        assert!(is_blue(upright.get_pixel(280, 80)));
    }

    #[test]
    fn every_common_format_is_read() {
        let picture = red_and_blue(640, 480);
        for format in [
            ImageFormat::Jpeg,
            ImageFormat::Png,
            ImageFormat::Gif,
            ImageFormat::Bmp,
            ImageFormat::Tiff,
            ImageFormat::WebP,
        ] {
            let thumbnail = thumbnail_of(&encoded(&picture, format))
                .unwrap_or_else(|error| panic!("{format:?}: {error:?}"));
            assert_eq!(thumbnail.dimensions(), (320, 240), "{format:?}");
            assert!(is_red(thumbnail.get_pixel(40, 120)), "{format:?}");
            assert!(is_blue(thumbnail.get_pixel(280, 120)), "{format:?}");
        }
    }

    #[test]
    fn black_and_white_and_16_bit_pictures_are_read() {
        let grey = DynamicImage::ImageLuma8(GrayImage::from_pixel(640, 480, image::Luma([200])));
        let thumbnail = thumbnail_of(&encoded(&grey, ImageFormat::Jpeg)).unwrap();
        assert_eq!(thumbnail.dimensions(), (320, 240));
        let pixel = thumbnail.get_pixel(160, 120);
        assert!(pixel[0] > 190 && pixel[0] < 210 && pixel[0] == pixel[1] && pixel[1] == pixel[2]);

        let deep = DynamicImage::ImageRgb16(image::ImageBuffer::from_pixel(
            640,
            480,
            Rgb([60_000u16, 2_000, 2_000]),
        ));
        let thumbnail = thumbnail_of(&encoded(&deep, ImageFormat::Png)).unwrap();
        assert!(is_red(thumbnail.get_pixel(160, 120)));
    }

    #[test]
    fn see_through_parts_come_out_white() {
        let picture = DynamicImage::ImageRgba8(RgbaImage::from_fn(400, 400, |x, _| {
            if x < 200 {
                Rgba([220, 20, 20, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        }));

        let thumbnail = thumbnail_of(&encoded(&picture, ImageFormat::Png)).unwrap();

        assert!(is_red(thumbnail.get_pixel(40, 160)));
        let clear = thumbnail.get_pixel(280, 160);
        assert!(clear.0.iter().all(|&channel| channel > 240), "{clear:?}");
    }

    #[test]
    fn the_kind_of_picture_is_told_from_its_contents() {
        // A PNG, whatever the file is called.
        let thumbnail = thumbnail_of(&encoded(&red_and_blue(640, 480), ImageFormat::Png)).unwrap();

        assert_eq!(thumbnail.dimensions(), (320, 240));
    }

    #[test]
    fn files_that_are_not_pictures_are_refused_for_good() {
        let cut_short = &encoded(&red_and_blue(640, 480), ImageFormat::Png)[..200];
        for contents in [
            b"this is not a picture".as_slice(),
            b"",
            b"\xFF\xD8\xFF",
            cut_short,
        ] {
            let outcome = thumbnail_of(contents);
            assert!(
                matches!(outcome, Err(MakeError::Picture(_))),
                "{contents:?} gave {outcome:?}"
            );
        }
    }

    #[test]
    fn a_picture_too_large_to_open_is_refused_without_being_opened() {
        // The start of a BMP that says it is 30,000 by 30,000 pixels:
        // 2.7 GB once open.
        let mut bmp = Vec::new();
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&[0; 8]);
        bmp.extend_from_slice(&54u32.to_le_bytes()); // where the pixels start
        bmp.extend_from_slice(&40u32.to_le_bytes()); // length of what follows
        bmp.extend_from_slice(&30_000i32.to_le_bytes());
        bmp.extend_from_slice(&30_000i32.to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&24u16.to_le_bytes()); // bits per pixel
        bmp.extend_from_slice(&[0; 24]);
        bmp.extend_from_slice(&[0; 4096]);

        // On a computer with 2 GB to spare for one picture.
        let outcome = thumbnail_with(&bmp, &LargePictures::with_limits(GIANT, 2 << 30));

        let bytes = 30_000 * 30_000 * 3;
        assert!(
            matches!(outcome, Err(MakeError::TooLarge(needed)) if needed == bytes),
            "{outcome:?}"
        );
    }

    /// What counts as a giant, and the most memory one picture may take,
    /// brought down to sizes a test can make: here a picture of
    /// 2,000 by 1,500 pixels is a giant, and too large to open whole.
    fn small_computer() -> LargePictures {
        LargePictures::with_limits(1 << 20, 1 << 20)
    }

    #[test]
    fn a_giant_png_is_read_a_little_at_a_time() {
        let png = encoded(&red_and_blue(2000, 1500), ImageFormat::Png);

        // Opened whole it would need 9 MB, where 1 MB is allowed.
        let thumbnail = thumbnail_with(&png, &small_computer()).unwrap();

        assert_eq!(thumbnail.dimensions(), (320, 240));
        assert!(is_red(thumbnail.get_pixel(40, 120)));
        assert!(is_blue(thumbnail.get_pixel(280, 120)));
    }

    #[test]
    fn a_giant_png_with_see_through_parts_and_16_bit_colour_is_put_on_white() {
        // Left half red and solid, right half blue and fully see-through.
        let picture = DynamicImage::ImageRgba16(image::ImageBuffer::from_fn(1600, 1200, |x, _| {
            if x < 800 {
                Rgba([56_000u16, 5_000, 5_000, 65_535])
            } else {
                Rgba([5_000, 5_000, 56_000, 0])
            }
        }));
        let png = encoded(&picture, ImageFormat::Png);

        let thumbnail = thumbnail_with(&png, &small_computer()).unwrap();

        assert_eq!(thumbnail.dimensions(), (320, 240));
        assert!(is_red(thumbnail.get_pixel(40, 120)));
        let white = thumbnail.get_pixel(280, 120);
        assert!(white.0.iter().all(|value| *value > 240), "{white:?}");
    }

    #[test]
    fn a_giant_tiff_in_strips_is_read_a_strip_at_a_time() {
        for picture in [
            red_and_blue(2000, 1500),
            DynamicImage::ImageRgb16(red_and_blue(2000, 1500).into_rgb16()),
        ] {
            let tiff = encoded(&picture, ImageFormat::Tiff);

            let thumbnail = thumbnail_with(&tiff, &small_computer()).unwrap();

            assert_eq!(thumbnail.dimensions(), (320, 240));
            assert!(is_red(thumbnail.get_pixel(40, 120)));
            assert!(is_blue(thumbnail.get_pixel(280, 120)));
        }
    }

    /// A grey TIFF kept in square tiles, as large scans and maps are:
    /// dark on the left half, light on the right, 16 bits to a pixel.
    fn tiff_in_tiles(width: u32, height: u32, tile: u32) -> Vec<u8> {
        let across = width.div_ceil(tile);
        let down = height.div_ceil(tile);
        let tiles = across * down;
        let tile_bytes = tile * tile * 2;
        let entries: u16 = 10;
        let list_at = 8u32;
        let offsets_at = list_at + 2 + u32::from(entries) * 12 + 4;
        let counts_at = offsets_at + tiles * 4;
        let pixels_at = counts_at + tiles * 4;

        let mut out = Vec::new();
        out.extend_from_slice(b"II*\0");
        out.extend_from_slice(&list_at.to_le_bytes());
        out.extend_from_slice(&entries.to_le_bytes());
        let mut entry = |tag: u16, kind: u16, count: u32, value: u32| {
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&kind.to_le_bytes());
            out.extend_from_slice(&count.to_le_bytes());
            out.extend_from_slice(&value.to_le_bytes());
        };
        const SHORT: u16 = 3;
        const LONG: u16 = 4;
        entry(256, LONG, 1, width);
        entry(257, LONG, 1, height);
        entry(258, SHORT, 1, 16); // bits per sample
        entry(259, SHORT, 1, 1); // not compressed
        entry(262, SHORT, 1, 1); // black is zero
        entry(277, SHORT, 1, 1); // one sample per pixel
        entry(322, LONG, 1, tile);
        entry(323, LONG, 1, tile);
        entry(324, LONG, tiles, offsets_at);
        entry(325, LONG, tiles, counts_at);
        out.extend_from_slice(&0u32.to_le_bytes()); // no further list
        for index in 0..tiles {
            out.extend_from_slice(&(pixels_at + index * tile_bytes).to_le_bytes());
        }
        for _ in 0..tiles {
            out.extend_from_slice(&tile_bytes.to_le_bytes());
        }
        for index in 0..tiles {
            let left = (index % across) * tile;
            for _ in 0..tile {
                for x in 0..tile {
                    // Past the picture's right edge a tile is padded; the
                    // padding is given a value that would show.
                    let value: u16 = if left + x >= width {
                        30_000
                    } else if left + x < width / 2 {
                        2_000
                    } else {
                        60_000
                    };
                    out.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
        out
    }

    #[test]
    fn a_giant_tiff_in_tiles_is_read_a_tile_at_a_time() {
        // Neither side is a whole number of tiles.
        let tiff = tiff_in_tiles(1900, 1300, 256);

        let thumbnail = thumbnail_with(&tiff, &small_computer()).unwrap();

        assert_eq!(thumbnail.dimensions(), (320, 219));
        for y in [5, 110, 214] {
            let dark = thumbnail.get_pixel(40, y);
            let light = thumbnail.get_pixel(280, y);
            assert!(dark.0.iter().all(|value| *value < 20), "{dark:?} at {y}");
            assert!(light.0.iter().all(|value| *value > 220), "{light:?} at {y}");
            let edge = thumbnail.get_pixel(319, y);
            assert!(edge.0.iter().all(|value| *value > 220), "{edge:?} at {y}");
        }
    }

    #[test]
    fn a_giant_tiff_reads_the_same_in_parts_as_whole() {
        let tiff = tiff_in_tiles(1900, 1300, 256);

        let in_parts = thumbnail_with(&tiff, &small_computer()).unwrap();
        let whole = thumbnail_with(&tiff, &LargePictures::default()).unwrap();

        assert_eq!(in_parts.dimensions(), whole.dimensions());
        let furthest_apart = in_parts
            .pixels()
            .zip(whole.pixels())
            .flat_map(|(a, b)| a.0.into_iter().zip(b.0))
            .map(|(a, b)| a.abs_diff(b))
            .max()
            .unwrap();
        // The two ways shrink a little differently where dark meets light.
        let differing = in_parts
            .pixels()
            .zip(whole.pixels())
            .filter(|(a, b)| a.0[0].abs_diff(b.0[0]) > 12)
            .count();
        assert!(
            differing <= 219 * 3,
            "{differing} pixels differ, by up to {furthest_apart}"
        );
    }

    #[test]
    fn a_giant_that_cannot_be_read_in_parts_is_opened_whole_if_memory_allows() {
        let bmp = encoded(&red_and_blue(2000, 1500), ImageFormat::Bmp);

        // 9 MB whole: a giant here, and within the 16 MB allowed.
        let roomy = LargePictures::with_limits(1 << 20, 16 << 20);
        let thumbnail = thumbnail_with(&bmp, &roomy).unwrap();
        assert_eq!(thumbnail.dimensions(), (320, 240));
        assert!(is_red(thumbnail.get_pixel(40, 120)));
        assert!(is_blue(thumbnail.get_pixel(280, 120)));

        // And refused where only 1 MB is allowed.
        let outcome = thumbnail_with(&bmp, &small_computer());
        assert!(
            matches!(outcome, Err(MakeError::TooLarge(needed)) if needed == 2000 * 1500 * 3),
            "{outcome:?}"
        );
    }

    #[test]
    fn a_large_picture_keeps_the_exact_size_it_always_had() {
        // 60 MB whole: opened one at a time and shrunk in its turn.
        let png = encoded(&red_and_blue(5001, 3999), ImageFormat::Png);

        let thumbnail = thumbnail_of(&png).unwrap();

        assert_eq!(thumbnail.dimensions(), (320, 256));
    }

    /// A real giant, for measuring by hand:
    /// `cargo test --release -p lightfolder-core real_giants -- --ignored --nocapture`.
    /// 30,000 by 20,000 pixels, 600 megapixels, 1.8 GB once open: more
    /// than one picture is allowed in memory on a computer with 4 GB.
    #[test]
    #[ignore = "writes two files of 600 megapixels, which takes a while"]
    fn real_giants_are_read_with_little_memory() {
        use std::io::BufWriter;
        use std::time::Instant;

        let (width, height) = (30_000u32, 20_000u32);
        let folder = tempfile::tempdir().unwrap();
        // A row of the picture: left half red, right half blue, with some
        // texture so that it does not pack down to nothing.
        let row = |y: u32| -> Vec<u8> {
            (0..width)
                .flat_map(|x| {
                    let texture = ((x * 7 + y * 13) % 31) as u8;
                    if x < width / 2 {
                        [200 + texture, 20, 20]
                    } else {
                        [20, 20, 200 + texture]
                    }
                })
                .collect()
        };

        let png_path = folder.path().join("giant.png");
        {
            let file = BufWriter::new(File::create(&png_path).unwrap());
            let mut encoder = png::Encoder::new(file, width, height);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::Fast);
            let mut writer = encoder.write_header().unwrap();
            let mut rows = writer.stream_writer().unwrap();
            for y in 0..height {
                rows.write_all(&row(y)).unwrap();
            }
            rows.finish().unwrap();
        }
        let tiff_path = folder.path().join("giant.tif");
        {
            let file = BufWriter::new(File::create(&tiff_path).unwrap());
            let mut encoder = tiff::encoder::TiffEncoder::new(file).unwrap();
            let mut picture = encoder
                .new_image::<tiff::encoder::colortype::RGB8>(width, height)
                .unwrap();
            let mut y = 0;
            while picture.next_strip_sample_count() > 0 {
                let rows = picture.next_strip_sample_count() as u32 / (width * 3);
                let strip: Vec<u8> = (y..y + rows).flat_map(row).collect();
                picture.write_strip(&strip).unwrap();
                y += rows;
            }
            picture.finish().unwrap();
        }

        // A computer with 4 GB: one picture may take 1 GB.
        let large = LargePictures::with_limits(GIANT, 1 << 30);
        for path in [&png_path, &tiff_path] {
            let megabytes = std::fs::metadata(path).unwrap().len() / (1 << 20);
            let started = Instant::now();
            let jpeg = make_thumbnail(File::open(path).unwrap(), &large).unwrap();
            let took = started.elapsed();
            let thumbnail = image::load_from_memory(&jpeg).unwrap().into_rgb8();
            assert_eq!(thumbnail.dimensions(), (320, 213));
            assert!(is_red(thumbnail.get_pixel(40, 100)));
            assert!(is_blue(thumbnail.get_pixel(280, 100)));
            println!(
                "{}: {megabytes} MB on disk, thumbnail in {:.1} s",
                path.file_name().unwrap().to_string_lossy(),
                took.as_secs_f64()
            );
        }
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            let peak = status.lines().find(|line| line.starts_with("VmHWM:"));
            println!("Most memory this test used, writing the files included: {peak:?}");
        }
    }

    #[test]
    fn one_picture_may_take_a_quarter_of_this_computers_memory() {
        let installed = memory::installed_bytes().unwrap();

        assert_eq!(most_memory_for_one_picture(), (installed / 4).max(GIANT));
        assert_eq!(
            LargePictures::default().most_memory(),
            most_memory_for_one_picture()
        );
    }
}
