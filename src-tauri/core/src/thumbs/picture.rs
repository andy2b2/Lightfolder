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

use super::quick_jpeg;

/// The long side of a stored thumbnail, in pixels.
pub const THUMBNAIL_SIDE: u32 = 320;
const JPEG_QUALITY: u8 = 82;

/// A picture that would need more memory than this to open gets no
/// thumbnail. About 80 megapixels for a PNG or TIFF; JPEGs from cameras are
/// opened at reduced size and never come near it.
const MOST_MEMORY: u64 = 320 * 1024 * 1024;
/// Pictures needing more than this are opened one at a time, so that
/// several large ones cannot add up.
const LARGE: u64 = 48 * 1024 * 1024;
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
}

/// Makes sure only one large picture is being opened at a time.
#[derive(Default)]
pub struct LargePictures(Mutex<()>);

impl LargePictures {
    fn one_at_a_time<T>(&self, needed: u64, work: impl FnOnce() -> T) -> T {
        if needed > LARGE {
            let _turn = self
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            work()
        } else {
            work()
        }
    }
}

/// Reads the picture in `file` and returns its thumbnail as JPEG bytes.
/// The kind of picture is told from its contents, not its name.
pub fn make_thumbnail(file: File, large: &LargePictures) -> Result<Vec<u8>, MakeError> {
    let reader = ImageReader::new(BufReader::with_capacity(64 * 1024, file))
        .with_guessed_format()
        .map_err(MakeError::Disk)?;

    let (picture, orientation) = if reader.format() == Some(ImageFormat::Jpeg) {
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
                Err(MakeError::Disk(error)) => return Err(MakeError::Disk(error)),
                Err(MakeError::Picture(_)) => {
                    file.rewind().map_err(MakeError::Disk)?;
                    open_any(ImageReader::with_format(file, ImageFormat::Jpeg), large)?
                }
            }
        }
    } else {
        open_any(reader, large)?
    };

    encode(upright_and_small(picture, orientation))
}

/// Opens a JPEG that has been read into memory, trying the quickest way
/// first.
fn open_jpeg_in_memory(
    jpeg: &[u8],
    scratch: &mut Vec<u8>,
    large: &LargePictures,
) -> Result<(DynamicImage, Orientation), MakeError> {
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
            return Ok((picture, orientation));
        }
    }
    match open_jpeg_small(&mut Cursor::new(jpeg), large) {
        Err(MakeError::Picture(_)) => {
            // The fast JPEG reader does not know every variety of JPEG.
            // The general one is slower but knows more.
            open_any(
                ImageReader::with_format(Cursor::new(jpeg), ImageFormat::Jpeg),
                large,
            )
        }
        other => other,
    }
}

/// Opens a JPEG at an eighth, a quarter, or half of its size, whichever is
/// the smallest that is still big enough. This is a feature of the format
/// and many times faster than opening the full picture.
fn open_jpeg_small(
    file: &mut impl Read,
    large: &LargePictures,
) -> Result<(DynamicImage, Orientation), MakeError> {
    let mut decoder = jpeg_decoder::Decoder::new(file);
    decoder.set_max_decoding_buffer_size(MOST_MEMORY as usize);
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
    if needed > MOST_MEMORY {
        return Err(MakeError::Picture("the picture is too large".into()));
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
    Ok((picture, orientation))
}

/// Opens a picture of any format the core knows, at full size.
fn open_any(
    mut reader: ImageReader<impl BufRead + Seek>,
    large: &LargePictures,
) -> Result<(DynamicImage, Orientation), MakeError> {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST_MEMORY);
    reader.limits(limits);

    let mut decoder = reader.into_decoder()?;
    let needed = decoder.total_bytes();
    if needed > MOST_MEMORY {
        return Err(MakeError::Picture("the picture is too large".into()));
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let picture = large.one_at_a_time(needed, || DynamicImage::from_decoder(decoder))?;
    Ok((picture, orientation))
}

/// Shrinks the picture to thumbnail size, puts see-through parts on white,
/// and turns it the way the camera says is up.
fn upright_and_small(picture: DynamicImage, orientation: Orientation) -> RgbImage {
    let (width, height) = (picture.width(), picture.height());
    let long_side = width.max(height);
    let small = if long_side > THUMBNAIL_SIDE {
        let scaled = |side: u32, to: u32| {
            ((u64::from(side) * u64::from(to) + u64::from(long_side) / 2) / u64::from(long_side))
                .max(1) as u32
        };
        // Two steps for big pictures: a quick, rough shrink to twice the
        // final size, then a careful one. One careful step would be slow.
        let rough_side = THUMBNAIL_SIDE * 2;
        let picture = if long_side > rough_side * 2 {
            picture.thumbnail_exact(scaled(width, rough_side), scaled(height, rough_side))
        } else {
            picture
        };
        picture.resize_exact(
            scaled(width, THUMBNAIL_SIDE),
            scaled(height, THUMBNAIL_SIDE),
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
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("picture");
        std::fs::write(&path, contents).unwrap();
        let jpeg = make_thumbnail(File::open(&path).unwrap(), &LargePictures::default())?;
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

        let outcome = thumbnail_of(&bmp);

        assert!(matches!(outcome, Err(MakeError::Picture(_))), "{outcome:?}");
    }
}
