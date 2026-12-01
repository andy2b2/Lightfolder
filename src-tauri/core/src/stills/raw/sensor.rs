//! A picture from the sensor's record itself, for the one case where
//! that is simple: phones that write Adobe's kind of RAW file (DNG) and
//! store no picture beside it.
//!
//! Such a file holds the sensor's numbers plainly, two bytes for every
//! cell, with no packing to undo, and says in the open what is needed to
//! make colours of them: which cell sees which colour, what number black
//! and white are, what the light was like, and how the sensor's colours
//! relate to a screen's. That is enough for a small picture. It will not
//! match the phone's own photo: the phone brightens shadows, sharpens and
//! evens out its lens, none of which is done here.
//!
//! Every other kind of sensor record is packed in its maker's own way
//! and is left alone.

use std::io::{self, BufReader, Read, Seek, SeekFrom};

use image::RgbImage;

use super::{Entry, Source, Tiff, fractions_of, numbers_of};

/// How many rows of the file one record may be stored as.
pub(super) const MOST_STRIPS: usize = 32_768;
/// How many pairs of rows are read for each row of the small picture.
/// More would be smoother and slower.
const PAIRS_OF_ROWS_READ: u32 = 4;

/// Where the sensor's record is and how its numbers are to be read.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Record {
    little: bool,
    width: u32,
    height: u32,
    rows_per_strip: u32,
    /// Where each strip of rows starts in the file.
    strips: Vec<u64>,
    /// Which colour each cell of the sensor's repeating square of four
    /// sees: 0 red, 1 green, 2 blue.
    colours: [u8; 4],
    /// The number each of those cells gives in the dark.
    black: [f64; 4],
    /// The largest number a cell can give.
    white: f64,
    /// Where the square of four starts: the left and top of the part of
    /// the sensor that sees light.
    origin: (u32, u32),
    /// The part that is the photo: left, top, width and height.
    photo: (u32, u32, u32, u32),
}

/// What the file says about the sensor's colours.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Colour {
    /// What the sensor made of something white in the light the photo
    /// was taken in.
    neutral: Option<[f64; 3]>,
    /// How colours in general turn into the sensor's.
    matrix: Option<[f64; 9]>,
}

/// Reads the colour notes of a file's first table.
pub(super) fn colour<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    entries: &[Entry],
) -> Colour {
    let mut fractions = |tag: u16, count: usize| {
        let entry = entries.iter().find(|entry| entry.tag == tag)?;
        let numbers = fractions_of(source, tiff, entry, count)?;
        (numbers.len() == count).then_some(numbers)
    };
    let neutral = fractions(0xC628, 3)
        .filter(|neutral| neutral.iter().all(|part| *part > 0.0))
        .and_then(|neutral| neutral.try_into().ok());
    // The second of the two is for daylight where both are given.
    let matrix = fractions(0xC622, 9)
        .or_else(|| fractions(0xC621, 9))
        .and_then(|matrix| matrix.try_into().ok());
    Colour { neutral, matrix }
}

/// Reads one table's description of a sensor's record, if it is of the
/// plain kind: not packed, two bytes a cell, colours in a square of four.
pub(super) fn record<R: Read + Seek>(
    source: &mut Source<'_, R>,
    tiff: Tiff,
    entries: &[Entry],
    offsets: &[u64],
    size: (u32, u32),
) -> Option<Record> {
    let (width, height) = size;
    let entry = |tag: u16| entries.iter().find(|entry| entry.tag == tag);
    let mut numbers = |tag: u16, most: usize| numbers_of(source, tiff, entry(tag)?, most);

    if numbers(0x0102, 1)? != [16] {
        return None;
    }
    // Colours laid out in a square of four, on an ordinary grid.
    if numbers(0x828D, 2)? != [2, 2] || numbers(0xC617, 1).is_some_and(|layout| layout != [1]) {
        return None;
    }
    let colours: [u8; 4] = numbers(0x828E, 4)?
        .into_iter()
        .map(|colour| u8::try_from(colour).ok().filter(|colour| *colour <= 2))
        .collect::<Option<Vec<u8>>>()?
        .try_into()
        .ok()?;
    if (0..=2).any(|colour| !colours.contains(&colour)) {
        return None;
    }

    let rows_per_strip = numbers(0x0116, 1)
        .and_then(|rows| u32::try_from(rows[0]).ok())
        .filter(|rows| *rows > 0)
        .unwrap_or(height)
        .min(height);
    if (offsets.len() as u64) < u64::from(height.div_ceil(rows_per_strip)) {
        return None;
    }
    let strips = offsets
        .iter()
        .map(|offset| tiff.base.checked_add(*offset))
        .collect::<Option<Vec<u64>>>()?;

    let white = numbers(0xC61D, 1).map_or(65_535.0, |white| white[0] as f64);
    let mut fractions = |tag: u16, most: usize| fractions_of(source, tiff, entry(tag)?, most);
    let black = match fractions(0xC61A, 4).as_deref() {
        Some([all]) => [*all; 4],
        Some([first, second, third, fourth]) => [*first, *second, *third, *fourth],
        _ => [0.0; 4],
    };
    if black.iter().any(|black| !(0.0..white).contains(black)) {
        return None;
    }

    // The part of the sensor that sees light, as top, left, bottom and
    // right; within it, where the photo starts and how large it is.
    let whole = |number: f64| {
        (0.0..=f64::from(u32::MAX))
            .contains(&number)
            .then_some(number as u32)
    };
    let lit = fractions(0xC68D, 4)
        .and_then(|lit| lit.into_iter().map(whole).collect::<Option<Vec<u32>>>())
        .and_then(|lit| match lit[..] {
            [top, left, bottom, right] if top < bottom && left < right => {
                Some((left, top, right - left, bottom - top))
            }
            _ => None,
        })
        .unwrap_or((0, 0, width, height));
    let pair = |numbers: Option<Vec<f64>>| {
        let numbers = numbers?;
        Some((whole(*numbers.first()?)?, whole(*numbers.get(1)?)?))
    };
    let photo = match (pair(fractions(0xC61F, 2)), pair(fractions(0xC620, 2))) {
        (start, Some((photo_width, photo_height))) => {
            let (across, down) = start.unwrap_or((0, 0));
            (
                lit.0.checked_add(across)?,
                lit.1.checked_add(down)?,
                photo_width,
                photo_height,
            )
        }
        _ => lit,
    };
    let fits = photo.2 >= 2
        && photo.3 >= 2
        && photo.0.checked_add(photo.2)? <= width
        && photo.1.checked_add(photo.3)? <= height;
    fits.then_some(Record {
        little: tiff.little,
        width,
        height,
        rows_per_strip,
        strips,
        colours,
        black,
        white,
        origin: (lit.0, lit.1),
        photo,
    })
}

/// Makes a small picture of the sensor's record: about `at_least` pixels
/// on its long side, or a little more. Only as many rows are in memory at
/// a time as one row of the small picture needs.
pub(crate) fn develop<R: Read + Seek>(
    file: &mut R,
    record: &Record,
    colour: &Colour,
    at_least: u32,
) -> io::Result<RgbImage> {
    let (left, top, photo_width, photo_height) = record.photo;
    // The sensor is taken a square of four cells at a time, and `step`
    // squares each way make one pixel.
    let (squares_wide, squares_high) = (photo_width / 2, photo_height / 2);
    let step = (squares_wide.max(squares_high) / at_least.max(1)).max(1);
    let width = (squares_wide / step).max(1);
    let height = (squares_high / step).max(1);
    let step_across = step.min(squares_wide);
    let pairs_read = step.min(squares_high).min(PAIRS_OF_ROWS_READ);

    let row_bytes = (width * step_across * 2) as usize * 2;
    let mut row = vec![0u8; row_bytes];
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut light = Vec::with_capacity(width as usize * height as usize);
    let mut sums = vec![[0u64; 4]; width as usize];
    let cells_in_each = u64::from(step_across) * u64::from(pairs_read);
    let mut at: Option<u64> = None;

    for line in 0..height {
        sums.fill([0; 4]);
        for pair in 0..pairs_read {
            for lower in 0..2u32 {
                let y = top + (line * step + pair) * 2 + lower;
                let strip = (y / record.rows_per_strip) as usize;
                let place = record.strips.get(strip).copied().ok_or_else(cut_short)?
                    + u64::from(y % record.rows_per_strip) * u64::from(record.width) * 2
                    + u64::from(left) * 2;
                // Moving on from where the last row ended keeps what
                // has been read ahead.
                match at {
                    Some(at) if place >= at && place - at <= i64::MAX as u64 => {
                        reader.seek_relative((place - at) as i64)?;
                    }
                    _ => {
                        reader.seek(SeekFrom::Start(place))?;
                    }
                }
                reader.read_exact(&mut row)?;
                at = Some(place + row_bytes as u64);
                let down = ((y - record.origin.1) % 2) as usize * 2;
                for (number, cell) in row.as_chunks::<2>().0.iter().enumerate() {
                    let value = if record.little {
                        u16::from_le_bytes(*cell)
                    } else {
                        u16::from_be_bytes(*cell)
                    };
                    let x = left + number as u32;
                    let across = ((x - record.origin.0) % 2) as usize;
                    let pixel = number / (step_across as usize * 2);
                    sums[pixel][down + across] += u64::from(value);
                }
            }
        }
        for sum in &sums {
            let mut seen = [0.0f64; 3];
            let mut cells = [0u32; 3];
            for (cell, total) in sum.iter().enumerate() {
                let mean = *total as f64 / cells_in_each as f64;
                let black = record.black[cell];
                let share = ((mean - black) / (record.white - black)).clamp(0.0, 1.0);
                let colour = record.colours[cell] as usize;
                seen[colour] += share;
                cells[colour] += 1;
            }
            for (seen, cells) in seen.iter_mut().zip(cells) {
                *seen /= f64::from(cells.max(1));
            }
            light.push(seen);
        }
    }

    Ok(to_screen_colours(light, colour, width, height))
}

fn cut_short() -> io::Error {
    io::Error::new(
        io::ErrorKind::UnexpectedEof,
        "the sensor's record is cut short",
    )
}

/// How a screen's red, green and blue turn into colours in general.
const FROM_SCREEN: [f64; 9] = [
    0.412_456_4,
    0.357_576_1,
    0.180_437_5,
    0.212_672_9,
    0.715_152_2,
    0.072_175_0,
    0.019_333_9,
    0.119_192_0,
    0.950_304_1,
];

fn times(left: &[f64; 9], right: &[f64; 9]) -> [f64; 9] {
    let mut product = [0.0; 9];
    for row in 0..3 {
        for column in 0..3 {
            product[row * 3 + column] = (0..3)
                .map(|step| left[row * 3 + step] * right[step * 3 + column])
                .sum();
        }
    }
    product
}

fn inverse(of: &[f64; 9]) -> Option<[f64; 9]> {
    let [a, b, c, d, e, f, g, h, i] = *of;
    let size = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if !size.is_finite() || size.abs() < 1e-9 {
        return None;
    }
    Some(
        [
            e * i - f * h,
            c * h - b * i,
            b * f - c * e,
            f * g - d * i,
            a * i - c * g,
            c * d - a * f,
            d * h - e * g,
            b * g - a * h,
            a * e - b * d,
        ]
        .map(|part| part / size),
    )
}

/// How the sensor's colours, once white is white, turn into a screen's.
fn to_screen(colour: &Colour) -> [f64; 9] {
    const AS_THEY_ARE: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let Some(matrix) = colour.matrix else {
        return AS_THEY_ARE;
    };
    // From a screen's colours to the sensor's, set so that the screen's
    // white is the sensor's white; then the other way round.
    let mut from_screen = times(&matrix, &FROM_SCREEN);
    for row in from_screen.as_chunks_mut::<3>().0 {
        let sum: f64 = row.iter().sum();
        if !sum.is_finite() || sum.abs() < 1e-9 {
            return AS_THEY_ARE;
        }
        row.iter_mut().for_each(|part| *part /= sum);
    }
    inverse(&from_screen).unwrap_or(AS_THEY_ARE)
}

/// Turns the sensor's measure of light into the colours of a screen.
fn to_screen_colours(
    mut light: Vec<[f64; 3]>,
    colour: &Colour,
    width: u32,
    height: u32,
) -> RgbImage {
    let neutral = colour.neutral.unwrap_or([1.0; 3]);
    let to_screen = to_screen(colour);
    for pixel in &mut light {
        let white_is_white = [0, 1, 2].map(|part| (pixel[part] / neutral[part]).min(1.0));
        *pixel = [0, 1, 2].map(|row| {
            (0..3)
                .map(|column| to_screen[row * 3 + column] * white_is_white[column])
                .sum::<f64>()
                .clamp(0.0, 1.0)
        });
    }

    // A sensor's record is darker than a photo. It is brightened until
    // its brightest hundredth is white, as RAW programs do.
    const STEPS: usize = 1024;
    let mut counts = [0u32; STEPS];
    for pixel in &light {
        let brightness = 0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2];
        counts[((brightness * STEPS as f64) as usize).min(STEPS - 1)] += 1;
    }
    let mut above = light.len() as u32 / 100;
    let mut brightest = STEPS;
    while brightest > 1 && above >= counts[brightest - 1] {
        above -= counts[brightest - 1];
        brightest -= 1;
    }
    let gain = (STEPS as f64 / brightest as f64).clamp(1.0, 8.0);

    let mut bytes = Vec::with_capacity(light.len() * 3);
    for pixel in &light {
        for part in pixel {
            let linear = (part * gain).min(1.0);
            let shown = if linear <= 0.003_130_8 {
                linear * 12.92
            } else {
                1.055 * linear.powf(1.0 / 2.4) - 0.055
            };
            bytes.push((shown * 255.0).round() as u8);
        }
    }
    RgbImage::from_raw(width, height, bytes).unwrap_or_default()
}
