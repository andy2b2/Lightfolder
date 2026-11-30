//! Turning one picture file into a thumbnail: a small JPEG, upright, at most
//! 320 pixels on its long side (v1 plan, section 8).

use std::fs::File;
use std::io::{self, BufReader, Seek};
use std::sync::Mutex;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::metadata::Orientation;
use image::{
    DynamicImage, GrayImage, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits, RgbImage,
};
use jpeg_decoder::{CodingProcess, PixelFormat};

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
            let _turn = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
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
        match open_jpeg_small(&mut file, large) {
            Ok(opened) => opened,
            Err(MakeError::Disk(error)) => return Err(MakeError::Disk(error)),
            // The fast JPEG reader does not know every variety of JPEG.
            // The general one is slower but knows more.
            Err(MakeError::Picture(_)) => {
                file.rewind().map_err(MakeError::Disk)?;
                open_any(ImageReader::with_format(file, ImageFormat::Jpeg), large)?
            }
        }
    } else {
        open_any(reader, large)?
    };

    encode(upright_and_small(picture, orientation))
}

/// Opens a JPEG at an eighth, a quarter, or half of its size, whichever is
/// the smallest that is still big enough. This is a feature of the format
/// and many times faster than opening the full picture.
fn open_jpeg_small(
    file: &mut BufReader<File>,
    large: &LargePictures,
) -> Result<(DynamicImage, Orientation), MakeError> {
    let mut decoder = jpeg_decoder::Decoder::new(file);
    decoder.set_max_decoding_buffer_size(MOST_MEMORY as usize);
    decoder.read_info()?;
    let info = decoder
        .info()
        .ok_or_else(|| MakeError::Picture("the JPEG has no picture in it".into()))?;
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
        PixelFormat::RGB24 => {
            DynamicImage::ImageRgb8(RgbImage::from_raw(width, height, pixels).ok_or_else(wrong_size)?)
        }
        PixelFormat::L8 => DynamicImage::ImageLuma8(
            GrayImage::from_raw(width, height, pixels).ok_or_else(wrong_size)?,
        ),
        // Rare kinds (JPEGs made for printing, and 16-bit ones) are left
        // to the general reader.
        PixelFormat::L16 | PixelFormat::CMYK32 => {
            return Err(MakeError::Picture("an unusual kind of JPEG".into()));
        }
    };
    Ok((picture, orientation))
}

/// Opens a picture of any format the core knows, at full size.
fn open_any(
    mut reader: ImageReader<BufReader<File>>,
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

fn encode(picture: RgbImage) -> Result<Vec<u8>, MakeError> {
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
