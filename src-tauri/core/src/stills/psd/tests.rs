//! Tests for reading Photoshop files, on files built here and on the
//! ones kept with the tests.

use std::io::Cursor;

use image::Rgb;

use super::*;
use crate::stills::raw::tests::{colours_of, quarters};

/// What goes into a Photoshop file made for a test.
struct Made {
    big: bool,
    /// Photoshop's number for how the numbers stand for colours.
    colours: u16,
    depth: u16,
    width: u32,
    height: u32,
    /// Each channel's rows, one after another.
    channels: Vec<Vec<u8>>,
    packed: bool,
    palette: Vec<u8>,
    resources: Vec<u8>,
}

impl Made {
    /// A picture in red, green and blue, a byte of each.
    fn rgb(picture: &RgbImage) -> Made {
        let channels = (0..3)
            .map(|channel| picture.pixels().map(|pixel| pixel[channel]).collect())
            .collect();
        Made {
            big: false,
            colours: 3,
            depth: 8,
            width: picture.width(),
            height: picture.height(),
            channels,
            packed: false,
            palette: Vec::new(),
            resources: Vec::new(),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = b"8BPS".to_vec();
        out.extend_from_slice(&(if self.big { 2u16 } else { 1 }).to_be_bytes());
        out.extend_from_slice(&[0; 6]);
        out.extend_from_slice(&(self.channels.len() as u16).to_be_bytes());
        out.extend_from_slice(&self.height.to_be_bytes());
        out.extend_from_slice(&self.width.to_be_bytes());
        out.extend_from_slice(&self.depth.to_be_bytes());
        out.extend_from_slice(&self.colours.to_be_bytes());
        out.extend_from_slice(&(self.palette.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.palette);
        out.extend_from_slice(&(self.resources.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.resources);
        // Layers: some, which are stepped over.
        let layers = [0x4C; 37];
        if self.big {
            out.extend_from_slice(&(layers.len() as u64).to_be_bytes());
        } else {
            out.extend_from_slice(&(layers.len() as u32).to_be_bytes());
        }
        out.extend_from_slice(&layers);

        out.extend_from_slice(&u16::from(self.packed).to_be_bytes());
        if !self.packed {
            for channel in &self.channels {
                out.extend_from_slice(channel);
            }
            return out;
        }
        let row_bytes = self.channels[0].len() / self.height as usize;
        let rows: Vec<Vec<u8>> = self
            .channels
            .iter()
            .flat_map(|channel| channel.chunks(row_bytes).map(pack))
            .collect();
        for row in &rows {
            if self.big {
                out.extend_from_slice(&(row.len() as u32).to_be_bytes());
            } else {
                out.extend_from_slice(&(row.len() as u16).to_be_bytes());
            }
        }
        for row in &rows {
            out.extend_from_slice(row);
        }
        out
    }
}

/// Packs a row the way Photoshop does: runs of one byte as a count and
/// the byte, and everything else as it is with its length in front.
fn pack(row: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < row.len() {
        let run = row[at..]
            .iter()
            .take(128)
            .take_while(|byte| **byte == row[at])
            .count();
        if run >= 3 {
            out.push((1 - run as isize) as u8);
            out.push(row[at]);
            at += run;
        } else {
            let length = row[at..]
                .windows(3)
                .take(126)
                .take_while(|three| !(three[0] == three[1] && three[1] == three[2]))
                .count()
                .max(1)
                .min(row.len() - at);
            out.push(length as u8 - 1);
            out.extend_from_slice(&row[at..at + length]);
            at += length;
        }
    }
    out
}

fn small(file: &[u8], at_least: u32) -> Option<RgbImage> {
    open_small(&mut Cursor::new(file), at_least).unwrap()
}

fn asset(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets/stills")
        .join(name);
    std::fs::read(path).unwrap()
}

#[test]
fn the_flat_picture_is_read_and_shrunk_on_the_way() {
    let file = Made::rgb(&quarters(1300, 962)).bytes();

    let picture = small(&file, 640).unwrap();

    // Half the size each way; the odd pixels at the edges are left out.
    assert_eq!(picture.dimensions(), (650, 481));
    assert_eq!(colours_of(&picture), "RGBY");
    assert_eq!(
        header(&file).map(|header| (header.width, header.height)),
        Some((1300, 962))
    );
}

#[test]
fn a_small_picture_is_not_enlarged() {
    let picture = small(&Made::rgb(&quarters(60, 40)).bytes(), 640).unwrap();

    assert_eq!(picture, quarters(60, 40));
}

#[test]
fn packed_rows_are_unpacked() {
    // Rows with runs and without: a pattern that changes every pixel in
    // the right half.
    let mut picture = quarters(200, 100);
    for (x, _, pixel) in picture.enumerate_pixels_mut() {
        if x >= 150 {
            *pixel = Rgb([
                (x * 7 % 256) as u8,
                (x * 13 % 256) as u8,
                (x * 29 % 256) as u8,
            ]);
        }
    }
    let plain = Made::rgb(&picture);
    let packed = Made {
        packed: true,
        ..Made::rgb(&picture)
    };
    assert!(packed.bytes().len() < plain.bytes().len() / 2);

    assert_eq!(small(&packed.bytes(), 640).unwrap(), picture);
}

#[test]
fn the_kind_for_very_large_pictures_is_read() {
    let picture = quarters(200, 100);
    for packed in [false, true] {
        let file = Made {
            big: true,
            packed,
            ..Made::rgb(&picture)
        }
        .bytes();

        assert_eq!(small(&file, 640).unwrap(), picture, "packed: {packed}");
    }
}

#[test]
fn finer_numbers_are_read() {
    let picture = quarters(80, 60);
    let eight = Made::rgb(&picture);

    // Two bytes for each number: the first is the one that matters.
    let sixteen = Made {
        depth: 16,
        channels: eight
            .channels
            .iter()
            .map(|channel| channel.iter().flat_map(|byte| [*byte, 0x9C]).collect())
            .collect(),
        ..Made::rgb(&picture)
    };
    assert_eq!(small(&sixteen.bytes(), 640).unwrap(), picture);

    // Four bytes: a measure of light, from nought to one.
    let thirty_two = Made {
        depth: 32,
        channels: eight
            .channels
            .iter()
            .map(|channel| {
                channel
                    .iter()
                    .flat_map(|byte| (f32::from(*byte) / 255.0).powf(2.2).to_be_bytes())
                    .collect()
            })
            .collect(),
        ..Made::rgb(&picture)
    };
    let read = small(&thirty_two.bytes(), 640).unwrap();
    assert_eq!(colours_of(&read), "RGBY");
    let red = read.get_pixel(10, 10);
    assert!(
        red[0].abs_diff(220) <= 1 && red[1].abs_diff(20) <= 1,
        "{red:?}"
    );
}

#[test]
fn channels_past_the_colour_are_left_out() {
    let picture = quarters(80, 60);
    let mut made = Made::rgb(&picture);
    // See-through everywhere, and a spot colour.
    made.channels.push(vec![0; 80 * 60]);
    made.channels.push(vec![200; 80 * 60]);

    assert_eq!(small(&made.bytes(), 640).unwrap(), picture);
}

#[test]
fn every_way_of_standing_for_colours_is_read() {
    let (width, height) = (80u32, 60u32);
    let pixels = (width * height) as usize;
    let left = |x: usize| x % (width as usize) < (width as usize) / 2;
    let made = |colours: u16, depth: u16, channels: Vec<Vec<u8>>, palette: Vec<u8>| Made {
        colours,
        depth,
        channels,
        palette,
        ..Made::rgb(&quarters(width, height))
    };

    // Grey: light on the left, dark on the right.
    let grey = (0..pixels)
        .map(|at| if left(at) { 200 } else { 40 })
        .collect();
    let read = small(&made(1, 8, vec![grey], Vec::new()).bytes(), 640).unwrap();
    assert_eq!(read.get_pixel(10, 30), &Rgb([200, 200, 200]));
    assert_eq!(read.get_pixel(70, 30), &Rgb([40, 40, 40]));

    // Black and white, a bit for each pixel: a set bit is black.
    let bits =
        (0..height).flat_map(|_| [0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    let read = small(&made(0, 1, vec![bits.collect()], Vec::new()).bytes(), 640).unwrap();
    assert_eq!(read.get_pixel(10, 30), &Rgb([255, 255, 255]));
    assert_eq!(read.get_pixel(70, 30), &Rgb([0, 0, 0]));

    // A list of colours: number 5 is red, number 9 is blue.
    let mut palette = vec![0u8; 768];
    (palette[5], palette[256 + 5], palette[512 + 5]) = (220, 20, 20);
    (palette[9], palette[256 + 9], palette[512 + 9]) = (20, 20, 220);
    let numbers = (0..pixels).map(|at| if left(at) { 5 } else { 9 }).collect();
    let read = small(&made(2, 8, vec![numbers], palette).bytes(), 640).unwrap();
    assert_eq!(read.get_pixel(10, 30), &Rgb([220, 20, 20]));
    assert_eq!(read.get_pixel(70, 30), &Rgb([20, 20, 220]));

    // Inks, stored upside down: 255 is no ink. Magenta and yellow inks
    // make red; cyan and magenta make blue.
    let ink = |on_left: u8, on_right: u8| -> Vec<u8> {
        (0..pixels)
            .map(|at| if left(at) { on_left } else { on_right })
            .collect()
    };
    let inks = vec![ink(255, 0), ink(0, 0), ink(0, 255), ink(255, 255)];
    let read = small(&made(4, 8, inks, Vec::new()).bytes(), 640).unwrap();
    assert_eq!(read.get_pixel(10, 30), &Rgb([255, 0, 0]));
    assert_eq!(read.get_pixel(70, 30), &Rgb([0, 0, 255]));

    // Lightness and two axes of colour: a mid grey, and a strong red.
    let lab = vec![ink(136, 138), ink(128, 208), ink(128, 195)];
    let read = small(&made(9, 8, lab, Vec::new()).bytes(), 640).unwrap();
    let grey = read.get_pixel(10, 30);
    assert!(
        grey.0.iter().all(|part| part.abs_diff(127) <= 3),
        "{grey:?}"
    );
    let red = read.get_pixel(70, 30);
    assert!(red[0] > 240 && red[1] < 40 && red[2] < 40, "{red:?}");
}

#[test]
fn the_files_kept_with_the_tests_are_read() {
    for (name, colours) in [
        ("layers.psd", "RGBY"),
        ("deep.psd", "RGBY"),
        ("print.psd", "RGBY"),
        ("few-colours.psd", "RGBY"),
        ("lab.psd", "RGBY"),
        ("large-kind.psb", "RGBY"),
    ] {
        let picture = small(&asset(name), 640).unwrap_or_else(|| panic!("{name} was not read"));

        assert_eq!(picture.dimensions(), (64, 48), "{name}");
        assert_eq!(colours_of(&picture), colours, "{name}");
    }

    // The same picture in greys: each quarter a grey of its own.
    let grey = small(&asset("grey.psd"), 640).unwrap();
    let quarters: Vec<Rgb<u8>> = [(16, 12), (48, 12), (16, 36), (48, 36)]
        .into_iter()
        .map(|(x, y)| *grey.get_pixel(x, y))
        .collect();
    assert!(
        quarters
            .iter()
            .all(|grey| grey[0] == grey[1] && grey[1] == grey[2])
    );
    assert!(quarters[3][0] > quarters[1][0] && quarters[1][0] > quarters[0][0]);
    assert!(quarters[0][0] > quarters[2][0], "{quarters:?}");
}

#[test]
fn files_that_are_not_read_say_so_and_do_no_harm() {
    let good = Made::rgb(&quarters(80, 60));
    // A way of standing for colours that is not read ("multichannel").
    let unknown = Made {
        colours: 7,
        ..Made::rgb(&quarters(80, 60))
    };
    // Packed in a way that is not read.
    let mut zipped = good.bytes();
    let at = zipped.len() - 80 * 60 * 3 - 2;
    zipped[at..at + 2].copy_from_slice(&2u16.to_be_bytes());
    // Cut short in the middle of the picture, and before it.
    let cut = &good.bytes()[..good.bytes().len() - 500];
    let cut_early = &good.bytes()[..40];

    for file in [
        &unknown.bytes()[..],
        &zipped[..],
        cut,
        cut_early,
        b"8BPS",
        b"",
    ] {
        assert_eq!(small(file, 640), None);
    }
}

#[test]
fn a_picture_said_to_be_enormous_takes_no_memory_to_refuse() {
    // 4,000 million pixels across: far past what is read.
    let mut file = Made::rgb(&quarters(80, 60)).bytes();
    file[18..22].copy_from_slice(&4_000_000_000u32.to_be_bytes());
    assert_eq!(small(&file, 640), None);

    // 300,000 by 300,000, the most a file may say: read as far as the
    // file goes, a row at a time, and found to be cut short.
    file[14..18].copy_from_slice(&300_000u32.to_be_bytes());
    file[18..22].copy_from_slice(&300_000u32.to_be_bytes());
    assert_eq!(small(&file, 640), None);
}

/// Numbers that look random and are the same every time.
fn scrambled(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

#[test]
fn damaged_files_are_read_without_harm() {
    let mut seed = 0x1234_5678_9ABC_DEF1;
    let packed = Made {
        packed: true,
        ..Made::rgb(&quarters(80, 60))
    }
    .bytes();
    for file in [
        packed,
        asset("layers.psd"),
        asset("large-kind.psb"),
        asset("few-colours.psd"),
    ] {
        for round in 0..400 {
            let mut damaged = file.clone();
            for _ in 0..1 + round % 5 {
                // Mostly in the opening and the lists, where the harm
                // would be done.
                let span = if round % 3 == 0 {
                    damaged.len()
                } else {
                    damaged.len().min(900)
                };
                let at = scrambled(&mut seed) as usize % span;
                damaged[at] = scrambled(&mut seed) as u8;
            }
            if round % 4 == 0 {
                damaged.truncate(scrambled(&mut seed) as usize % damaged.len());
            }
            if let Some(picture) = small(&damaged, 640) {
                assert!(picture.width() <= 1280 && picture.height() <= 1280);
            }
            let _ = notes_place(&mut Cursor::new(&damaged));
        }
    }
}

#[test]
fn the_cameras_notes_are_found_among_the_files_resources() {
    let resource = |number: u16, name: &[u8], contents: &[u8]| {
        let mut out = b"8BIM".to_vec();
        out.extend_from_slice(&number.to_be_bytes());
        // The name, its length in front, padded to an even length.
        out.push(name.len() as u8);
        out.extend_from_slice(name);
        if name.len().is_multiple_of(2) {
            out.push(0);
        }
        out.extend_from_slice(&(contents.len() as u32).to_be_bytes());
        out.extend_from_slice(contents);
        if contents.len() % 2 == 1 {
            out.push(0);
        }
        out
    };
    let mut made = Made::rgb(&quarters(80, 60));
    made.resources = [
        resource(0x03ED, b"", &[0; 16]),
        resource(0x0404, b"odd", &[1, 2, 3]),
        resource(0x0422, b"", b"II*\0 the notes"),
        resource(0x0425, b"", &[0; 16]),
    ]
    .concat();
    let file = made.bytes();

    let place = notes_place(&mut Cursor::new(&file)).unwrap().unwrap() as usize;

    assert_eq!(&file[place..place + 14], b"II*\0 the notes");
    // The picture is read as before.
    assert_eq!(small(&file, 640).unwrap(), quarters(80, 60));

    // A file without them.
    let without = Made::rgb(&quarters(80, 60)).bytes();
    assert_eq!(notes_place(&mut Cursor::new(&without)).unwrap(), None);
    // The file kept with the tests has them.
    assert!(
        notes_place(&mut Cursor::new(&asset("layers.psd")))
            .unwrap()
            .is_some()
    );
}
