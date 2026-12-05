//! The picture to put on the clipboard.
//!
//! The window asks for this when Copy is chosen. The bytes are the photo
//! as it is shown: upright, and no larger than the picture the full-window
//! view already makes. This module does not touch the clipboard. The app
//! does, because that is different on each system, and it puts on whatever
//! that system can hold.

use std::io::Cursor;

use image::codecs::png::PngEncoder;
use image::{
    ExtendedColorType, GenericImageView, ImageEncoder, ImageFormat, ImageReader, Limits, RgbaImage,
};

/// A picture ready for a clipboard: a PNG, and the same pixels as a
/// bottom-up bitmap of the kind Windows pastes into Paint.
pub struct ClipboardImage {
    pub png: Vec<u8>,
    /// A device-independent bitmap: a 40-byte header, then bottom-up BGRA.
    pub dib: Vec<u8>,
}

/// Turns the picture the full-window view would show into clipboard bytes.
/// `mime` is that picture's type (`image/jpeg` and so on). `None` when the
/// bytes are not a picture this can turn into one, or would take too much
/// memory to open.
pub fn clipboard_image(mime: &str, bytes: &[u8]) -> Option<ClipboardImage> {
    let rgba = rgba_of(mime, bytes)?;
    let png = if mime == "image/png" {
        bytes.to_vec()
    } else {
        encode_png(&rgba)?
    };
    Some(ClipboardImage {
        dib: dib_of(&rgba),
        png,
    })
}

/// The most memory spent opening one picture for the clipboard. A picture
/// the window is handed is at most 40 megapixels, and a made one is at
/// most 3840 pixels on its long side. Either fits in this.
const MOST_MEMORY: u64 = 512 * 1024 * 1024;

fn rgba_of(mime: &str, bytes: &[u8]) -> Option<RgbaImage> {
    let format = match mime {
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/gif" => ImageFormat::Gif,
        "image/webp" => ImageFormat::WebP,
        "image/bmp" => ImageFormat::Bmp,
        _ => return None,
    };
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST_MEMORY);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let (width, height) = image.dimensions();
    let pixels = u64::from(width).checked_mul(u64::from(height))?;
    // The bitmap is four bytes a pixel, and the PNG is held as well.
    if pixels.saturating_mul(8) > MOST_MEMORY {
        return None;
    }
    Some(image.into_rgba8())
}

fn encode_png(rgba: &RgbaImage) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(png)
}

/// A device-independent bitmap. The rows are stored bottom first, which
/// is what Windows asks for, in blue, green, red, then alpha.
fn dib_of(rgba: &RgbaImage) -> Vec<u8> {
    let width = rgba.width();
    let height = rgba.height();
    let row = width as usize * 4;
    let pixels = row * height as usize;
    let mut dib = Vec::with_capacity(40 + pixels);
    push_u32(&mut dib, 40);
    push_i32(&mut dib, width as i32);
    push_i32(&mut dib, height as i32);
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    push_u32(&mut dib, 0);
    push_u32(&mut dib, pixels as u32);
    push_u32(&mut dib, 0);
    push_u32(&mut dib, 0);
    push_u32(&mut dib, 0);
    push_u32(&mut dib, 0);
    let source = rgba.as_raw();
    for y in (0..height as usize).rev() {
        let start = y * row;
        let (pixels, _) = source[start..start + row].as_chunks::<4>();
        for pixel in pixels {
            dib.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    dib
}

fn push_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push_i32(bytes: &mut Vec<u8>, value: i32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

    fn png_of(image: &RgbaImage) -> Vec<u8> {
        encode_png(image).unwrap()
    }

    #[test]
    fn a_png_is_kept_and_becomes_a_bottom_up_bitmap() {
        let mut image = RgbaImage::new(1, 2);
        // Top pixel red, bottom pixel blue. A bottom-up bitmap stores blue first.
        image.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        image.put_pixel(0, 1, Rgba([0, 0, 255, 255]));
        let png = png_of(&image);

        let made = clipboard_image("image/png", &png).unwrap();
        assert_eq!(made.png, png);
        assert_eq!(&made.dib[0..4], &40u32.to_le_bytes());
        assert_eq!(&made.dib[4..8], &1i32.to_le_bytes());
        assert_eq!(&made.dib[8..12], &2i32.to_le_bytes());
        assert_eq!(&made.dib[40..44], &[255, 0, 0, 255]);
        assert_eq!(&made.dib[44..48], &[0, 0, 255, 255]);
    }

    #[test]
    fn a_jpeg_becomes_a_png_of_the_same_picture() {
        let image = RgbImage::from_pixel(8, 8, Rgb([20, 180, 40]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95)
            .write_image(image.as_raw(), 8, 8, ExtendedColorType::Rgb8)
            .unwrap();

        let made = clipboard_image("image/jpeg", &jpeg).unwrap();
        assert_eq!(&made.png[..8], b"\x89PNG\r\n\x1a\n");
        let back = rgba_of("image/png", &made.png).unwrap();
        let pixel = back.get_pixel(4, 4).0;
        assert!(pixel[1] > 140 && pixel[1] < 210, "{pixel:?}");
        assert!(pixel[0] < 80, "{pixel:?}");
    }

    #[test]
    fn a_kind_that_is_not_a_picture_is_refused() {
        assert!(clipboard_image("image/tiff", b"not a picture").is_none());
        assert!(clipboard_image("image/jpeg", b"not a jpeg").is_none());
    }
}
