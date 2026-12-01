//! RAW files of every layout, built here byte by byte the way each maker
//! lays them out, and what is found in them. The same files are used by
//! the tests of thumbnails and of details.

use std::io::Cursor;

use chrono::NaiveDate;
use image::{ImageFormat, Rgb, RgbImage};

use super::*;

const RED: Rgb<u8> = Rgb([220, 20, 20]);
const GREEN: Rgb<u8> = Rgb([20, 170, 20]);
const BLUE: Rgb<u8> = Rgb([20, 20, 220]);
const YELLOW: Rgb<u8> = Rgb([230, 220, 20]);

/// A picture in four quarters: red and green above, blue and yellow
/// below. Whichever way a picture is turned or mirrored, the quarters
/// tell.
pub(crate) fn quarters(width: u32, height: u32) -> RgbImage {
    RgbImage::from_fn(width, height, |x, y| {
        match (x < width / 2, y < height / 2) {
            (true, true) => RED,
            (false, true) => GREEN,
            (true, false) => BLUE,
            (false, false) => YELLOW,
        }
    })
}

/// The colours at the middle of each quarter of `picture`, as letters:
/// top left, top right, bottom left, bottom right.
pub(crate) fn colours_of(picture: &RgbImage) -> String {
    let (width, height) = picture.dimensions();
    [(1, 1), (3, 1), (1, 3), (3, 3)]
        .into_iter()
        .map(|(across, down)| {
            let Rgb([red, green, blue]) = *picture.get_pixel(width * across / 4, height * down / 4);
            let (strong, weak) = (|part: u8| part > 140, |part: u8| part < 115);
            match (red, green, blue) {
                _ if strong(red) && weak(green) && weak(blue) => 'R',
                _ if weak(red) && strong(green) && weak(blue) => 'G',
                _ if weak(red) && weak(green) && strong(blue) => 'B',
                _ if strong(red) && strong(green) && weak(blue) => 'Y',
                _ if red > 215 && green > 215 && blue > 215 => 'W',
                _ if red < 40 && green < 40 && blue < 40 => 'K',
                _ => '?',
            }
        })
        .collect()
}

pub(crate) fn jpeg_of(picture: &RgbImage) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, ImageFormat::Jpeg).unwrap();
    bytes.into_inner()
}

fn quarters_jpeg(width: u32, height: u32) -> Vec<u8> {
    jpeg_of(&quarters(width, height))
}

/// A JPEG with a camera's notes put in, as a camera does.
fn with_notes(jpeg: &[u8], notes: &[u8]) -> Vec<u8> {
    let mut out = jpeg[..2].to_vec();
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&(notes.len() as u16 + 8).to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(notes);
    out.extend_from_slice(&jpeg[2..]);
    out
}

/// The opening of the kind of JPEG a sensor's record is stored as, which
/// is no picture to look at.
fn sensors_jpeg() -> Vec<u8> {
    let mut jpeg = vec![
        0xFF, 0xD8, 0xFF, 0xC3, 0x00, 0x0E, 14, 0x0F, 0xC0, 0x17, 0xA0, 2,
    ];
    jpeg.extend_from_slice(&[1, 0x11, 0, 2, 0x11, 0]);
    jpeg.extend_from_slice(&[0x55; 400]);
    jpeg.extend_from_slice(&[0xFF, 0xD9]);
    jpeg
}

/// How a TIFF layout writes its numbers.
#[derive(Clone, Copy)]
pub(crate) struct Shape {
    pub little: bool,
    /// The variety for files over 4 GB.
    pub big: bool,
    /// The number after the first two letters: 42, or a maker's own.
    pub mark: u16,
}

impl Shape {
    pub(crate) const ORDINARY: Shape = Shape {
        little: true,
        big: false,
        mark: 42,
    };
    pub(crate) const OTHER_WAY_ROUND: Shape = Shape {
        little: false,
        big: false,
        mark: 42,
    };
    pub(crate) const BIG: Shape = Shape {
        little: true,
        big: true,
        mark: 43,
    };

    fn short(self, number: u16) -> [u8; 2] {
        if self.little {
            number.to_le_bytes()
        } else {
            number.to_be_bytes()
        }
    }

    fn long(self, number: u32) -> [u8; 4] {
        if self.little {
            number.to_le_bytes()
        } else {
            number.to_be_bytes()
        }
    }

    fn longer(self, number: u64) -> [u8; 8] {
        if self.little {
            number.to_le_bytes()
        } else {
            number.to_be_bytes()
        }
    }

    /// A place in the file, as long as this layout writes one.
    fn place(self, place: u64) -> Vec<u8> {
        if self.big {
            self.longer(place).to_vec()
        } else {
            self.long(place as u32).to_vec()
        }
    }
}

pub(crate) enum Value {
    Short(Vec<u16>),
    Long(Vec<u32>),
    Text(&'static str),
    /// Each a whole number over another.
    Fractions(Vec<(u32, u32)>),
    /// Plain bytes, kept as the entry's own value.
    Bytes(Vec<u8>),
    /// Stretches of bytes kept elsewhere in the file; the entry says
    /// where each starts.
    Places(Vec<Vec<u8>>),
    /// Tables hanging off this one; the entry says where each starts.
    Tables(Vec<Table>),
    /// A table given as plain bytes, as makers keep their private notes.
    Private(Table),
}

#[derive(Default)]
pub(crate) struct Table {
    pub entries: Vec<(u16, Value)>,
    pub next: Option<Box<Table>>,
}

impl Table {
    pub(crate) fn of(entries: Vec<(u16, Value)>) -> Table {
        Table {
            entries,
            next: None,
        }
    }
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) -> u64 {
    let at = out.len() as u64;
    out.extend_from_slice(bytes);
    at
}

fn write_table(out: &mut Vec<u8>, shape: Shape, table: &Table) -> u64 {
    let next = table
        .next
        .as_deref()
        .map_or(0, |next| write_table(out, shape, next));
    let room = if shape.big { 8 } else { 4 };
    let place_kind = if shape.big { 16 } else { 4 };
    let mut lines = Vec::new();
    for (tag, value) in &table.entries {
        let (kind, count, data): (u16, usize, Vec<u8>) = match value {
            Value::Short(numbers) => (
                3,
                numbers.len(),
                numbers
                    .iter()
                    .flat_map(|number| shape.short(*number))
                    .collect(),
            ),
            Value::Long(numbers) => (
                4,
                numbers.len(),
                numbers
                    .iter()
                    .flat_map(|number| shape.long(*number))
                    .collect(),
            ),
            Value::Text(text) => {
                let mut letters = text.as_bytes().to_vec();
                letters.push(0);
                (2, letters.len(), letters)
            }
            Value::Fractions(fractions) => (
                5,
                fractions.len(),
                fractions
                    .iter()
                    .flat_map(|(over, under)| [shape.long(*over), shape.long(*under)].concat())
                    .collect(),
            ),
            Value::Bytes(bytes) => (7, bytes.len(), bytes.clone()),
            Value::Places(stretches) => {
                let places: Vec<u64> = stretches.iter().map(|bytes| put(out, bytes)).collect();
                (
                    place_kind,
                    places.len(),
                    places
                        .iter()
                        .flat_map(|place| shape.place(*place))
                        .collect(),
                )
            }
            Value::Tables(tables) => {
                let places: Vec<u64> = tables
                    .iter()
                    .map(|table| write_table(out, shape, table))
                    .collect();
                (
                    place_kind,
                    places.len(),
                    places
                        .iter()
                        .flat_map(|place| shape.place(*place))
                        .collect(),
                )
            }
            Value::Private(table) => {
                let at = write_table(out, shape, table);
                let length = out.len() - at as usize;
                // Long enough that it is never kept in the entry itself.
                lines.push((*tag, 7, length.max(16) as u64, None, at));
                continue;
            }
        };
        lines.push((*tag, kind, count as u64, Some(data), 0));
    }
    lines.sort_by_key(|line| line.0);

    let mut fields = Vec::new();
    for (_, _, _, data, at) in &lines {
        let mut field = vec![0u8; room];
        match data {
            Some(data) if data.len() <= room => field[..data.len()].copy_from_slice(data),
            Some(data) => field = shape.place(put(out, data)),
            None => field = shape.place(*at),
        }
        fields.push(field);
    }
    if out.len() % 2 == 1 {
        out.push(0);
    }
    let at = out.len() as u64;
    if shape.big {
        out.extend_from_slice(&shape.longer(lines.len() as u64));
    } else {
        out.extend_from_slice(&shape.short(lines.len() as u16));
    }
    for ((tag, kind, count, _, _), field) in lines.iter().zip(&fields) {
        out.extend_from_slice(&shape.short(*tag));
        out.extend_from_slice(&shape.short(*kind));
        if shape.big {
            out.extend_from_slice(&shape.longer(*count));
        } else {
            out.extend_from_slice(&shape.long(*count as u32));
        }
        out.extend_from_slice(field);
    }
    out.extend_from_slice(&shape.place(next));
    at
}

/// A whole file laid out as TIFF, whose first table is `first`.
pub(crate) fn tiff_file(shape: Shape, first: &Table) -> Vec<u8> {
    let mut out = if shape.little { b"II" } else { b"MM" }.to_vec();
    out.extend_from_slice(&shape.short(shape.mark));
    if shape.big {
        out.extend_from_slice(&shape.short(8));
        out.extend_from_slice(&shape.short(0));
        out.extend_from_slice(&[0; 8]);
    } else {
        out.extend_from_slice(&[0; 4]);
    }
    let first = write_table(&mut out, shape, first);
    if shape.big {
        out[8..16].copy_from_slice(&shape.longer(first));
    } else {
        out[4..8].copy_from_slice(&shape.long(first as u32));
    }
    out
}

/// The camera's settings for a photo, as every test file here has them:
/// 12 June 2021 at 09:30:15, 1/250 s at f/2.8, ISO 400, a 50 mm lens.
fn settings(size: Option<(u32, u32)>) -> Table {
    let mut entries = vec![
        (0x829A, Value::Fractions(vec![(1, 250)])),
        (0x829D, Value::Fractions(vec![(28, 10)])),
        (0x8827, Value::Short(vec![400])),
        (0x9003, Value::Text("2021:06:12 09:30:15")),
        (0x920A, Value::Fractions(vec![(50, 1)])),
        (0xA434, Value::Text("50mm F1.8")),
    ];
    if let Some((width, height)) = size {
        entries.push((0xA002, Value::Long(vec![width])));
        entries.push((0xA003, Value::Long(vec![height])));
    }
    Table::of(entries)
}

/// Where the test photos were taken: 47.6205 north, 122.3493 west.
fn position() -> Table {
    Table::of(vec![
        (1, Value::Text("N")),
        (2, Value::Fractions(vec![(47, 1), (37, 1), (1380, 100)])),
        (3, Value::Text("W")),
        (4, Value::Fractions(vec![(122, 1), (20, 1), (5748, 100)])),
    ])
}

/// The notes a camera puts in a JPEG.
fn jpeg_notes(make: &'static str, model: &'static str, orientation: u16) -> Vec<u8> {
    tiff_file(
        Shape::ORDINARY,
        &Table::of(vec![
            (0x010F, Value::Text(make)),
            (0x0110, Value::Text(model)),
            (0x0112, Value::Short(vec![orientation])),
            (0x8769, Value::Tables(vec![settings(None)])),
            (0x8825, Value::Tables(vec![position()])),
        ]),
    )
}

/// The layout most makers use (Canon CR2, Nikon, Sony, Pentax, Adobe's
/// DNG and the rest): a full-sized JPEG of 600 by 400 in the first table,
/// the sensor's record of 6048 by 4032 in a table hanging off it, and a
/// tiny JPEG with black bars in the table that follows. The camera was
/// held with its right side up (the note says 8), and wrote down that the
/// photo is 6000 by 4000.
pub(crate) fn ordinary(shape: Shape) -> Vec<u8> {
    let preview = quarters_jpeg(600, 400);
    let sensor = sensors_jpeg();
    // 4:3 for a 3:2 photo: the camera pads it with black bars.
    let tiny = jpeg_of(&RgbImage::new(160, 120));
    let record = Table::of(vec![
        (0x0100, Value::Long(vec![6048])),
        (0x0101, Value::Long(vec![4032])),
        (0x0103, Value::Short(vec![7])),
        (0x0106, Value::Short(vec![32803])),
        (0x0117, Value::Long(vec![sensor.len() as u32])),
        (0x0111, Value::Places(vec![sensor])),
    ]);
    let first = Table {
        entries: vec![
            (0x0100, Value::Long(vec![600])),
            (0x0101, Value::Long(vec![400])),
            (0x0103, Value::Short(vec![6])),
            (0x010F, Value::Text("Canon")),
            (0x0110, Value::Text("Canon EOS Test")),
            (0x0117, Value::Long(vec![preview.len() as u32])),
            (0x0111, Value::Places(vec![preview])),
            (0x0112, Value::Short(vec![8])),
            // The date of the last change, which is not the one wanted.
            (0x0132, Value::Text("2022:02:02 02:02:02")),
            (0x014A, Value::Tables(vec![record])),
            (0x8769, Value::Tables(vec![settings(Some((6000, 4000)))])),
            (0x8825, Value::Tables(vec![position()])),
        ],
        next: Some(Box::new(Table::of(vec![
            (0x0202, Value::Long(vec![tiny.len() as u32])),
            (0x0201, Value::Places(vec![tiny])),
        ]))),
    };
    tiff_file(shape, &first)
}

/// A camera that stores its small picture as plain rows of pixels, 240 by
/// 160, beside a sensor's record that is packed (as Mamiya's and others'
/// are). Held on its left side: the note says 6.
pub(crate) fn plain_rows() -> Vec<u8> {
    let picture = quarters(240, 160).into_raw();
    let record = Table::of(vec![
        (0x0100, Value::Long(vec![4016])),
        (0x0101, Value::Long(vec![2672])),
        (0x0102, Value::Short(vec![12])),
        (0x0103, Value::Short(vec![1])),
        (0x0106, Value::Short(vec![32803])),
        (0x0115, Value::Short(vec![1])),
        (0x0117, Value::Long(vec![600])),
        (0x0111, Value::Places(vec![vec![0x5A; 600]])),
    ]);
    tiff_file(
        Shape::OTHER_WAY_ROUND,
        &Table::of(vec![
            (0x0100, Value::Long(vec![240])),
            (0x0101, Value::Long(vec![160])),
            (0x0102, Value::Short(vec![8, 8, 8])),
            (0x0103, Value::Short(vec![1])),
            (0x0106, Value::Short(vec![2])),
            (0x010F, Value::Text("Mamiya-OP Co.,Ltd.")),
            (0x0110, Value::Text("MAMIYA TEST")),
            (0x0112, Value::Short(vec![6])),
            (0x0115, Value::Short(vec![3])),
            (0x0116, Value::Long(vec![160])),
            (0x0117, Value::Long(vec![picture.len() as u32])),
            (0x0111, Value::Places(vec![picture])),
            (0x0132, Value::Text("2021:06:12 09:30:15")),
            (0x014A, Value::Tables(vec![record])),
        ]),
    )
}

/// A phone's RAW file with no picture stored in it: only the sensor's
/// record, 400 cells by 300, two bytes a cell, a row of the file for each
/// row of cells. The scene is the four quarters, in daylight that the
/// sensor sees as half as much red and blue as green. The photo is the
/// middle 384 by 288, and the phone was held upright: the note says 6.
pub(crate) fn phone() -> Vec<u8> {
    let (width, height) = (400u32, 300u32);
    let (black, white) = (64.0, 1023.0);
    let neutral = [0.5, 1.0, 0.5];
    let scene = quarters(384, 288);
    // Red, green, green, blue.
    let colours = [0usize, 1, 1, 2];
    let rows: Vec<Vec<u8>> = (0..height)
        .map(|y| {
            (0..width)
                .flat_map(|x| {
                    let light = if (8..392).contains(&x) && (6..294).contains(&y) {
                        let colour = colours[(y % 2 * 2 + x % 2) as usize];
                        f64::from(scene.get_pixel(x - 8, y - 6)[colour]) / 255.0
                    } else {
                        0.0
                    };
                    // A sensor measures light, not the brightness a
                    // screen shows it as.
                    let colour = colours[(y % 2 * 2 + x % 2) as usize];
                    let measured = light.powf(2.2) * neutral[colour];
                    ((black + measured * (white - black)).round() as u16).to_le_bytes()
                })
                .collect()
        })
        .collect();
    tiff_file(
        Shape::ORDINARY,
        &Table::of(vec![
            (0x00FE, Value::Long(vec![0])),
            (0x0100, Value::Long(vec![width])),
            (0x0101, Value::Long(vec![height])),
            (0x0102, Value::Short(vec![16])),
            (0x0103, Value::Short(vec![1])),
            (0x0106, Value::Short(vec![32803])),
            (0x010F, Value::Text("Google")),
            (0x0110, Value::Text("Test Phone")),
            (0x0112, Value::Short(vec![6])),
            (0x0115, Value::Short(vec![1])),
            (0x0116, Value::Long(vec![1])),
            (0x0117, Value::Long(vec![width * 2; height as usize])),
            (0x0111, Value::Places(rows)),
            (0x828D, Value::Short(vec![2, 2])),
            (0x828E, Value::Bytes(vec![0, 1, 1, 2])),
            (0x8769, Value::Tables(vec![settings(None)])),
            (0xC612, Value::Bytes(vec![1, 4, 0, 0])),
            (0xC61A, Value::Fractions(vec![(64, 1); 4])),
            (0xC61D, Value::Long(vec![1023])),
            (0xC61F, Value::Long(vec![8, 6])),
            (0xC620, Value::Long(vec![384, 288])),
            (0xC628, Value::Fractions(vec![(1, 2), (1, 1), (1, 2)])),
        ]),
    )
}

/// Panasonic's and Leica's layout (RW2, RWL): TIFF under another number,
/// the JPEG kept whole in the first table, and the sensor's edges given
/// in the maker's own terms. The photo is 4000 by 3000.
pub(crate) fn panasonic() -> Vec<u8> {
    let jpeg = with_notes(
        &quarters_jpeg(640, 480),
        &jpeg_notes("Panasonic", "DMC-TEST", 1),
    );
    tiff_file(
        Shape {
            mark: 0x55,
            ..Shape::ORDINARY
        },
        &Table::of(vec![
            (0x0002, Value::Short(vec![4016])),
            (0x0003, Value::Short(vec![3016])),
            (0x0004, Value::Short(vec![4])),
            (0x0005, Value::Short(vec![8])),
            (0x0006, Value::Short(vec![3004])),
            (0x0007, Value::Short(vec![4008])),
            (0x0017, Value::Short(vec![200])),
            (0x002E, Value::Bytes(jpeg)),
            (0x010F, Value::Text("Panasonic")),
            (0x0110, Value::Text("DMC-TEST")),
            (0x0112, Value::Short(vec![1])),
        ]),
    )
}

/// Fujifilm's layout (RAF): a heading that says where the one JPEG is and
/// where a short list about the sensor is. The photo is 6000 by 4000,
/// taken with the camera on its left side.
pub(crate) fn fujifilm() -> Vec<u8> {
    let jpeg = with_notes(
        &quarters_jpeg(480, 320),
        &jpeg_notes("FUJIFILM", "X-TEST", 6),
    );
    let mut list = 2u32.to_be_bytes().to_vec();
    list.extend_from_slice(&[0x01, 0x00, 0x00, 0x04, 0x0F, 0xC0, 0x17, 0xA0]);
    list.extend_from_slice(&[0x01, 0x11, 0x00, 0x04]);
    list.extend_from_slice(&4000u16.to_be_bytes());
    list.extend_from_slice(&6000u16.to_be_bytes());

    let mut out = b"FUJIFILMCCD-RAW 0201FF129502X-TEST".to_vec();
    out.resize(160, 0);
    out[84..88].copy_from_slice(&160u32.to_be_bytes());
    out[88..92].copy_from_slice(&(jpeg.len() as u32).to_be_bytes());
    out[92..96].copy_from_slice(&(160 + jpeg.len() as u32).to_be_bytes());
    out[96..100].copy_from_slice(&(list.len() as u32).to_be_bytes());
    out.extend_from_slice(&jpeg);
    out.extend_from_slice(&list);
    out.extend_from_slice(&[0x33; 2000]);
    out
}

/// Sigma's layout (X3F): parts one after another and a list of them at
/// the end. `newer` is the longer heading of later cameras; `plain` is
/// the oldest cameras' picture, stored as rows of pixels. The photo is
/// 2640 by 1760, turned 90 degrees clockwise.
pub(crate) fn sigma(newer: bool, plain: bool) -> Vec<u8> {
    let mut out = b"FOVb".to_vec();
    out.extend_from_slice(&(if newer { 0x0004_0000u32 } else { 0x0002_0003 }).to_le_bytes());
    out.resize(if newer { 104 } else { 72 }, 0);
    let at = if newer { 40 } else { 28 };
    out[at..at + 4].copy_from_slice(&2640u32.to_le_bytes());
    out[at + 4..at + 8].copy_from_slice(&1760u32.to_le_bytes());
    out[at + 8..at + 12].copy_from_slice(&90u32.to_le_bytes());

    let part_at = out.len() as u32;
    out.extend_from_slice(b"SECi");
    out.extend_from_slice(&0x0002_0000u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    if plain {
        // Each row is padded to a multiple of four bytes.
        let picture = quarters(150, 100);
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&150u32.to_le_bytes());
        out.extend_from_slice(&100u32.to_le_bytes());
        out.extend_from_slice(&452u32.to_le_bytes());
        for row in picture.as_raw().chunks(450) {
            out.extend_from_slice(row);
            out.extend_from_slice(&[0, 0]);
        }
    } else {
        out.extend_from_slice(&18u32.to_le_bytes());
        out.extend_from_slice(&480u32.to_le_bytes());
        out.extend_from_slice(&320u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&with_notes(
            &quarters_jpeg(480, 320),
            &jpeg_notes("SIGMA", "SIGMA TEST", 1),
        ));
    }
    let part_length = out.len() as u32 - part_at;

    let list_at = out.len() as u32;
    out.extend_from_slice(b"SECd");
    out.extend_from_slice(&0x0002_0000u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&part_at.to_le_bytes());
    out.extend_from_slice(&part_length.to_le_bytes());
    out.extend_from_slice(if plain { b"IMAG" } else { b"IMA2" });
    out.extend_from_slice(&list_at.to_le_bytes());
    out
}

/// One stretch of Canon's oldest layout: the values, then the list of
/// them, then where the list starts.
fn canon_stretch(values: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut lines = Vec::new();
    for (tag, value) in values {
        lines.push((*tag, value.len() as u32, out.len() as u32));
        out.extend_from_slice(value);
    }
    let list_at = out.len() as u32;
    out.extend_from_slice(&(lines.len() as u16).to_le_bytes());
    for (tag, length, at) in lines {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&at.to_le_bytes());
    }
    out.extend_from_slice(&list_at.to_le_bytes());
    out
}

/// Canon's oldest layout (CRW): lists within lists. The photo is 3072 by
/// 2048, turned 270 degrees clockwise, taken on 12 June 2021 at 09:30:15.
pub(crate) fn canon_oldest() -> Vec<u8> {
    let mut about = 3072u32.to_le_bytes().to_vec();
    about.extend_from_slice(&2048u32.to_le_bytes());
    about.extend_from_slice(&1.0f32.to_le_bytes());
    about.extend_from_slice(&270u32.to_le_bytes());
    let taken = NaiveDate::from_ymd_opt(2021, 6, 12)
        .unwrap()
        .and_hms_opt(9, 30, 15)
        .unwrap()
        .and_utc()
        .timestamp() as u32;
    let mut when = taken.to_le_bytes().to_vec();
    when.extend_from_slice(&[0; 8]);
    let picture = canon_stretch(&[(0x1810, about), (0x180E, when)]);
    let camera = canon_stretch(&[(0x080A, b"Canon\0Canon EOS OLD\0".to_vec())]);

    let mut out = b"II".to_vec();
    out.extend_from_slice(&26u32.to_le_bytes());
    out.extend_from_slice(b"HEAPCCDR");
    out.resize(26, 0);
    out.extend_from_slice(&canon_stretch(&[
        (0x2005, vec![0x44; 3000]),
        (0x2007, quarters_jpeg(480, 320)),
        (0x300A, picture),
        (0x2807, camera),
    ]));
    out
}

fn boxed(name: &[u8; 4], contents: &[u8]) -> Vec<u8> {
    let mut out = (contents.len() as u32 + 8).to_be_bytes().to_vec();
    out.extend_from_slice(name);
    out.extend_from_slice(contents);
    out
}

/// Canon's newest layout (CR3): boxes within boxes. The camera's note of
/// which way up it was held (here 6) is in one; the JPEG is in another.
pub(crate) fn canon_newest() -> Vec<u8> {
    let notes = tiff_file(
        Shape::ORDINARY,
        &Table::of(vec![
            (0x010F, Value::Text("Canon")),
            (0x0110, Value::Text("Canon EOS NEW")),
            (0x0112, Value::Short(vec![6])),
        ]),
    );
    let mut canons = vec![0x85; 16];
    canons.extend_from_slice(&boxed(b"CNCV", b"CanonCR3_001/00.10.00/00.00.00"));
    canons.extend_from_slice(&boxed(b"CMT1", &notes));

    let mut out = boxed(b"ftyp", b"crx \0\0\0\x01crx isom");
    out.extend_from_slice(&boxed(b"moov", &boxed(b"uuid", &canons)));
    let mut preview = vec![0xEA; 16];
    preview.extend_from_slice(&[0; 8]);
    preview.extend_from_slice(&boxed(
        b"PRVW",
        &[
            &[0u8; 16][..],
            &with_notes(
                &quarters_jpeg(480, 320),
                &jpeg_notes("Canon", "Canon EOS NEW", 6),
            ),
        ]
        .concat(),
    ));
    out.extend_from_slice(&boxed(b"uuid", &preview));
    out.extend_from_slice(&boxed(b"mdat", &[0x66; 3000]));
    out
}

/// Minolta's layout (MRW): named blocks, one of them laid out as TIFF,
/// whose private notes say where the picture for the camera's screen is.
/// That picture is a JPEG but for its first byte. `whole` is the older
/// cameras' way, with the picture kept among the notes themselves.
pub(crate) fn minolta(whole: bool) -> Vec<u8> {
    let mut jpeg = quarters_jpeg(640, 480);
    jpeg[0] = 0x00;
    let private = if whole {
        Table::of(vec![(0x0081, Value::Bytes(jpeg))])
    } else {
        Table::of(vec![
            (0x0089, Value::Long(vec![jpeg.len() as u32])),
            (0x0088, Value::Places(vec![jpeg])),
        ])
    };
    let mut camera_settings = settings(Some((3008, 2000)));
    camera_settings
        .entries
        .push((0x927C, Value::Private(private)));
    let notes = tiff_file(
        Shape::OTHER_WAY_ROUND,
        &Table::of(vec![
            (0x010F, Value::Text("KONICA MINOLTA")),
            (0x0110, Value::Text("MINOLTA TEST")),
            (0x0112, Value::Short(vec![1])),
            (0x8769, Value::Tables(vec![camera_settings])),
        ]),
    );

    let mut blocks = b"\0PRD".to_vec();
    blocks.extend_from_slice(&24u32.to_be_bytes());
    blocks.extend_from_slice(&[0x11; 24]);
    blocks.extend_from_slice(b"\0TTW");
    blocks.extend_from_slice(&(notes.len() as u32).to_be_bytes());
    blocks.extend_from_slice(&notes);

    let mut out = b"\0MRM".to_vec();
    out.extend_from_slice(&(blocks.len() as u32).to_be_bytes());
    out.extend_from_slice(&blocks);
    out.extend_from_slice(&[0x77; 3000]);
    out
}

fn found_in(file: &[u8], at_least: u32) -> Found {
    find(&mut Cursor::new(file), file.len() as u64, at_least).unwrap()
}

fn notes_of(file: &[u8]) -> Notes {
    notes(&mut Cursor::new(file), file.len() as u64).unwrap()
}

fn taken() -> Option<chrono::NaiveDateTime> {
    NaiveDate::from_ymd_opt(2021, 6, 12)
        .unwrap()
        .and_hms_opt(9, 30, 15)
}

#[test]
fn every_layout_gives_up_its_stored_picture_and_which_way_up_the_camera_was() {
    for (name, file, size, form, orientation) in [
        (
            "ordinary",
            ordinary(Shape::ORDINARY),
            (600, 400),
            Form::Jpeg,
            Some(8),
        ),
        (
            "the other way round",
            ordinary(Shape::OTHER_WAY_ROUND),
            (600, 400),
            Form::Jpeg,
            Some(8),
        ),
        ("big", ordinary(Shape::BIG), (600, 400), Form::Jpeg, Some(8)),
        ("plain rows", plain_rows(), (240, 160), Form::Rgb, Some(6)),
        ("Panasonic", panasonic(), (640, 480), Form::Jpeg, Some(1)),
        // The camera's note is in the JPEG, and is read from there.
        ("Fujifilm", fujifilm(), (480, 320), Form::Jpeg, None),
        (
            "Sigma",
            sigma(false, false),
            (480, 320),
            Form::Jpeg,
            Some(6),
        ),
        (
            "newer Sigma",
            sigma(true, false),
            (480, 320),
            Form::Jpeg,
            Some(6),
        ),
        (
            "oldest Sigma",
            sigma(false, true),
            (150, 100),
            Form::Rgb,
            Some(6),
        ),
        (
            "oldest Canon",
            canon_oldest(),
            (480, 320),
            Form::Jpeg,
            Some(8),
        ),
        (
            "newest Canon",
            canon_newest(),
            (480, 320),
            Form::Jpeg,
            Some(6),
        ),
        (
            "Minolta",
            minolta(false),
            (640, 480),
            Form::JpegWithWrongStart,
            Some(1),
        ),
        (
            "older Minolta",
            minolta(true),
            (640, 480),
            Form::JpegWithWrongStart,
            Some(1),
        ),
    ] {
        let found = found_in(&file, 320);
        let best = found
            .best(320)
            .unwrap_or_else(|| panic!("{name}: no picture found"));

        assert_eq!((best.width, best.height), size, "{name}");
        assert_eq!(best.form, form, "{name}");
        assert_eq!(found.orientation, orientation, "{name}");
        // What was found is where it was said to be.
        let stored = &file[best.offset as usize..(best.offset + best.length) as usize];
        match form {
            Form::Jpeg => {
                let picture = image::load_from_memory(stored).unwrap().into_rgb8();
                assert_eq!(colours_of(&picture), "RGBY", "{name}");
            }
            Form::JpegWithWrongStart => assert_eq!(stored[..3], [0x00, 0xD8, 0xFF], "{name}"),
            _ => assert_eq!(&stored[..3], &RED.0, "{name}"),
        }
    }
}

#[test]
fn the_sensors_record_is_never_taken_for_a_picture() {
    let found = found_in(&ordinary(Shape::ORDINARY), 320);

    let sizes: Vec<(u32, u32)> = found
        .pictures
        .iter()
        .map(|picture| (picture.width, picture.height))
        .collect();
    assert_eq!(sizes, [(600, 400), (160, 120)]);
    assert_eq!(found.sensor, None, "a packed record is left alone");
}

#[test]
fn a_tiny_picture_padded_with_black_bars_is_passed_over_for_one_of_the_photos_shape() {
    let found = found_in(&ordinary(Shape::ORDINARY), 100);

    // 160 by 120 would be large enough, but it is not the photo's shape.
    let best = found.best(100).unwrap();
    assert_eq!((best.width, best.height), (600, 400));
}

#[test]
fn a_picture_the_tables_do_not_name_is_found_by_searching() {
    // Kept among the maker's private notes, as many cameras' largest is.
    let file = tiff_file(
        Shape::ORDINARY,
        &Table::of(vec![
            (0x010F, Value::Text("NIKON CORPORATION")),
            (0x0112, Value::Short(vec![3])),
            (
                0x927C,
                Value::Bytes([&b"Nikon\0\x02\x10\0\0"[..], &quarters_jpeg(640, 424)].concat()),
            ),
        ]),
    );

    let found = found_in(&file, 320);

    let best = found.best(320).unwrap();
    assert_eq!((best.width, best.height), (640, 424));
    let stored = &file[best.offset as usize..(best.offset + best.length) as usize];
    assert_eq!(stored, quarters_jpeg(640, 424), "all of it and no more");
    assert_eq!(found.orientation, Some(3));
}

#[test]
fn every_layout_gives_up_what_the_camera_wrote_down() {
    let place = (47.6205, -122.3493);
    for (name, file, make, model, orientation, size, complete) in [
        (
            "ordinary",
            ordinary(Shape::ORDINARY),
            "Canon",
            "Canon EOS Test",
            8,
            (6000, 4000),
            true,
        ),
        (
            "big",
            ordinary(Shape::BIG),
            "Canon",
            "Canon EOS Test",
            8,
            (6000, 4000),
            true,
        ),
        (
            "Panasonic",
            panasonic(),
            "Panasonic",
            "DMC-TEST",
            1,
            (4000, 3000),
            true,
        ),
        (
            "Fujifilm",
            fujifilm(),
            "FUJIFILM",
            "X-TEST",
            6,
            (6000, 4000),
            true,
        ),
        (
            "Sigma",
            sigma(false, false),
            "SIGMA",
            "SIGMA TEST",
            6,
            (2640, 1760),
            true,
        ),
        (
            "newer Sigma",
            sigma(true, false),
            "SIGMA",
            "SIGMA TEST",
            6,
            (2640, 1760),
            true,
        ),
        (
            "oldest Canon",
            canon_oldest(),
            "Canon",
            "Canon EOS OLD",
            8,
            (3072, 2048),
            false,
        ),
        (
            "Minolta",
            minolta(false),
            "KONICA MINOLTA",
            "MINOLTA TEST",
            1,
            (3008, 2000),
            false,
        ),
        (
            "phone",
            phone(),
            "Google",
            "Test Phone",
            6,
            (384, 288),
            false,
        ),
    ] {
        let notes = notes_of(&file);

        assert_eq!(notes.taken, taken(), "{name}");
        assert_eq!(notes.make.as_deref(), Some(make), "{name}");
        assert_eq!(notes.model.as_deref(), Some(model), "{name}");
        assert_eq!(notes.orientation, Some(orientation), "{name}");
        assert_eq!(notes.size, Some(size), "{name}");
        if name != "oldest Canon" {
            assert_eq!(notes.exposure_s, Some(1.0 / 250.0), "{name}");
            assert_eq!(notes.f_number, Some(2.8), "{name}");
            assert_eq!(notes.focal_length_mm, Some(50.0), "{name}");
            assert_eq!(notes.lens.as_deref(), Some("50mm F1.8"), "{name}");
        }
        if complete {
            // Panasonic's own number for the sensitivity wins over the
            // stored JPEG's.
            let iso = if name == "Panasonic" { 200 } else { 400 };
            assert_eq!(notes.iso, Some(iso), "{name}");
            let (latitude, longitude) = notes.place.unwrap_or_else(|| panic!("{name}: no place"));
            assert!((latitude - place.0).abs() < 1e-6, "{name}");
            assert!((longitude - place.1).abs() < 1e-6, "{name}");
        }
    }
}

#[test]
fn a_raw_file_with_one_date_only_is_dated_by_it() {
    let notes = notes_of(&plain_rows());

    assert_eq!(notes.taken, taken());
    assert_eq!(notes.model.as_deref(), Some("MAMIYA TEST"));
    // The sensor's size, for want of anything better.
    assert_eq!(notes.size, Some((4016, 2672)));
}

#[test]
fn the_size_written_down_is_not_believed_when_it_is_the_small_pictures() {
    // Some makers write the stored JPEG's size where the photo's belongs.
    let record = Table::of(vec![
        (0x0100, Value::Long(vec![6048])),
        (0x0101, Value::Long(vec![4032])),
        (0x0103, Value::Short(vec![7])),
    ]);
    let file = tiff_file(
        Shape::ORDINARY,
        &Table::of(vec![
            (0x0110, Value::Text("Some camera")),
            (0x014A, Value::Tables(vec![record])),
            (0x8769, Value::Tables(vec![settings(Some((1620, 1080)))])),
        ]),
    );

    assert_eq!(notes_of(&file).size, Some((6048, 4032)));
}

#[test]
fn a_phones_plain_sensor_record_is_made_into_a_picture() {
    let file = phone();
    let found = found_in(&file, 320);
    assert!(found.pictures.is_empty(), "the phone stored no picture");
    assert_eq!(found.orientation, Some(6));
    let record = found.sensor.as_ref().expect("a plain sensor record");

    let picture = develop(&mut Cursor::new(&file), record, &found.colour, 320).unwrap();

    // Half the photo's size each way: four cells make one pixel.
    assert_eq!(picture.dimensions(), (192, 144));
    assert_eq!(colours_of(&picture), "RGBY");
    // White is white: the yellow quarter is as red as it is green.
    let yellow = picture.get_pixel(144, 108);
    assert!(yellow[0].abs_diff(yellow[1]) < 12, "{yellow:?}");
    // Nothing of the dark edge around the photo.
    assert_eq!(
        colours_of(&image::imageops::crop_imm(&picture, 0, 0, 8, 8).to_image()),
        "RRRR"
    );
}

#[test]
fn a_large_sensor_record_is_read_a_few_rows_at_a_time() {
    let file = phone();
    let found = found_in(&file, 320);
    let record = found.sensor.as_ref().unwrap();

    // Asked for a small picture, most rows of the file are stepped over.
    let picture = develop(&mut Cursor::new(&file), record, &found.colour, 24).unwrap();

    assert_eq!(picture.dimensions(), (24, 18));
    assert_eq!(colours_of(&picture), "RGBY");
}

#[test]
fn a_sensor_record_cut_short_is_damage_and_not_a_picture() {
    let file = phone();
    let found = found_in(&file, 320);
    let record = found.sensor.as_ref().unwrap();
    // The rows are at the start of the file; what describes them is at
    // the end.
    let mut cut = Cursor::new(&file[..60_000]);

    let outcome = develop(&mut cut, record, &found.colour, 320);

    assert_eq!(outcome.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
}

#[test]
fn rows_of_pixels_the_file_is_too_short_to_hold_are_not_a_picture() {
    // A phone that says its small picture is larger than the file.
    let file = tiff_file(
        Shape::ORDINARY,
        &Table::of(vec![
            (0x0100, Value::Long(vec![504])),
            (0x0101, Value::Long(vec![378])),
            (0x0102, Value::Short(vec![12, 12, 12])),
            (0x0103, Value::Short(vec![1])),
            (0x0106, Value::Short(vec![6])),
            (0x0115, Value::Short(vec![3])),
            (0x0117, Value::Long(vec![504 * 378 * 3])),
            (0x0111, Value::Places(vec![vec![0x80; 504 * 378 * 3 / 2]])),
        ]),
    );

    assert!(found_in(&file, 320).pictures.is_empty());
}

#[test]
fn rows_of_brightness_and_colour_are_a_picture() {
    let file = tiff_file(
        Shape::ORDINARY,
        &Table::of(vec![
            (0x0100, Value::Long(vec![40])),
            (0x0101, Value::Long(vec![30])),
            (0x0102, Value::Short(vec![8, 8, 8])),
            (0x0103, Value::Short(vec![1])),
            (0x0106, Value::Short(vec![6])),
            (0x0115, Value::Short(vec![3])),
            (0x0117, Value::Long(vec![40 * 30 * 3])),
            (0x0111, Value::Places(vec![[76u8, 85, 255].repeat(40 * 30)])),
        ]),
    );

    let found = found_in(&file, 320);

    let best = found.best(320).unwrap();
    assert_eq!(
        (best.width, best.height, best.form),
        (40, 30, Form::BrightnessAndColour)
    );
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
    let files = [
        ordinary(Shape::ORDINARY),
        ordinary(Shape::BIG),
        plain_rows(),
        phone(),
        panasonic(),
        fujifilm(),
        sigma(false, false),
        sigma(true, false),
        sigma(false, true),
        canon_oldest(),
        canon_newest(),
        minolta(false),
        minolta(true),
    ];
    let mut seed = 0x2545_F491_4F6C_DD1D;
    let read = |file: &[u8]| {
        let found = found_in(file, 320);
        for picture in &found.pictures {
            assert!(picture.offset + picture.length <= file.len() as u64);
        }
        if let Some(record) = &found.sensor {
            // May fail, but must not fall over.
            let _ = develop(&mut Cursor::new(file), record, &found.colour, 320);
        }
        notes_of(file);
    };
    for file in &files {
        // Cut short at every kind of place.
        for _ in 0..60 {
            let length = scrambled(&mut seed) as usize % file.len();
            read(&file[..length]);
        }
        // A few bytes changed, anywhere; and the tables, which are at
        // the start or the end, scribbled over.
        for round in 0..200 {
            let mut damaged = file.clone();
            for _ in 0..1 + round % 6 {
                let span = if round % 2 == 0 {
                    damaged.len()
                } else {
                    damaged.len().min(600)
                };
                let from_end = round % 4 == 1;
                let at = scrambled(&mut seed) as usize % span;
                let at = if from_end { damaged.len() - 1 - at } else { at };
                damaged[at] = scrambled(&mut seed) as u8;
            }
            read(&damaged);
        }
    }
}

#[test]
fn tables_that_lead_back_to_themselves_are_followed_once() {
    // The table after the first is the first again.
    let mut file = tiff_file(
        Shape::ORDINARY,
        &Table::of(vec![
            (0x0110, Value::Text("Round and round")),
            (0x014A, Value::Long(vec![8, 8, 8])),
        ]),
    );
    let first = u32::from_le_bytes(file[4..8].try_into().unwrap());
    let length = file.len();
    file[length - 4..].copy_from_slice(&first.to_le_bytes());

    assert!(found_in(&file, 320).pictures.is_empty());
    assert_eq!(notes_of(&file).model.as_deref(), Some("Round and round"));
}

#[test]
fn a_table_that_claims_a_huge_list_is_not_believed() {
    let mut file = tiff_file(
        Shape::ORDINARY,
        &Table::of(vec![
            (0x0111, Value::Long(vec![8, 8, 8])),
            (0x0117, Value::Long(vec![8, 8, 8])),
        ]),
    );
    // Both lists now say they have four thousand million numbers.
    let first = u32::from_le_bytes(file[4..8].try_into().unwrap()) as usize;
    for entry in 0..2 {
        let count = first + 2 + entry * 12 + 4;
        file[count..count + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    }

    assert!(found_in(&file, 320).pictures.is_empty());
}
