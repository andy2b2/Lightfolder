//! Reading a giant PNG or TIFF a little at a time.
//!
//! A scan or a stitched panorama of several hundred megapixels needs
//! gigabytes of memory to open whole. Both formats keep their picture in
//! rows or small blocks, though, and each can be read, shrunk and
//! forgotten before the next. The memory needed is then that of one block
//! and of the small picture being put together, whatever the size of the
//! file.

use std::io::{BufRead, Seek};

use image::{ImageFormat, RgbImage};
use tiff::decoder::{ChunkType, Decoder as TiffDecoder, DecodingResult, Limits as TiffLimits};
use tiff::tags::Tag;

use super::picture::MakeError;

/// One block of a TIFF larger than this is not read: the picture is then
/// one that has to be opened whole, if this computer's memory allows.
const MOST_BLOCK_BYTES: u64 = 64 * 1024 * 1024;
/// How many times smaller a picture can be made here. The sums kept for
/// one pixel of the small picture must fit in 32 bits.
const MOST_TIMES_SMALLER: u32 = 4096;

/// How the numbers for one pixel are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pixel {
    Grey,
    GreyAlpha,
    Rgb,
    Rgba,
    /// Inks rather than light, as files made for printing have.
    Cmyk,
}

impl Pixel {
    fn numbers(self) -> usize {
        match self {
            Pixel::Grey => 1,
            Pixel::GreyAlpha => 2,
            Pixel::Rgb => 3,
            Pixel::Rgba | Pixel::Cmyk => 4,
        }
    }
}

/// Puts a small picture together from the blocks of a large one as they
/// arrive. Each pixel of the small picture is the average of a square of
/// the large one's; see-through parts are put on white.
struct Shrinker {
    times_smaller: u32,
    width: u32,
    height: u32,
    /// Red, green and blue added up for each pixel of the small picture.
    sums: Vec<u32>,
}

impl Shrinker {
    /// For a picture of the given size, to be made at least `at_least`
    /// pixels on its long side. `None` if it cannot be done here.
    fn new(full_width: u32, full_height: u32, at_least: u32) -> Option<Shrinker> {
        let long_side = full_width.max(full_height);
        let times_smaller = (long_side / at_least.max(1)).max(1);
        if full_width == 0 || full_height == 0 || times_smaller > MOST_TIMES_SMALLER {
            return None;
        }
        // The few pixels left over at the right and bottom edges, fewer
        // than one pixel of the small picture, are left out.
        let width = (full_width / times_smaller).max(1);
        let height = (full_height / times_smaller).max(1);
        Some(Shrinker {
            times_smaller,
            width,
            height,
            sums: vec![0; width as usize * height as usize * 3],
        })
    }

    /// Takes in one row of a block: `pixels` are the pixels from `left`
    /// rightwards in row `top` of the large picture.
    fn add_row(&mut self, left: u32, top: u32, pixels: &[u8], layout: Pixel) {
        let y = top / self.times_smaller;
        if y >= self.height {
            return;
        }
        let row = y as usize * self.width as usize * 3;
        let sums = &mut self.sums[row..row + self.width as usize * 3];
        for (offset, pixel) in pixels.chunks_exact(layout.numbers()).enumerate() {
            let x = (left as usize + offset) / self.times_smaller as usize;
            let Some(sum) = sums.get_mut(x * 3..x * 3 + 3) else {
                break;
            };
            let on_white = |value: u8, alpha: u8| {
                let alpha = u32::from(alpha);
                (u32::from(value) * alpha + 255 * (255 - alpha) + 127) / 255
            };
            let rgb = match layout {
                Pixel::Grey => [u32::from(pixel[0]); 3],
                Pixel::GreyAlpha => [on_white(pixel[0], pixel[1]); 3],
                Pixel::Rgb => [pixel[0], pixel[1], pixel[2]].map(u32::from),
                Pixel::Rgba => {
                    [pixel[0], pixel[1], pixel[2]].map(|value| on_white(value, pixel[3]))
                }
                Pixel::Cmyk => {
                    let black = 255 - u32::from(pixel[3]);
                    [pixel[0], pixel[1], pixel[2]].map(|ink| (255 - u32::from(ink)) * black / 255)
                }
            };
            for (sum, value) in sum.iter_mut().zip(rgb) {
                *sum += value;
            }
        }
    }

    fn finish(self) -> Option<RgbImage> {
        let square = self.times_smaller * self.times_smaller;
        let pixels = self
            .sums
            .iter()
            .map(|sum| ((sum + square / 2) / square).min(255) as u8)
            .collect();
        RgbImage::from_raw(self.width, self.height, pixels)
    }
}

/// Reads the PNG or TIFF in `file` a little at a time and returns it
/// shrunk to about `at_least` pixels on its long side, or a little more.
/// `Ok(None)` for a file that cannot be read this way; it may still open
/// whole.
pub(super) fn open_small(
    format: ImageFormat,
    file: &mut (impl BufRead + Seek),
    at_least: u32,
) -> Result<Option<RgbImage>, MakeError> {
    match format {
        ImageFormat::Png => open_png(file, at_least),
        ImageFormat::Tiff => open_tiff(file, at_least),
        _ => Ok(None),
    }
}

fn open_png(
    file: &mut (impl BufRead + Seek),
    at_least: u32,
) -> Result<Option<RgbImage>, MakeError> {
    let mut decoder = png::Decoder::new(file);
    // Palettes and 16-bit numbers become plain 8-bit ones.
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(png_error)?;
    let (full_width, full_height) = reader.info().size();
    let interlaced = reader.info().interlaced;
    let layout = match reader.output_color_type() {
        (png::ColorType::Grayscale, png::BitDepth::Eight) => Pixel::Grey,
        (png::ColorType::GrayscaleAlpha, png::BitDepth::Eight) => Pixel::GreyAlpha,
        (png::ColorType::Rgb, png::BitDepth::Eight) => Pixel::Rgb,
        (png::ColorType::Rgba, png::BitDepth::Eight) => Pixel::Rgba,
        _ => return Ok(None),
    };

    // An "interlaced" PNG holds its rows in an order of its own, and is
    // left to the general reader.
    if interlaced {
        return Ok(None);
    }
    let (width, height) = (full_width, full_height);
    let Some(mut shrinker) = Shrinker::new(width, height, at_least) else {
        return Ok(None);
    };
    let row_bytes = width as usize * layout.numbers();
    for y in 0..height {
        let Some(row) = reader.next_row().map_err(png_error)? else {
            return Err(MakeError::Picture("the PNG ends too soon".into()));
        };
        let Some(pixels) = row.data().get(..row_bytes) else {
            return Err(MakeError::Picture(
                "the PNG's rows are not the length it says".into(),
            ));
        };
        shrinker.add_row(0, y, pixels, layout);
    }
    Ok(shrinker.finish())
}

fn open_tiff(
    file: &mut (impl BufRead + Seek),
    at_least: u32,
) -> Result<Option<RgbImage>, MakeError> {
    let mut limits = TiffLimits::default();
    limits.decoding_buffer_size = MOST_BLOCK_BYTES as usize;
    limits.intermediate_buffer_size = MOST_BLOCK_BYTES as usize;
    // The list of where each strip is: long, for a file with many strips.
    limits.ifd_value_size = MOST_BLOCK_BYTES as usize;
    let mut decoder = TiffDecoder::new(file)
        .map_err(tiff_error)?
        .with_limits(limits);
    let (full_width, full_height) = decoder.dimensions().map_err(tiff_error)?;
    let (layout, bits) = match decoder.colortype().map_err(tiff_error)? {
        tiff::ColorType::Gray(bits) => (Pixel::Grey, bits),
        tiff::ColorType::GrayA(bits) => (Pixel::GreyAlpha, bits),
        tiff::ColorType::RGB(bits) => (Pixel::Rgb, bits),
        tiff::ColorType::RGBA(bits) => (Pixel::Rgba, bits),
        tiff::ColorType::CMYK(bits) => (Pixel::Cmyk, bits),
        _ => return Ok(None),
    };
    if bits != 8 && bits != 16 {
        return Ok(None);
    }
    // Colours kept in separate layers, one after another: rare, and left
    // to the general reader.
    let layers = decoder
        .find_tag_unsigned::<u32>(Tag::PlanarConfiguration)
        .map_err(tiff_error)?;
    if layers.is_some_and(|layers| layers != 1) {
        return Ok(None);
    }

    let (block_width, block_height) = decoder.chunk_dimensions();
    let block_bytes = u64::from(block_width)
        * u64::from(block_height)
        * layout.numbers() as u64
        * u64::from(bits / 8);
    if block_width == 0 || block_height == 0 || block_bytes > MOST_BLOCK_BYTES {
        return Ok(None);
    }
    let (blocks, across) = match decoder.get_chunk_type() {
        ChunkType::Strip => (decoder.strip_count().map_err(tiff_error)?, 1),
        ChunkType::Tile => (
            decoder.tile_count().map_err(tiff_error)?,
            full_width.div_ceil(block_width),
        ),
    };
    let Some(mut shrinker) = Shrinker::new(full_width, full_height, at_least) else {
        return Ok(None);
    };

    let mut narrowed = Vec::new();
    for block in 0..blocks {
        let (width, height) = decoder.chunk_data_dimensions(block);
        let left = (block % across) * block_width;
        let top = (block / across) * block_height;
        let pixels: &[u8] = match decoder.read_chunk(block).map_err(tiff_error)? {
            DecodingResult::U8(bytes) => {
                narrowed = bytes;
                &narrowed
            }
            DecodingResult::U16(words) => {
                narrowed.clear();
                narrowed.extend(words.iter().map(|word| (word >> 8) as u8));
                &narrowed
            }
            _ => return Ok(None),
        };
        let row_bytes = width as usize * layout.numbers();
        if row_bytes == 0 || pixels.len() < row_bytes * height as usize {
            return Err(MakeError::Picture(
                "a part of the TIFF is not the size it says".into(),
            ));
        }
        for (row, pixels) in pixels
            .chunks_exact(row_bytes)
            .take(height as usize)
            .enumerate()
        {
            shrinker.add_row(left, top + row as u32, pixels, layout);
        }
    }
    Ok(shrinker.finish())
}

fn png_error(error: png::DecodingError) -> MakeError {
    match error {
        png::DecodingError::IoError(error) => MakeError::from_io(error),
        other => MakeError::Picture(other.to_string()),
    }
}

fn tiff_error(error: tiff::TiffError) -> MakeError {
    match error {
        tiff::TiffError::IoError(error) => MakeError::from_io(error),
        other => MakeError::Picture(other.to_string()),
    }
}
