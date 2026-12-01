//! Moving pictures: an animated GIF, an animated WebP, or an animated PNG.
//!
//! The grid plays such a picture in its tile while the tile is on screen.
//! It does not hand the file to the web engine to play: an engine keeps
//! every picture of a moving picture opened out in memory, hundreds of
//! megabytes for a screenful. Instead the pictures are made small here
//! and laid side by side in one JPEG, a "film", of a size that is known
//! beforehand; the grid shows one of them at a time, by sliding the film
//! along behind an opening the size of the tile's picture.
//!
//! Only files small enough to play cheaply are played; a larger one keeps
//! its still thumbnail, as do all the others. Telling which is which opens
//! nothing out: a few bytes at the start of the file say what it is, and
//! its parts are stepped over, counting the pictures.

use std::io::{self, BufRead, Cursor, Read, Seek, SeekFrom};

use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, Frame, ImageDecoder, ImageResult, Limits, RgbImage, imageops};

use super::picture::{self, THUMBNAIL_SIDE};

/// A file larger than this is not played.
pub const MOST_BYTES: u64 = 4 * 1024 * 1024;
/// A picture with more pixels than this is not played: 800 by 800.
pub const MOST_PIXELS: u64 = 800 * 800;
/// A file with more pictures in it than this is not played: a minute at
/// ten a second.
pub const MOST_PICTURES: u32 = 600;
/// All the pictures of one film together, margins included, have no more
/// pixels than this, so that a film on screen takes about 8 MB of memory
/// at most.
pub const FILM_PIXELS: u64 = 2_000_000;
/// Around each picture in a film its own edge is repeated, this many
/// pixels wide. The grid shows a film larger or smaller than it is, and
/// a picture drawn at another size takes a little colour from whatever
/// lies beside it; this way that is more of the same picture, never the
/// edge of its neighbour.
pub const MARGIN: u32 = 4;
/// The pictures of a film with many of them are made smaller to fit, but
/// not smaller than this on their long side; beyond that, pictures are
/// left out instead.
const SMALLEST_SIDE: u32 = 120;
/// Memory the readers may use for one file.
const READER_MEMORY: u64 = 64 * 1024 * 1024;

/// The kinds of file that can hold a moving picture, by the ending of
/// their names.
pub fn may_be_animated(file_name: &str) -> bool {
    file_name.rsplit_once('.').is_some_and(|(_, ending)| {
        ["gif", "webp", "png", "apng"]
            .iter()
            .any(|kind| ending.eq_ignore_ascii_case(kind))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Gif,
    WebP,
    Png,
}

/// What kind of file this is, going by how it starts.
fn kind_of(start: &[u8]) -> Option<Kind> {
    if start.starts_with(b"GIF87a") || start.starts_with(b"GIF89a") {
        Some(Kind::Gif)
    } else if start.len() >= 12 && start.starts_with(b"RIFF") && &start[8..12] == b"WEBP" {
        Some(Kind::WebP)
    } else if start.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Kind::Png)
    } else {
        None
    }
}

/// A moving picture, as found by stepping over the parts of its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Found {
    width: u32,
    height: u32,
    /// How many pictures it has; or, if only asked whether it moves, 2.
    pictures: u32,
}

impl Found {
    fn plays_cheaply(&self) -> bool {
        self.pictures >= 2
            && self.pictures <= MOST_PICTURES
            && self.width > 0
            && self.height > 0
            && u64::from(self.width) * u64::from(self.height) <= MOST_PIXELS
    }
}

/// Whether the file holds a moving picture that is small enough to play:
/// more than one picture and no more than `MOST_PICTURES`, no more than
/// `MOST_BYTES` long and `MOST_PIXELS` in size. A file that cannot be made
/// sense of is not one.
pub fn plays_cheaply(file: &mut (impl BufRead + Seek), file_bytes: u64) -> io::Result<bool> {
    if file_bytes > MOST_BYTES {
        return Ok(false);
    }
    Ok(look(file)?.is_some_and(|(_, found)| found.plays_cheaply()))
}

/// Steps over the parts of a file. `None` if it is not a moving picture.
fn look(file: &mut (impl BufRead + Seek)) -> io::Result<Option<(Kind, Found)>> {
    file.rewind()?;
    let mut start = [0u8; 32];
    let read = read_as_much(file, &mut start)?;
    let start = &start[..read];
    let Some(kind) = kind_of(start) else {
        return Ok(None);
    };
    let found = match kind {
        Kind::Gif => gif(file, start),
        Kind::WebP => webp(file, start),
        Kind::Png => png(file, start),
    };
    match found {
        Ok(found) => Ok(found
            .filter(|found| found.pictures >= 2)
            .map(|found| (kind, found))),
        // The file ends where more was expected: damaged, not unreadable.
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(error),
    }
}

fn read_as_much(file: &mut impl Read, into: &mut [u8]) -> io::Result<usize> {
    let mut read = 0;
    while read < into.len() {
        match file.read(&mut into[read..])? {
            0 => break,
            more => read += more,
        }
    }
    Ok(read)
}

fn byte(file: &mut impl Read) -> io::Result<u8> {
    let mut one = [0u8; 1];
    file.read_exact(&mut one)?;
    Ok(one[0])
}

fn skip(file: &mut (impl BufRead + Seek), bytes: i64) -> io::Result<()> {
    file.seek(SeekFrom::Current(bytes)).map(drop)
}

/// A GIF: its size, and how many pictures it holds. Counting stops just
/// past the most that are played.
fn gif(file: &mut (impl BufRead + Seek), start: &[u8]) -> io::Result<Option<Found>> {
    if start.len() < 13 {
        return Ok(None);
    }
    let width = u32::from(u16::from_le_bytes([start[6], start[7]]));
    let height = u32::from(u16::from_le_bytes([start[8], start[9]]));
    let colours = |flags: u8| -> i64 {
        if flags & 0x80 != 0 {
            3 * (1 << ((flags & 0x07) + 1))
        } else {
            0
        }
    };
    file.seek(SeekFrom::Start(13))?;
    skip(file, colours(start[10]))?;

    // A part made of pieces, each led by its length, ended by a zero.
    fn skip_pieces(file: &mut (impl BufRead + Seek)) -> io::Result<()> {
        loop {
            match byte(file)? {
                0 => return Ok(()),
                length => skip(file, i64::from(length))?,
            }
        }
    }

    // Steps over one part. Says whether it was a picture, or `None` at
    // the end of the file or at something that is not part of a GIF.
    fn step(
        file: &mut (impl BufRead + Seek),
        colours: impl Fn(u8) -> i64,
    ) -> io::Result<Option<bool>> {
        match byte(file)? {
            // A picture: where it goes, its own colours, then its pixels.
            0x2C => {
                let mut placing = [0u8; 9];
                file.read_exact(&mut placing)?;
                skip(file, colours(placing[8]))?;
                byte(file)?;
                skip_pieces(file)?;
                Ok(Some(true))
            }
            // Notes for the program showing it: timings, comments.
            0x21 => {
                byte(file)?;
                skip_pieces(file)?;
                Ok(Some(false))
            }
            _ => Ok(None),
        }
    }

    let mut pictures = 0;
    while pictures <= MOST_PICTURES {
        match step(file, colours) {
            Ok(Some(true)) => pictures += 1,
            Ok(Some(false)) => {}
            Ok(None) => break,
            // A file cut off part-way still holds the pictures before.
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error),
        }
    }
    Ok(Some(Found {
        width,
        height,
        pictures,
    }))
}

/// A WebP that says it is animated: its size, and how many pictures.
fn webp(file: &mut (impl BufRead + Seek), start: &[u8]) -> io::Result<Option<Found>> {
    // "RIFF", length, "WEBP", "VP8X", length, flags, three unused bytes,
    // then width and height, each less one, in three bytes.
    if start.len() < 30 || &start[12..16] != b"VP8X" || start[20] & 0x02 == 0 {
        return Ok(None);
    }
    let three = |at: usize| u32::from_le_bytes([start[at], start[at + 1], start[at + 2], 0]) + 1;
    let (width, height) = (three(24), three(27));
    // The parts that follow, each named and led by its length; every
    // picture is one named "ANMF".
    file.seek(SeekFrom::Start(30))?;
    let mut pictures = 0;
    loop {
        let mut head = [0u8; 8];
        if read_as_much(file, &mut head)? < head.len() {
            break;
        }
        if &head[..4] == b"ANMF" {
            pictures += 1;
            if pictures > MOST_PICTURES {
                break;
            }
        }
        let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        // Parts are padded to an even length.
        skip(file, i64::from(length) + i64::from(length % 2))?;
    }
    Ok(Some(Found {
        width,
        height,
        pictures,
    }))
}

/// A PNG that says, before its picture, that it is animated: its size,
/// and how many pictures it says it has.
fn png(file: &mut (impl BufRead + Seek), start: &[u8]) -> io::Result<Option<Found>> {
    // The signature, then the first part: length, "IHDR", width, height.
    if start.len() < 24 || &start[12..16] != b"IHDR" {
        return Ok(None);
    }
    let number = |bytes: &[u8]| u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let (width, height) = (number(&start[16..20]), number(&start[20..24]));
    // Past the first part: its 13 bytes and the 4 that check them.
    file.seek(SeekFrom::Start(8 + 8 + 13 + 4))?;
    loop {
        let mut head = [0u8; 8];
        file.read_exact(&mut head)?;
        let length = number(&head[..4]);
        match &head[4..] {
            b"acTL" => {
                let mut pictures = [0u8; 4];
                file.read_exact(&mut pictures)?;
                return Ok(Some(Found {
                    width,
                    height,
                    pictures: number(&pictures),
                }));
            }
            // The picture itself, or the end: no word of animation came.
            b"IDAT" | b"IEND" => return Ok(None),
            _ => skip(file, i64::from(length) + 4)?,
        }
    }
}

/// A moving picture as the grid plays it: its pictures, made small and
/// laid side by side in rows in one JPEG, with how long each is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Film {
    pub jpeg: Vec<u8>,
    /// How many pictures lie side by side in a row, and how many rows.
    pub columns: u32,
    pub rows: u32,
    /// The size of one picture in the film, in pixels.
    pub width: u32,
    pub height: u32,
    /// Around each picture its edge is repeated, this many pixels wide
    /// (see `MARGIN`): the film is `columns` times `width` and twice this
    /// across, and likewise down.
    pub margin: u32,
    /// How long each picture is shown, in thousandths of a second, in the
    /// order they lie in: along the first row, then the next. After the
    /// last comes the first again.
    pub delays_ms: Vec<u32>,
}

/// How a moving picture is fitted into a film.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fit {
    /// The size its pictures are made.
    width: u32,
    height: u32,
    /// Of every this many pictures one is kept, shown for as long as all
    /// of them together.
    every: u32,
    /// How many pictures the film then holds.
    pictures: u32,
}

/// The pixels one picture of this size takes up in a film, with its
/// margin.
fn pixels_in_film(width: u32, height: u32) -> u64 {
    u64::from(width + 2 * MARGIN) * u64::from(height + 2 * MARGIN)
}

/// Pictures are made the size of a thumbnail, never larger than they are.
/// If the film would have too many pixels they are made smaller, down to
/// `SMALLEST_SIDE`; if it still would, pictures are left out evenly.
fn fit(found: Found) -> Fit {
    let (long, short) = (found.width.max(found.height), found.width.min(found.height));
    let size = |side: u32| {
        (
            picture::scaled(found.width, long, side),
            picture::scaled(found.height, long, side),
        )
    };
    let pixels = |side: u32| {
        let (width, height) = size(side);
        pixels_in_film(width, height)
    };
    let fits = |side: u32| u64::from(found.pictures) * pixels(side) <= FILM_PIXELS;

    let mut side = long.min(THUMBNAIL_SIDE);
    let smallest = long.min(SMALLEST_SIDE);
    if !fits(side) {
        let ideal = (FILM_PIXELS as f64 * f64::from(long)
            / (f64::from(found.pictures) * f64::from(short)))
        .sqrt() as u32;
        side = ideal.clamp(smallest, side);
        while side > smallest && !fits(side) {
            side -= 1;
        }
    }
    let (width, height) = size(side);
    let most = (FILM_PIXELS / pixels(side)).max(2) as u32;
    let every = found.pictures.div_ceil(most);
    Fit {
        width,
        height,
        every,
        pictures: found.pictures.div_ceil(every),
    }
}

/// Makes the film of a moving picture from the contents of its file.
/// `None` if the file is not a moving picture, is too large to play
/// cheaply, or cannot be read as one.
pub fn make_film(contents: &[u8]) -> Option<Film> {
    if contents.len() as u64 > MOST_BYTES {
        return None;
    }
    let (kind, found) = look(&mut Cursor::new(contents))
        .ok()
        .flatten()
        .filter(|(_, found)| found.plays_cheaply())?;
    let fit = fit(found);
    let pictures = open_pictures(kind, contents).ok()?;

    // As near to square as the pictures allow.
    let columns = ((f64::from(fit.pictures) * f64::from(fit.height) / f64::from(fit.width))
        .sqrt()
        .ceil() as u32)
        .clamp(1, fit.pictures);
    let rows = fit.pictures.div_ceil(columns);
    // The room one picture takes, with its margin.
    let (across, down) = (fit.width + 2 * MARGIN, fit.height + 2 * MARGIN);
    let mut film = RgbImage::from_pixel(columns * across, rows * down, image::Rgb([255, 255, 255]));
    let mut delays_ms: Vec<u32> = Vec::with_capacity(fit.pictures as usize);

    for (index, picture) in pictures.take(MOST_PICTURES as usize).enumerate() {
        // A file that goes wrong part-way plays as far as it went.
        let Ok(picture) = picture else { break };
        let shown_ms = shown_ms(&picture);
        if !(index as u32).is_multiple_of(fit.every) {
            // Left out: the one before it stays for this one's time too.
            if let Some(before) = delays_ms.last_mut() {
                *before = before.saturating_add(shown_ms);
            }
            continue;
        }
        let place = delays_ms.len() as u32;
        if place >= fit.pictures {
            break;
        }
        let picture = picture.into_buffer();
        if (picture.width(), picture.height()) != (found.width, found.height) {
            return None;
        }
        let small = if (fit.width, fit.height) == (found.width, found.height) {
            picture
        } else {
            imageops::thumbnail(&picture, fit.width, fit.height)
        };
        let (left, top) = ((place % columns) * across, (place / columns) * down);
        for (x, y, pixel) in small.enumerate_pixels() {
            // See-through parts go on white, as in the still thumbnail.
            let [red, green, blue, alpha] = pixel.0.map(u32::from);
            let on_white = |colour: u32| ((colour * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
            film.put_pixel(
                left + MARGIN + x,
                top + MARGIN + y,
                image::Rgb([on_white(red), on_white(green), on_white(blue)]),
            );
        }
        // The margin: the nearest pixel of the picture, repeated.
        for y in 0..down {
            for x in 0..across {
                let nearest = (
                    x.clamp(MARGIN, MARGIN + fit.width - 1),
                    y.clamp(MARGIN, MARGIN + fit.height - 1),
                );
                if nearest != (x, y) {
                    let colour = *film.get_pixel(left + nearest.0, top + nearest.1);
                    film.put_pixel(left + x, top + y, colour);
                }
            }
        }
        delays_ms.push(shown_ms);
    }
    if delays_ms.len() < 2 {
        return None;
    }
    // Fewer pictures than the file said: the rows left empty are cut off.
    let rows = (delays_ms.len() as u32).div_ceil(columns);
    let film = imageops::crop_imm(&film, 0, 0, columns * across, rows * down).to_image();
    Some(Film {
        jpeg: picture::encode_thumbnail(film).ok()?,
        columns,
        rows,
        width: fit.width,
        height: fit.height,
        margin: MARGIN,
        delays_ms,
    })
}

/// How long a picture is shown, the way web browsers read it: a time of a
/// hundredth of a second or less means a tenth, and none is shorter than
/// a fiftieth.
fn shown_ms(picture: &Frame) -> u32 {
    let (numerator, denominator) = picture.delay().numer_denom_ms();
    let ms = numerator / denominator.max(1);
    if ms <= 10 { 100 } else { ms.max(20) }
}

type Pictures<'a> = Box<dyn Iterator<Item = ImageResult<Frame>> + 'a>;

/// The pictures of a moving picture, each whole, one after another.
fn open_pictures(kind: Kind, contents: &[u8]) -> ImageResult<Pictures<'_>> {
    let mut limits = Limits::default();
    limits.max_alloc = Some(READER_MEMORY);
    let file = Cursor::new(contents);
    Ok(match kind {
        Kind::Gif => {
            let mut reader = GifDecoder::new(file)?;
            reader.set_limits(limits)?;
            Box::new(reader.into_frames())
        }
        Kind::WebP => {
            let mut reader = WebPDecoder::new(file)?;
            reader.set_limits(limits)?;
            Box::new(reader.into_frames())
        }
        Kind::Png => {
            let mut reader = PngDecoder::new(file)?;
            reader.set_limits(limits)?;
            Box::new(reader.apng()?.into_frames())
        }
    })
}

/// Moving pictures for tests to use.
#[cfg(test)]
pub(crate) mod testing {
    use std::io::Cursor;

    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame, ImageFormat, Rgba, RgbaImage};

    /// A GIF of this many pictures, each a different colour, a tenth of a
    /// second each.
    pub(crate) fn gif_of(width: u32, height: u32, pictures: usize) -> Vec<u8> {
        let colours: Vec<([u8; 3], u8)> = (0..pictures)
            .map(|index| ([(index * 60 % 256) as u8, 40, 200], 255))
            .collect();
        gif_with(width, height, &colours, &vec![100; pictures])
    }

    /// A GIF of pictures of one colour each, given as the colour and how
    /// solid it is (0 is see-through), shown for the times given.
    pub(crate) fn gif_with(
        width: u32,
        height: u32,
        colours: &[([u8; 3], u8)],
        shown_ms: &[u32],
    ) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new_with_speed(&mut bytes, 30);
            for (([red, green, blue], alpha), ms) in colours.iter().zip(shown_ms) {
                let picture =
                    RgbaImage::from_pixel(width, height, Rgba([*red, *green, *blue, *alpha]));
                encoder
                    .encode_frame(Frame::from_parts(
                        picture,
                        0,
                        0,
                        Delay::from_numer_denom_ms(*ms, 1),
                    ))
                    .unwrap();
            }
        }
        bytes
    }

    /// A PNG with the note that says it holds `pictures` pictures. It
    /// holds one all the same.
    pub(crate) fn png_saying_it_is_animated(pictures: u32) -> Vec<u8> {
        let mut still = Cursor::new(Vec::new());
        RgbaImage::from_pixel(40, 30, Rgba([10, 200, 10, 255]))
            .write_to(&mut still, ImageFormat::Png)
            .unwrap();
        let still = still.into_inner();
        // The note goes straight after the first part, which ends at 33.
        let mut out = still[..33].to_vec();
        out.extend_from_slice(&8u32.to_be_bytes());
        out.extend_from_slice(b"acTL");
        out.extend_from_slice(&pictures.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes()); // plays for ever
        out.extend_from_slice(&[0; 4]); // the check, which is not looked at
        out.extend_from_slice(&still[33..]);
        out
    }

    /// A WebP as far as is looked at: how it starts, and the names and
    /// lengths of its pictures, which are empty.
    pub(crate) fn webp_start(animated: bool, width: u32, height: u32, pictures: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&1000u32.to_le_bytes());
        out.extend_from_slice(b"WEBPVP8X");
        out.extend_from_slice(&10u32.to_le_bytes());
        out.push(if animated { 0x02 } else { 0x00 });
        out.extend_from_slice(&[0; 3]);
        out.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
        out.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
        // How often it plays, and its background.
        out.extend_from_slice(b"ANIM");
        out.extend_from_slice(&6u32.to_le_bytes());
        out.extend_from_slice(&[0; 6]);
        for _ in 0..pictures {
            out.extend_from_slice(b"ANMF");
            out.extend_from_slice(&3u32.to_le_bytes());
            // Three bytes, padded to four.
            out.extend_from_slice(&[0; 4]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::{ImageFormat, Rgba, RgbaImage};

    use super::testing::{gif_of, gif_with, png_saying_it_is_animated, webp_start};
    use super::*;

    fn plays(contents: &[u8]) -> bool {
        plays_cheaply(&mut Cursor::new(contents), contents.len() as u64).unwrap()
    }

    fn found(width: u32, height: u32, pictures: u32) -> Found {
        Found {
            width,
            height,
            pictures,
        }
    }

    #[test]
    fn a_gif_with_several_pictures_plays_and_one_with_a_single_picture_does_not() {
        assert!(plays(&gif_of(120, 90, 3)));
        assert!(plays(&gif_of(120, 90, 2)));
        assert!(!plays(&gif_of(120, 90, 1)));
    }

    #[test]
    fn the_pictures_of_a_gif_are_counted() {
        for pictures in [2, 3, 17] {
            let gif = gif_of(40, 30, pictures);
            assert_eq!(
                look(&mut Cursor::new(&gif)).unwrap(),
                Some((Kind::Gif, found(40, 30, pictures as u32)))
            );
        }
    }

    #[test]
    fn an_animated_webp_and_an_animated_png_play_and_still_ones_do_not() {
        assert!(plays(&webp_start(true, 400, 300, 5)));
        assert!(!plays(&webp_start(false, 400, 300, 0)));
        assert!(!plays(&webp_start(true, 400, 300, 1)));
        assert_eq!(
            look(&mut Cursor::new(webp_start(true, 400, 300, 5))).unwrap(),
            Some((Kind::WebP, found(400, 300, 5)))
        );

        assert!(plays(&png_saying_it_is_animated(12)));
        assert!(!plays(&png_saying_it_is_animated(1)));
        let mut still = Cursor::new(Vec::new());
        RgbaImage::from_pixel(40, 30, Rgba([10, 200, 10, 255]))
            .write_to(&mut still, ImageFormat::Png)
            .unwrap();
        assert!(!plays(&still.into_inner()));
    }

    #[test]
    fn a_moving_picture_too_large_to_play_cheaply_does_not_play() {
        // More pixels than are played.
        assert!(plays(&gif_of(800, 800, 2)));
        assert!(!plays(&gif_of(801, 800, 2)));
        assert!(!plays(&webp_start(true, 2000, 1500, 5)));

        // More pictures than are played.
        assert!(plays(&webp_start(true, 40, 30, MOST_PICTURES)));
        assert!(!plays(&webp_start(true, 40, 30, MOST_PICTURES + 1)));
        assert!(plays(&png_saying_it_is_animated(MOST_PICTURES)));
        assert!(!plays(&png_saying_it_is_animated(MOST_PICTURES + 1)));
        let many = gif_of(4, 4, MOST_PICTURES as usize + 1);
        assert!(!plays(&many));
        assert_eq!(make_film(&many), None);

        // A longer file than is played, whatever is in it.
        let gif = gif_of(120, 90, 3);
        assert!(!plays_cheaply(&mut Cursor::new(&gif), MOST_BYTES + 1).unwrap());
    }

    #[test]
    fn other_files_and_damaged_ones_do_not_play() {
        let gif = gif_of(120, 90, 3);
        for contents in [
            b"".as_slice(),
            b"GIF89a",
            b"this is not a picture at all, whatever its name says",
            &gif[..gif.len() / 4],
            &[0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F'],
        ] {
            assert!(!plays(contents), "{contents:?}");
            assert_eq!(make_film(contents), None, "{contents:?}");
        }
        // A note that lies: it says it moves, and holds one picture.
        assert_eq!(make_film(&png_saying_it_is_animated(12)), None);
    }

    #[test]
    fn files_are_told_apart_by_their_names() {
        for name in ["a.gif", "a.GIF", "a.webp", "a.png", "a.apng"] {
            assert!(may_be_animated(name), "{name}");
        }
        for name in ["a.jpg", "a.mp4", "gif", "a.tiff"] {
            assert!(!may_be_animated(name), "{name}");
        }
    }

    /// A film's JPEG opened, and the room one picture takes in it with
    /// its margin.
    fn opened(film: &Film) -> (RgbImage, u32, u32) {
        let opened = image::load_from_memory(&film.jpeg).unwrap().to_rgb8();
        let (across, down) = (film.width + 2 * film.margin, film.height + 2 * film.margin);
        assert_eq!(
            (opened.width(), opened.height()),
            (film.columns * across, film.rows * down)
        );
        (opened, across, down)
    }

    /// The colour in the middle of one picture of a film.
    fn colour_at(film: &Film, picture: u32) -> [u8; 3] {
        let (opened, across, down) = opened(film);
        let (column, row) = (picture % film.columns, picture / film.columns);
        opened
            .get_pixel(column * across + across / 2, row * down + down / 2)
            .0
    }

    fn close_to(colour: [u8; 3], to: [u8; 3]) -> bool {
        colour.iter().zip(to).all(|(a, b)| a.abs_diff(b) <= 12)
    }

    #[test]
    fn a_film_holds_every_picture_in_order_with_its_time() {
        let colours = [
            [250, 20, 20],
            [20, 250, 20],
            [20, 20, 250],
            [240, 240, 20],
            [20, 240, 240],
        ];
        let gif = gif_with(
            60,
            40,
            &colours.map(|colour| (colour, 255)),
            &[80, 120, 40, 500, 30],
        );

        let film = make_film(&gif).expect("a film");

        assert_eq!((film.width, film.height), (60, 40));
        assert_eq!(film.delays_ms, [80, 120, 40, 500, 30]);
        // Five pictures one and a half times as wide as tall: two across.
        assert_eq!((film.columns, film.rows), (2, 3));
        for (picture, colour) in colours.into_iter().enumerate() {
            assert!(
                close_to(colour_at(&film, picture as u32), colour),
                "picture {picture}: {:?}",
                colour_at(&film, picture as u32)
            );
        }
    }

    #[test]
    fn each_picture_of_a_film_has_its_own_edge_repeated_around_it() {
        // Red, then green: side by side in the film.
        let gif = gif_with(
            40,
            40,
            &[([250, 20, 20], 255), ([20, 250, 20], 255)],
            &[100; 2],
        );
        let film = make_film(&gif).unwrap();
        assert_eq!((film.columns, film.rows, film.margin), (2, 1, MARGIN));

        // The margins around the red picture are red all the way to the
        // green picture's own margin, and to the film's edges. (A JPEG
        // smudges colours a little where they meet, so the pixel next to
        // the join is left out.)
        let (opened, across, down) = opened(&film);
        assert_eq!((across, down), (40 + 2 * MARGIN, 40 + 2 * MARGIN));
        for (x, y, colour) in [
            (0, 0, [250, 20, 20]),
            (0, down - 1, [250, 20, 20]),
            (across / 2, 0, [250, 20, 20]),
            (across - 3, down / 2, [250, 20, 20]),
            (across + 2, down / 2, [20, 250, 20]),
            (2 * across - 1, down - 1, [20, 250, 20]),
        ] {
            let found = opened.get_pixel(x, y).0;
            assert!(
                found.iter().zip(colour).all(|(a, b)| a.abs_diff(b) <= 40),
                "at {x}, {y}: {found:?}"
            );
        }
    }

    #[test]
    fn times_are_read_the_way_web_browsers_read_them() {
        let gif = gif_with(
            20,
            20,
            &[([0, 0, 0], 255); 4],
            // None at all and a hundredth of a second mean a tenth.
            &[0, 10, 20, 70],
        );
        assert_eq!(make_film(&gif).unwrap().delays_ms, [100, 100, 20, 70]);
    }

    #[test]
    fn see_through_parts_of_a_film_are_white() {
        let gif = gif_with(
            40,
            40,
            &[([200, 0, 0], 255), ([0, 0, 0], 0), ([0, 0, 200], 255)],
            &[100; 3],
        );
        let film = make_film(&gif).unwrap();
        assert!(close_to(colour_at(&film, 0), [200, 0, 0]));
        assert!(
            close_to(colour_at(&film, 1), [255, 255, 255]),
            "{:?}",
            colour_at(&film, 1)
        );
    }

    #[test]
    fn large_pictures_are_made_the_size_of_a_thumbnail() {
        let film = make_film(&gif_of(800, 400, 3)).unwrap();
        assert_eq!((film.width, film.height), (320, 160));
        let film = make_film(&gif_of(300, 600, 3)).unwrap();
        assert_eq!((film.width, film.height), (160, 320));
        // Small ones are left the size they are.
        let film = make_film(&gif_of(48, 32, 3)).unwrap();
        assert_eq!((film.width, film.height), (48, 32));
    }

    #[test]
    fn a_film_never_has_more_pixels_than_allowed() {
        // Few pictures: full size, all kept.
        assert_eq!(
            fit(found(640, 480, 20)),
            Fit {
                width: 320,
                height: 240,
                every: 1,
                pictures: 20
            }
        );
        // More: all kept, made smaller.
        let more = fit(found(640, 480, 60));
        assert_eq!((more.every, more.pictures), (1, 60));
        assert!(more.width < 320 && more.width >= SMALLEST_SIDE);
        // Very many: as small as they go, and some left out.
        let many = fit(found(640, 480, 600));
        assert_eq!((many.width, many.height), (120, 90));
        assert_eq!((many.every, many.pictures), (4, 150));

        for found in [
            found(640, 480, 20),
            found(640, 480, 60),
            found(640, 480, 600),
            found(800, 800, 600),
            found(800, 2, 600),
            found(2, 800, 300),
            found(1, 1, 2),
            found(33, 77, 599),
            found(320, 320, 20),
        ] {
            let fit = fit(found);
            // Margins and all.
            let pixels = pixels_in_film(fit.width, fit.height) * u64::from(fit.pictures);
            assert!(pixels <= FILM_PIXELS, "{found:?} {fit:?}");
            assert!(fit.pictures >= 2, "{found:?} {fit:?}");
            assert!(
                fit.pictures * fit.every >= found.pictures,
                "{found:?} {fit:?}"
            );
        }
    }

    #[test]
    fn pictures_left_out_give_their_time_to_the_one_before() {
        // 400 pictures of 200 by 200, a twentieth of a second each: more
        // than fit, even small.
        let colours: Vec<([u8; 3], u8)> = (0..400)
            .map(|index| ([(index % 250) as u8, 100, 100], 255))
            .collect();
        let gif = gif_with(200, 200, &colours, &[50; 400]);

        let film = make_film(&gif).unwrap();

        assert_eq!((film.width, film.height), (120, 120));
        // 122 pictures of that size fit, with their margins; every fourth
        // is kept.
        assert_eq!(film.delays_ms.len(), 100);
        assert!(film.delays_ms.iter().all(|ms| *ms == 200));
        assert_eq!(film.delays_ms.iter().sum::<u32>(), 400 * 50);
        // The fourth picture kept is the thirteenth of the file.
        assert!(
            close_to(colour_at(&film, 3), [12, 100, 100]),
            "{:?}",
            colour_at(&film, 3)
        );
        let pixels = pixels_in_film(film.width, film.height) * film.delays_ms.len() as u64;
        assert!(pixels <= FILM_PIXELS);
    }

    #[test]
    fn a_gif_cut_off_part_way_plays_as_far_as_it_goes() {
        let gif = gif_of(60, 40, 10);
        let film = make_film(&gif[..gif.len() * 6 / 10]).expect("a film");
        assert!(
            (2..10).contains(&film.delays_ms.len()),
            "{}",
            film.delays_ms.len()
        );
        assert_eq!(
            film.rows,
            (film.delays_ms.len() as u32).div_ceil(film.columns)
        );
    }

    #[test]
    fn real_moving_pictures_of_each_kind_make_films() {
        for (name, pictures) in [("moving.gif", 6), ("moving.webp", 6), ("moving.png", 6)] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets/pictures")
                .join(name);
            let contents = std::fs::read(&path).unwrap();
            assert!(plays(&contents), "{name}");
            let film = make_film(&contents).unwrap_or_else(|| panic!("no film of {name}"));
            assert_eq!(film.delays_ms.len(), pictures, "{name}");
            assert_eq!((film.width, film.height), (64, 48), "{name}");
            assert!(
                film.delays_ms.iter().all(|ms| *ms == 200),
                "{name}: {:?}",
                film.delays_ms
            );
            // The first picture is red and the last is blue.
            assert!(
                close_to(colour_at(&film, 0), [254, 0, 0]),
                "{name}: {:?}",
                colour_at(&film, 0)
            );
            assert!(
                close_to(colour_at(&film, 5), [0, 0, 254]),
                "{name}: {:?}",
                colour_at(&film, 5)
            );
        }
    }
}
