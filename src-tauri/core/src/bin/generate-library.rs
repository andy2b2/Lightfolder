//! Makes a pretend photo library for speed tests: thousands of small files
//! with realistic names, folders, and dates.
//!
//!     generate-library <new folder> [--files 50000] [--seed 1]
//!
//! One file in ten is a video. JPEG, PNG, TIFF and WebP files are real
//! pictures, small ones, drawn here: a hundred or so different scenes shared
//! out among the files. About one JPEG in 400 is damaged on purpose. One
//! PNG in four is a moving picture (an animated PNG), for the grid to play.
//!
//! JPEGs, iPhone photos (HEIC) and camera RAW files carry the notes a
//! camera writes: the date taken, the camera and lens, the exposure, which
//! way up the camera was held, and for phone photos where they were taken.
//! A RAW file holds those notes and, as a camera's does, a JPEG of the
//! photo for showing; it holds no sensor data. The iPhone photos are six
//! small scenes made beforehand by another program (see
//! `assets/library/make-scenes.sh`), stored the ways phones and cameras
//! store them. A few files in a thousand are of the less common kinds:
//! AVIF, JPEG XL and Photoshop.
//!
//! MP4 and MOV videos carry a recording date, a length and a size, and are
//! real videos of the simplest kind: a dark opening picture, as many real
//! videos have, then one still scene for the rest of their length. The
//! pictures inside are small (320 by 180) whatever size the file says it
//! is, so making their thumbnails is much less work than for a real
//! video. AVI and MTS videos hold placeholder bytes only, and stand for
//! the videos no picture can be had from.

use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, Rgb, RgbImage};

const TINY_JPEG: &[u8] = include_bytes!("../../assets/tiny.jpg");
const PLACEHOLDER: &[u8] = b"Lightfolder generated placeholder\n";

/// The iPhone photos, each with the camera's note of which way up it was
/// held and the room left in it for the camera's notes.
const HEIC_SCENES: &[(&[u8], u16)] = &[
    (include_bytes!("../../assets/library/landscape.heic"), 1),
    (include_bytes!("../../assets/library/portrait.heic"), 6),
    (include_bytes!("../../assets/library/landscape.heic"), 1),
    (
        include_bytes!("../../assets/library/portrait-other.heic"),
        8,
    ),
    (include_bytes!("../../assets/library/camera.heic"), 1),
    (include_bytes!("../../assets/library/saved.heic"), 1),
    (include_bytes!("../../assets/library/saved-upright.heic"), 1),
];
/// The line of text that marks the room for the notes, 14 bytes into it,
/// and how much room there is.
const HEIC_NOTES_MARK: &[u8] = b"LIGHTFOLDER NOTES GO HERE";
const HEIC_NOTES_ROOM: usize = 1024;
/// One picture each of the less common kinds, made by other programs.
const AVIF_PICTURE: &[u8] = include_bytes!("../../assets/stills/picture.avif");
const JPEG_XL_PICTURE: &[u8] = include_bytes!("../../assets/stills/bare.jxl");
const PHOTOSHOP_PICTURE: &[u8] = include_bytes!("../../assets/stills/print.psd");

/// Width and height of the JPEG scenes, in turn: landscape, portrait,
/// squarer, square and wide, as a real library mixes them. The long side
/// is that of a thumbnail, so that the thumbnails the app makes of them
/// are as large as those of real photos and take as much memory to show.
const JPEG_SHAPES: &[(u32, u32)] = &[
    (320, 213),
    (320, 213),
    (213, 320),
    (320, 240),
    (320, 320),
    (320, 180),
];
const JPEG_SCENES: u32 = 96;
/// The formats that store every pixel get fewer and smaller scenes, to keep
/// the library light.
const OTHER_SCENES: u32 = 12;
/// Moving pictures among the PNG files (animated PNGs), so that the grid
/// has some to play: this many scenes beside the `OTHER_SCENES` still
/// ones, which makes one PNG file in four a moving one, about seven files
/// in a thousand.
const MOVING_SCENES: u32 = 4;
/// How many pictures each holds, and how long each is shown.
const MOVING_PICTURES: u32 = 6;
const MOVING_PICTURE_MS: u16 = 200;
/// The scenes the videos show, and the size of the pictures inside them.
const VIDEO_SCENES: u32 = 24;
const VIDEO_PICTURE: (u32, u32) = (320, 180);

const EVENTS: &[&str] = &[
    "Lisbon",
    "Birthday",
    "Skiing",
    "Summer holiday",
    "Christmas",
    "Wedding",
    "Garden",
    "School play",
    "Camping",
    "New Year",
    "Hiking",
    "Beach",
];
/// (extension, how many in every 1,000 photos)
const PHOTO_EXTENSIONS: &[(&str, u64)] = &[
    ("jpg", 776),
    ("JPG", 40),
    ("heic", 80),
    ("png", 30),
    ("cr2", 20),
    ("nef", 10),
    ("arw", 10),
    ("dng", 10),
    ("tif", 10),
    ("webp", 10),
    ("avif", 2),
    ("jxl", 1),
    ("psd", 1),
];
const VIDEO_EXTENSIONS: &[(&str, u64)] = &[("mp4", 60), ("mov", 30), ("avi", 5), ("mts", 5)];

/// The cameras the pretend photos were taken with, one to a folder.
struct Camera {
    make: &'static str,
    model: &'static str,
    lens: Option<&'static str>,
    /// The focal lengths its lens offers, in millimetres.
    focal_lengths: &'static [u32],
    /// Whether it notes where each photo was taken, as phones do.
    knows_where_it_is: bool,
}

const CAMERAS: &[Camera] = &[
    Camera {
        make: "Canon",
        model: "Canon EOS 5D Mark II",
        lens: Some("EF24-105mm f/4L IS USM"),
        focal_lengths: &[24, 35, 50, 70, 105],
        knows_where_it_is: false,
    },
    Camera {
        make: "Apple",
        model: "iPhone 12",
        lens: Some("iPhone 12 back dual wide camera 4.2mm f/1.6"),
        focal_lengths: &[4],
        knows_where_it_is: true,
    },
    Camera {
        make: "NIKON CORPORATION",
        model: "NIKON D750",
        lens: Some("24.0-70.0 mm f/2.8"),
        focal_lengths: &[24, 28, 35, 50, 70],
        knows_where_it_is: false,
    },
    Camera {
        make: "Canon",
        model: "Canon PowerShot S95",
        lens: None,
        focal_lengths: &[6, 10, 15, 22],
        knows_where_it_is: false,
    },
    Camera {
        make: "SONY",
        model: "ILCE-7M3",
        lens: Some("FE 24-70mm F2.8 GM"),
        focal_lengths: &[24, 35, 50, 70],
        knows_where_it_is: false,
    },
];
/// One over these is the exposure time in seconds.
const SHUTTER_SPEEDS: &[u32] = &[30, 60, 125, 250, 500, 1000, 2000];
/// Ten times the f-number.
const APERTURES: &[u32] = &[18, 28, 40, 56, 80, 110];
const ISOS: &[u16] = &[100, 200, 400, 800, 1600, 3200];
/// (latitude, longitude) in degrees of a few places phones took photos.
const PLACES: &[(f64, f64)] = &[
    (38.7223, -9.1393),
    (46.0207, 7.7491),
    (-33.8568, 151.2153),
    (40.7829, -73.9654),
    (64.1466, -21.9426),
];

struct FolderPlan {
    path: PathBuf,
    number: u64,
    first_file: u64,
    files: u64,
    /// Seconds since 1970 of the folder's first photo.
    starts_at: u64,
}

/// A small, repeatable random number generator (xorshift64*).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    fn pick<'a>(&mut self, choices: &[(&'a str, u64)]) -> &'a str {
        let total: u64 = choices.iter().map(|(_, weight)| weight).sum();
        let mut roll = self.below(total);
        for (choice, weight) in choices {
            if roll < *weight {
                return choice;
            }
            roll -= weight;
        }
        choices[0].0
    }
}

fn main() -> ExitCode {
    let mut root: Option<PathBuf> = None;
    let mut files: u64 = 50_000;
    let mut seed: u64 = 1;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut number = |name: &str| {
            arguments
                .next()
                .and_then(|value| value.replace(['_', ','], "").parse::<u64>().ok())
                .ok_or_else(|| format!("{name} needs a whole number after it"))
        };
        let parsed = match argument.as_str() {
            "--files" => number("--files").map(|value| files = value),
            "--seed" => number("--seed").map(|value| seed = value),
            _ if root.is_none() && !argument.starts_with("--") => {
                root = Some(PathBuf::from(argument));
                Ok(())
            }
            other => Err(format!("unexpected argument: {other}")),
        };
        if let Err(message) = parsed {
            return usage(&message);
        }
    }
    let Some(root) = root else {
        return usage("say which folder to create");
    };

    // Never write into a folder that already has something in it.
    let occupied = fs::read_dir(&root).is_ok_and(|mut entries| entries.next().is_some());
    if occupied || root.is_file() {
        eprintln!(
            "error: {} already exists and is not empty. Pick a new folder.",
            root.display()
        );
        return ExitCode::FAILURE;
    }

    let started = Instant::now();
    let scenes = Scenes::draw(seed);
    let scenes = &scenes;
    let plans = plan_folders(&root, files, seed);
    let threads = thread::available_parallelism().map_or(4, |count| count.get());
    let chunk = plans.len().div_ceil(threads).max(1);
    let outcome: std::io::Result<()> = thread::scope(|scope| {
        let workers: Vec<_> = plans
            .chunks(chunk)
            .map(|plans| {
                scope.spawn(move || plans.iter().try_for_each(|plan| fill(plan, seed, scenes)))
            })
            .collect();
        workers
            .into_iter()
            .try_for_each(|worker| worker.join().expect("a worker thread panicked"))
    });
    if let Err(error) = outcome {
        eprintln!("error: {error}");
        return ExitCode::FAILURE;
    }

    let videos = files / 10;
    println!(
        "Created {files} photos and videos ({} photos, {videos} videos) in {} folders under {} in {:.1} s",
        files - videos,
        plans.len(),
        root.display(),
        started.elapsed().as_secs_f64()
    );
    ExitCode::SUCCESS
}

fn usage(problem: &str) -> ExitCode {
    eprintln!("error: {problem}");
    eprintln!("usage: generate-library <new folder> [--files 50000] [--seed 1]");
    ExitCode::FAILURE
}

/// Spreads the files over folders of uneven size, about 200 files each,
/// across the years 2004 to 2026.
fn plan_folders(root: &Path, files: u64, seed: u64) -> Vec<FolderPlan> {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let folder_count = files.div_ceil(200).max(1);
    let weights: Vec<u64> = (0..folder_count).map(|_| 25 + random.below(150)).collect();
    let total_weight: u64 = weights.iter().sum();
    let mut sizes: Vec<u64> = weights
        .iter()
        .map(|weight| files * weight / total_weight)
        .collect();
    // Rounding down leaves a few files over; hand them out one per folder.
    let short = (files - sizes.iter().sum::<u64>()) as usize;
    for size in sizes.iter_mut().take(short) {
        *size += 1;
    }

    let mut first_file = 0;
    let mut plans = Vec::new();
    for (number, files) in sizes.into_iter().enumerate() {
        let number = number as u64;
        let year = 2004 + number * 23 / folder_count;
        let month = 1 + random.below(12);
        let event = EVENTS[random.below(EVENTS.len() as u64) as usize];
        let name = format!("{year}-{month:02} {event} {number}");
        // One folder in five sits a level deeper, as real libraries do.
        let path = if number % 5 == 4 {
            root.join(year.to_string()).join("Trips").join(name)
        } else {
            root.join(year.to_string()).join(name)
        };
        let starts_at = (year - 1970) * 31_557_600 + (month - 1) * 2_629_800 + random.below(86_400);
        plans.push(FolderPlan {
            path,
            number,
            first_file,
            files,
            starts_at,
        });
        first_file += files;
    }
    plans
}

/// The pictures the library's files are filled with.
struct Scenes {
    /// Each with the camera's note of which way up it was held: 1 for the
    /// usual way, 6 and 8 for on its side.
    jpeg: Vec<(Vec<u8>, u16)>,
    png: Vec<Vec<u8>>,
    tiff: Vec<Vec<u8>>,
    webp: Vec<Vec<u8>>,
    /// JPEGs of `VIDEO_PICTURE`'s size, for the videos to show.
    video: Vec<Vec<u8>>,
    /// The dark picture every video opens with, as a JPEG.
    video_opening: Vec<u8>,
}

impl Scenes {
    fn draw(seed: u64) -> Self {
        let mut random = Random(seed.wrapping_mul(0xA24B_AED4_963E_E407) | 1);
        let jpeg = (0..JPEG_SCENES)
            .map(|number| {
                let (width, height) = JPEG_SHAPES[number as usize % JPEG_SHAPES.len()];
                let picture = scene(width, height, &mut random, false);
                // A camera held on its side stores the picture lying down
                // and notes which way to turn it. Half of the upright
                // scenes are stored like that, turned one way or the other.
                let (picture, held) = match number % 12 {
                    2 => (image::imageops::rotate270(&picture), 6),
                    8 => (image::imageops::rotate90(&picture), 8),
                    _ => (picture, 1),
                };
                let mut bytes = Vec::new();
                JpegEncoder::new_with_quality(&mut bytes, 72)
                    .encode_image(&picture)
                    .expect("writing a JPEG to memory cannot fail");
                (bytes, held)
            })
            .collect();
        let mut others = |format: ImageFormat, width: u32, height: u32| -> Vec<Vec<u8>> {
            (0..OTHER_SCENES)
                .map(|number| {
                    let (width, height) = if number % 4 == 3 {
                        (height, width)
                    } else {
                        (width, height)
                    };
                    let mut bytes = Cursor::new(Vec::new());
                    scene(width, height, &mut random, true)
                        .write_to(&mut bytes, format)
                        .expect("writing a picture to memory cannot fail");
                    bytes.into_inner()
                })
                .collect()
        };
        let png = others(ImageFormat::Png, 160, 120);
        let tiff = others(ImageFormat::Tiff, 96, 64);
        let webp = others(ImageFormat::WebP, 160, 120);
        let as_jpeg = |picture: &RgbImage| -> Vec<u8> {
            let mut bytes = Vec::new();
            JpegEncoder::new_with_quality(&mut bytes, 72)
                .encode_image(picture)
                .expect("writing a JPEG to memory cannot fail");
            bytes
        };
        let (width, height) = VIDEO_PICTURE;
        let video = (0..VIDEO_SCENES)
            .map(|_| as_jpeg(&scene(width, height, &mut random, false)))
            .collect();
        let video_opening = as_jpeg(&RgbImage::from_pixel(width, height, Rgb([6, 6, 6])));
        // Drawn last, so that every other scene is what it was before
        // there were moving pictures.
        let mut png = png;
        png.extend((0..MOVING_SCENES).map(|_| moving_png(&scene(160, 120, &mut random, true))));
        Scenes {
            jpeg,
            png,
            tiff,
            webp,
            video,
            video_opening,
        }
    }

    /// The picture for a file with this name and which way up the camera
    /// was held, or `None` for a format that holds no picture.
    fn for_file(&self, name: &str, random: &mut Random) -> Option<(&[u8], u16)> {
        let extension = name.rsplit('.').next()?.to_ascii_lowercase();
        let pick = |scenes: &'_ [Vec<u8>], random: &mut Random| -> usize {
            random.below(scenes.len() as u64) as usize
        };
        match extension.as_str() {
            // A damaged photo now and then, as real libraries have.
            "jpg" if random.below(400) == 0 => None,
            "jpg" => {
                let (jpeg, held) = &self.jpeg[random.below(self.jpeg.len() as u64) as usize];
                Some((jpeg, *held))
            }
            "png" => Some((&self.png[pick(&self.png, random)], 1)),
            "tif" => Some((&self.tiff[pick(&self.tiff, random)], 1)),
            "webp" => Some((&self.webp[pick(&self.webp, random)], 1)),
            _ => None,
        }
    }
}

/// A moving picture as an animated PNG: the scene, with a pale ball going
/// across it.
fn moving_png(scene: &RgbImage) -> Vec<u8> {
    let (width, height) = scene.dimensions();
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .set_animated(MOVING_PICTURES, 0)
        .expect("a moving picture has pictures");
    encoder
        .set_frame_delay(MOVING_PICTURE_MS, 1000)
        .expect("setting a time cannot fail");
    let mut writer = encoder
        .write_header()
        .expect("writing a picture to memory cannot fail");
    let radius = (height / 6) as i64;
    for number in 0..MOVING_PICTURES {
        let mut picture = scene.clone();
        let middle = (
            i64::from(width) * (2 * i64::from(number) + 1) / (2 * i64::from(MOVING_PICTURES)),
            i64::from(height) / 3,
        );
        for (x, y, pixel) in picture.enumerate_pixels_mut() {
            let (across, down) = (i64::from(x) - middle.0, i64::from(y) - middle.1);
            if across * across + down * down <= radius * radius {
                *pixel = Rgb([250, 244, 214]);
            }
        }
        writer
            .write_image_data(picture.as_raw())
            .expect("writing a picture to memory cannot fail");
    }
    writer
        .finish()
        .expect("writing a picture to memory cannot fail");
    bytes
}

/// What a file with this name holds. `taken_at` is the moment it was taken
/// or recorded, in seconds since 1970.
fn contents(
    name: &str,
    scenes: &Scenes,
    camera: &Camera,
    place: (f64, f64),
    taken_at: u64,
    random: &mut Random,
) -> Vec<u8> {
    let extension = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let picture = scenes.for_file(name, random);
    match (extension.as_str(), picture) {
        ("jpg", Some((jpeg, held))) => {
            let notes = camera_notes(camera, place, taken_at, jpeg_size(jpeg), held, None, random);
            jpeg_with_notes(jpeg, &notes)
        }
        (_, Some((picture, _))) => picture.to_vec(),
        ("cr2" | "nef" | "arw" | "dng", None) => {
            // Camera RAW files are built the way the notes are: the notes,
            // which say where the JPEG the camera stored for showing is,
            // and then that JPEG. The size written down is the photo's,
            // 24 megapixels, not the JPEG's.
            let (jpeg, held) = &scenes.jpeg[random.below(scenes.jpeg.len() as u64) as usize];
            let (width, height) = jpeg_size(jpeg);
            let long = width.max(height).max(1);
            let size = (6000 * width / long, 6000 * height / long);
            let stored = Some(jpeg.len() as u32);
            let mut raw = camera_notes(camera, place, taken_at, size, *held, stored, random);
            raw.extend_from_slice(jpeg);
            raw.extend_from_slice(PLACEHOLDER);
            raw
        }
        ("heic", None) => {
            let (scene, held) = HEIC_SCENES[random.below(HEIC_SCENES.len() as u64) as usize];
            // The size written down is not looked at: the picture itself
            // says how large it is.
            let notes = camera_notes(camera, place, taken_at, (4032, 3024), held, None, random);
            let mut photo = scene.to_vec();
            let room = photo
                .windows(HEIC_NOTES_MARK.len())
                .position(|window| window == HEIC_NOTES_MARK)
                .expect("every iPhone scene has room for notes")
                - 14;
            assert!(notes.len() <= HEIC_NOTES_ROOM, "the notes are too long");
            photo[room..room + HEIC_NOTES_ROOM].fill(0);
            photo[room..room + notes.len()].copy_from_slice(&notes);
            photo
        }
        ("avif", None) => AVIF_PICTURE.to_vec(),
        ("jxl", None) => JPEG_XL_PICTURE.to_vec(),
        ("psd", None) => PHOTOSHOP_PICTURE.to_vec(),
        ("mp4" | "mov", None) => {
            let length_ms = 5_000 + random.below(175_000);
            let size = if random.below(4) == 0 {
                (3840, 2160)
            } else {
                (1920, 1080)
            };
            let quicktime = extension == "mov";
            let phone_notes = if quicktime && camera.knows_where_it_is {
                phone_video_notes(camera, place, taken_at)
            } else {
                Vec::new()
            };
            let shows = &scenes.video[random.below(scenes.video.len() as u64) as usize];
            video(
                quicktime,
                taken_at,
                length_ms,
                size,
                &phone_notes,
                [&scenes.video_opening, shows],
            )
        }
        _ => PLACEHOLDER.to_vec(),
    }
}

/// Width and height of a JPEG made by `Scenes::draw`.
fn jpeg_size(jpeg: &[u8]) -> (u32, u32) {
    image::ImageReader::new(Cursor::new(jpeg))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_dimensions().ok())
        .unwrap_or((0, 0))
}

/// A JPEG with the camera's notes put where cameras put them: straight
/// after the two bytes every JPEG starts with.
fn jpeg_with_notes(jpeg: &[u8], notes: &[u8]) -> Vec<u8> {
    let length = (2 + 6 + notes.len()) as u16;
    let mut file = Vec::with_capacity(jpeg.len() + notes.len() + 10);
    file.extend_from_slice(&jpeg[..2]);
    file.extend_from_slice(&[0xFF, 0xE1]);
    file.extend_from_slice(&length.to_be_bytes());
    file.extend_from_slice(b"Exif\0\0");
    file.extend_from_slice(notes);
    file.extend_from_slice(&jpeg[2..]);
    file
}

/// One value in a camera's notes.
enum Note {
    Text(String),
    Short(u16),
    Long(u32),
    /// Fractions, each a number over another.
    Fractions(Vec<(u32, u32)>),
}

impl Note {
    /// (the format's number for this kind of value, how many, the bytes)
    fn encoded(&self) -> (u16, u32, Vec<u8>) {
        match self {
            Note::Text(text) => {
                let mut bytes = text.as_bytes().to_vec();
                bytes.push(0);
                (2, bytes.len() as u32, bytes)
            }
            Note::Short(value) => (3, 1, value.to_le_bytes().to_vec()),
            Note::Long(value) => (4, 1, value.to_le_bytes().to_vec()),
            Note::Fractions(fractions) => (
                5,
                fractions.len() as u32,
                fractions
                    .iter()
                    .flat_map(|(over, under)| [over.to_le_bytes(), under.to_le_bytes()].concat())
                    .collect(),
            ),
        }
    }
}

/// How many bytes a list of notes takes up once written.
fn notes_length(notes: &[(u16, Note)]) -> u32 {
    let spilled: u32 = notes
        .iter()
        .map(|(_, note)| note.encoded().2.len() as u32)
        .filter(|length| *length > 4)
        .map(|length| length.next_multiple_of(2))
        .sum();
    2 + 12 * notes.len() as u32 + 4 + spilled
}

/// Writes one list of notes (an "IFD" in the EXIF format) that starts
/// `at` bytes into the block. `notes` must be in order of their numbers.
fn write_notes(block: &mut Vec<u8>, at: u32, notes: &[(u16, Note)]) {
    debug_assert_eq!(block.len() as u32, at);
    let mut spill_at = at + 2 + 12 * notes.len() as u32 + 4;
    let mut spilled = Vec::new();
    block.extend_from_slice(&(notes.len() as u16).to_le_bytes());
    for (number, note) in notes {
        let (kind, count, mut bytes) = note.encoded();
        block.extend_from_slice(&number.to_le_bytes());
        block.extend_from_slice(&kind.to_le_bytes());
        block.extend_from_slice(&count.to_le_bytes());
        if bytes.len() <= 4 {
            // Small values sit in the list itself.
            bytes.resize(4, 0);
            block.extend_from_slice(&bytes);
        } else {
            // Larger ones follow the list, which says where.
            block.extend_from_slice(&spill_at.to_le_bytes());
            bytes.resize(bytes.len().next_multiple_of(2), 0);
            spill_at += bytes.len() as u32;
            spilled.extend_from_slice(&bytes);
        }
    }
    block.extend_from_slice(&0u32.to_le_bytes());
    block.extend_from_slice(&spilled);
}

/// The notes a camera writes into a photo (EXIF), as the block of bytes
/// that goes inside a JPEG and that a camera RAW file starts with.
/// `stored_picture` is for a RAW file: how long the JPEG that follows the
/// notes is.
fn camera_notes(
    camera: &Camera,
    place: (f64, f64),
    taken_at: u64,
    (width, height): (u32, u32),
    held: u16,
    stored_picture: Option<u32>,
    random: &mut Random,
) -> Vec<u8> {
    let mut pick = |from: usize| random.below(from as u64) as usize;
    let shutter = SHUTTER_SPEEDS[pick(SHUTTER_SPEEDS.len())];
    let aperture = APERTURES[pick(APERTURES.len())];
    let iso = ISOS[pick(ISOS.len())];
    let focal_length = camera.focal_lengths[pick(camera.focal_lengths.len())];

    let mut settings = vec![
        (0x829A, Note::Fractions(vec![(1, shutter)])),
        (0x829D, Note::Fractions(vec![(aperture, 10)])),
        (0x8827, Note::Short(iso)),
        (0x9003, Note::Text(date_and_time(taken_at))),
        (0x920A, Note::Fractions(vec![(focal_length, 1)])),
        (0xA002, Note::Long(width)),
        (0xA003, Note::Long(height)),
    ];
    if let Some(lens) = camera.lens {
        settings.push((0xA434, Note::Text(lens.to_owned())));
    }
    let position = camera.knows_where_it_is.then(|| {
        // Within a few hundred metres of the place.
        let nudge = |random: &mut Random| random.below(600) as f64 / 100_000.0 - 0.003;
        let (latitude, longitude) = (place.0 + nudge(random), place.1 + nudge(random));
        vec![
            (1, Note::Text(if latitude < 0.0 { "S" } else { "N" }.into())),
            (2, Note::Fractions(degrees(latitude))),
            (
                3,
                Note::Text(if longitude < 0.0 { "W" } else { "E" }.into()),
            ),
            (4, Note::Fractions(degrees(longitude))),
        ]
    });

    let mut main = vec![
        (0x010F, Note::Text(camera.make.to_owned())),
        (0x0110, Note::Text(camera.model.to_owned())),
        (0x0112, Note::Short(held)),
    ];
    if stored_picture.is_some() {
        main.push((0x0201, Note::Long(0)));
        main.push((0x0202, Note::Long(0)));
    }
    main.push((0x8769, Note::Long(0)));
    if position.is_some() {
        main.push((0x8825, Note::Long(0)));
    }
    // The main list says where the other two start, and where the stored
    // picture is: straight after the notes.
    let settings_at = 8 + notes_length(&main);
    let position_at = settings_at + notes_length(&settings);
    let end = position_at + position.as_deref().map_or(0, notes_length);
    for (number, note) in &mut main {
        match (*number, stored_picture) {
            (0x0201, _) => *note = Note::Long(end),
            (0x0202, Some(length)) => *note = Note::Long(length),
            (0x8769, _) => *note = Note::Long(settings_at),
            (0x8825, _) => *note = Note::Long(position_at),
            _ => {}
        }
    }

    let mut block = Vec::with_capacity(512);
    block.extend_from_slice(b"II");
    block.extend_from_slice(&42u16.to_le_bytes());
    block.extend_from_slice(&8u32.to_le_bytes());
    write_notes(&mut block, 8, &main);
    write_notes(&mut block, settings_at, &settings);
    if let Some(position) = position {
        write_notes(&mut block, position_at, &position);
    }
    debug_assert_eq!(block.len() as u32, end);
    block
}

/// Degrees, minutes and seconds, as cameras write a position.
fn degrees(position: f64) -> Vec<(u32, u32)> {
    let position = position.abs();
    let whole = position.floor();
    let minutes = ((position - whole) * 60.0).floor();
    let seconds = (position - whole - minutes / 60.0) * 3600.0;
    vec![
        (whole as u32, 1),
        (minutes as u32, 1),
        ((seconds * 100.0).round() as u32, 100),
    ]
}

/// A moment written the way cameras write it: "2019:03:12 14:05:09".
fn date_and_time(seconds_since_1970: u64) -> String {
    let (year, month, day, hour, minute, second) = calendar(seconds_since_1970);
    format!("{year:04}:{month:02}:{day:02} {hour:02}:{minute:02}:{second:02}")
}

/// Year, month, day, hour, minute and second of a moment.
fn calendar(seconds_since_1970: u64) -> (u64, u64, u64, u64, u64, u64) {
    let days = seconds_since_1970 / 86_400;
    let in_day = seconds_since_1970 % 86_400;
    // Days to a date in the calendar, by Howard Hinnant's well-known sums.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (
        year,
        month,
        day,
        in_day / 3600,
        in_day / 60 % 60,
        in_day % 60,
    )
}

/// How far ahead of universal time the clocks were where the pretend
/// phone videos were recorded, in seconds.
const PHONE_CLOCK_AHEAD: u64 = 2 * 3600;

/// The notes an iPhone adds to its videos: what the clock showed where the
/// video was recorded, the phone, and the place.
fn phone_video_notes(camera: &Camera, place: (f64, f64), recorded_at: u64) -> Vec<u8> {
    let (year, month, day, hour, minute, second) = calendar(recorded_at + PHONE_CLOCK_AHEAD);
    let notes = [
        (
            "com.apple.quicktime.creationdate",
            format!(
                "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}+{:02}00",
                PHONE_CLOCK_AHEAD / 3600
            ),
        ),
        ("com.apple.quicktime.make", camera.make.to_owned()),
        ("com.apple.quicktime.model", camera.model.to_owned()),
        (
            "com.apple.quicktime.location.ISO6709",
            format!("{:+08.4}{:+09.4}+010.000/", place.0, place.1),
        ),
    ];

    let mut handler = vec![0u8; 8];
    handler.extend_from_slice(b"mdta");
    handler.extend_from_slice(&[0; 14]);
    let mut names = vec![0u8; 4];
    names.extend_from_slice(&(notes.len() as u32).to_be_bytes());
    let mut values = Vec::new();
    for (number, (name, value)) in notes.iter().enumerate() {
        names.extend_from_slice(&(name.len() as u32 + 8).to_be_bytes());
        names.extend_from_slice(b"mdta");
        names.extend_from_slice(name.as_bytes());

        values.extend_from_slice(&(value.len() as u32 + 24).to_be_bytes());
        values.extend_from_slice(&(number as u32 + 1).to_be_bytes());
        values.extend_from_slice(&(value.len() as u32 + 16).to_be_bytes());
        values.extend_from_slice(b"data");
        // 1 means text.
        values.extend_from_slice(&1u32.to_be_bytes());
        values.extend_from_slice(&[0; 4]);
        values.extend_from_slice(value.as_bytes());
    }
    section(
        b"meta",
        &[
            section(b"hdlr", &handler),
            section(b"keys", &names),
            section(b"ilst", &values),
        ]
        .concat(),
    )
}

/// One named section of a video file, with its length in front.
fn section(name: &[u8; 4], contents: &[u8]) -> Vec<u8> {
    let mut section = Vec::with_capacity(contents.len() + 8);
    section.extend_from_slice(&(contents.len() as u32 + 8).to_be_bytes());
    section.extend_from_slice(name);
    section.extend_from_slice(contents);
    section
}

/// An MP4 or MOV video: when it was recorded, how long it lasts and how
/// large it says its picture is, then two pictures to show. The first is
/// shown for the first twentieth of the video's length and the second for
/// the rest. Each is a JPEG, which is the simplest kind of video there is
/// (cameras called it "Motion JPEG"). `more` is added to the notes.
fn video(
    quicktime: bool,
    recorded_at: u64,
    length_ms: u64,
    (width, height): (u32, u32),
    more: &[u8],
    pictures: [&[u8]; 2],
) -> Vec<u8> {
    // Videos count seconds from the start of 1904.
    let recorded = (recorded_at + 2_082_844_800) as u32;
    let length = length_ms as u32;
    let opening = (length / 20).max(1);
    let unturned: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];
    let unturned: Vec<u8> = unturned
        .iter()
        .flat_map(|part| part.to_be_bytes())
        .collect();
    let numbers = |numbers: &[u32]| -> Vec<u8> {
        numbers
            .iter()
            .flat_map(|number| number.to_be_bytes())
            .collect()
    };

    let mut movie = vec![0u8; 4];
    movie.extend_from_slice(&recorded.to_be_bytes());
    movie.extend_from_slice(&recorded.to_be_bytes());
    // Time is counted in thousandths of a second.
    movie.extend_from_slice(&1000u32.to_be_bytes());
    movie.extend_from_slice(&length.to_be_bytes());
    movie.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    movie.extend_from_slice(&0x0100u16.to_be_bytes());
    movie.extend_from_slice(&[0; 10]);
    movie.extend_from_slice(&unturned);
    movie.extend_from_slice(&[0; 24]);
    movie.extend_from_slice(&2u32.to_be_bytes());

    let mut track = vec![0, 0, 0, 3];
    track.extend_from_slice(&recorded.to_be_bytes());
    track.extend_from_slice(&recorded.to_be_bytes());
    track.extend_from_slice(&1u32.to_be_bytes());
    track.extend_from_slice(&[0; 4]);
    track.extend_from_slice(&length.to_be_bytes());
    track.extend_from_slice(&[0; 16]);
    track.extend_from_slice(&unturned);
    track.extend_from_slice(&(width << 16).to_be_bytes());
    track.extend_from_slice(&(height << 16).to_be_bytes());

    let mut media = vec![0u8; 4];
    media.extend_from_slice(&recorded.to_be_bytes());
    media.extend_from_slice(&recorded.to_be_bytes());
    media.extend_from_slice(&1000u32.to_be_bytes());
    media.extend_from_slice(&length.to_be_bytes());
    media.extend_from_slice(&[0x55, 0xC4, 0, 0]);
    let mut handler = vec![0u8; 8];
    handler.extend_from_slice(b"vide");
    handler.extend_from_slice(&[0; 12]);
    handler.extend_from_slice(b"Video\0");

    // What kind of pictures the video holds: JPEGs of this size.
    let mut kind_of_picture = vec![0u8; 6];
    kind_of_picture.extend_from_slice(&1u16.to_be_bytes());
    kind_of_picture.extend_from_slice(&[0; 16]);
    kind_of_picture.extend_from_slice(&(VIDEO_PICTURE.0 as u16).to_be_bytes());
    kind_of_picture.extend_from_slice(&(VIDEO_PICTURE.1 as u16).to_be_bytes());
    // 72 dots to the inch, each way.
    kind_of_picture.extend_from_slice(&0x0048_0000u32.to_be_bytes());
    kind_of_picture.extend_from_slice(&0x0048_0000u32.to_be_bytes());
    kind_of_picture.extend_from_slice(&[0; 4]);
    kind_of_picture.extend_from_slice(&1u16.to_be_bytes());
    kind_of_picture.extend_from_slice(&[0; 32]);
    kind_of_picture.extend_from_slice(&24u16.to_be_bytes());
    kind_of_picture.extend_from_slice(&0xFFFFu16.to_be_bytes());
    let kinds = [numbers(&[0, 1]), section(b"jpeg", &kind_of_picture)].concat();

    let kind: &[u8] = if quicktime {
        b"qt  \0\0\0\0qt  "
    } else {
        b"isom\0\0\x02\0isomiso2mp41"
    };
    let opens_with = section(b"ftyp", kind);
    // The notes say where in the file the pictures start, which depends on
    // how long the notes are. Their length does not depend on that number.
    let notes = |pictures_at: u32| -> Vec<u8> {
        let table = [
            section(b"stsd", &kinds),
            // How long each picture is shown.
            section(b"stts", &numbers(&[0, 2, 1, opening, 1, length - opening])),
            // Both pictures are in one run.
            section(b"stsc", &numbers(&[0, 1, 1, 2, 1])),
            section(
                b"stsz",
                &numbers(&[0, 0, 2, pictures[0].len() as u32, pictures[1].len() as u32]),
            ),
            section(b"stco", &numbers(&[0, 1, pictures_at])),
        ]
        .concat();
        let about_the_pictures = [
            section(b"vmhd", &[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]),
            // The pictures are in this same file.
            section(
                b"dinf",
                &section(
                    b"dref",
                    &[numbers(&[0, 1]), section(b"url ", &[0, 0, 0, 1])].concat(),
                ),
            ),
            section(b"stbl", &table),
        ]
        .concat();
        section(
            b"moov",
            &[
                section(b"mvhd", &movie),
                section(
                    b"trak",
                    &[
                        section(b"tkhd", &track),
                        section(
                            b"mdia",
                            &[
                                section(b"mdhd", &media),
                                section(b"hdlr", &handler),
                                section(b"minf", &about_the_pictures),
                            ]
                            .concat(),
                        ),
                    ]
                    .concat(),
                ),
                more.to_vec(),
            ]
            .concat(),
        )
    };
    let pictures_at = (opens_with.len() + notes(0).len() + 8) as u32;

    let mut file = opens_with;
    file.extend(notes(pictures_at));
    file.extend(section(b"mdat", &pictures.concat()));
    file
}

/// A simple landscape: sky, a sun, and two lines of hills, in colours
/// picked at random. `flat` leaves out the soft shading, which the formats
/// that store every pixel would need many more bytes for.
fn scene(width: u32, height: u32, random: &mut Random, flat: bool) -> RgbImage {
    let mut unit = || random.below(1000) as f32 / 1000.0;
    let hue = unit() * 360.0;
    let sky_top = colour(hue, 0.55, 0.35 + unit() * 0.3);
    let sky_low = colour(hue + 25.0 + unit() * 50.0, 0.6, 0.72);
    let far = colour(hue + 150.0 + unit() * 60.0, 0.35, 0.42);
    let near = colour(hue + 200.0 + unit() * 80.0, 0.5, 0.25);
    let sun = colour(hue + 180.0, 0.9, 0.82);
    let (sun_x, sun_y, sun_size) = (
        0.15 + unit() * 0.7,
        0.15 + unit() * 0.3,
        0.06 + unit() * 0.08,
    );
    let horizon = 0.45 + unit() * 0.25;
    let (wave, shift) = (2.0 + unit() * 5.0, unit() * 6.0);
    let shorter = width.min(height) as f32;

    RgbImage::from_fn(width, height, |x, y| {
        let (fx, fy) = (x as f32 / width as f32, y as f32 / height as f32);
        let far_edge = horizon + 0.07 * (fx * wave + shift).sin();
        let near_edge = horizon + 0.18 + 0.05 * (fx * wave * 1.7 - shift).sin();
        let from_sun = ((x as f32 - sun_x * width as f32).powi(2)
            + (y as f32 - sun_y * height as f32).powi(2))
        .sqrt()
            / shorter;
        if fy > near_edge {
            near
        } else if fy > far_edge {
            far
        } else if from_sun < sun_size {
            sun
        } else if flat {
            // Three bands of sky.
            mix(sky_top, sky_low, (fy / horizon * 3.0).floor() / 3.0)
        } else {
            mix(sky_top, sky_low, (fy / far_edge).clamp(0.0, 1.0))
        }
    })
}

fn mix(from: Rgb<u8>, to: Rgb<u8>, amount: f32) -> Rgb<u8> {
    let channel = |index: usize| {
        (from.0[index] as f32 + (to.0[index] as f32 - from.0[index] as f32) * amount) as u8
    };
    Rgb([channel(0), channel(1), channel(2)])
}

/// A colour from its place on the colour wheel (0 to 360), how strong it is
/// and how light it is (both 0 to 1).
fn colour(hue: f32, strength: f32, lightness: f32) -> Rgb<u8> {
    let spread = strength * lightness.min(1.0 - lightness);
    let channel = |step: f32| {
        let turn = (step + hue / 30.0) % 12.0;
        let level = lightness - spread * (turn - 3.0).min(9.0 - turn).clamp(-1.0, 1.0);
        (level * 255.0).round() as u8
    };
    Rgb([channel(0.0), channel(8.0), channel(4.0)])
}

fn fill(plan: &FolderPlan, seed: u64, scenes: &Scenes) -> std::io::Result<()> {
    let mut random = Random((seed ^ (plan.number + 1).wrapping_mul(0xD6E8_FEB8_6659_FD93)) | 1);
    fs::create_dir_all(&plan.path)?;
    let padding = [0u8; 1024];
    let camera = &CAMERAS[plan.number as usize % CAMERAS.len()];
    let place = PLACES[(plan.number / CAMERAS.len() as u64) as usize % PLACES.len()];

    for offset in 0..plan.files {
        // Every tenth file overall is a video.
        let is_video = (plan.first_file + offset) % 10 == 9;
        let name = if is_video {
            format!("MOV_{:04}.{}", offset + 1, random.pick(VIDEO_EXTENSIONS))
        } else if offset == 0 {
            // Each folder starts with a JPEG, so that the top of "All
            // photos" in name order is a screenful of thumbnails.
            "IMG_0001.jpg".to_owned()
        } else {
            format!("IMG_{:04}.{}", offset + 1, random.pick(PHOTO_EXTENSIONS))
        };
        let taken_at = plan.starts_at + offset * 37;
        let mut file = File::create(plan.path.join(&name))?;
        file.write_all(&contents(
            &name,
            scenes,
            camera,
            place,
            taken_at,
            &mut random,
        ))?;
        // Extra bytes after the end, so that sizes differ from file to file.
        file.write_all(&padding[..random.below(padding.len() as u64) as usize])?;
        file.set_modified(UNIX_EPOCH + Duration::from_secs(taken_at))?;

        // A few companion files, which the scan must not count.
        if offset.is_multiple_of(50) && !is_video {
            let companion = Path::new(&name).with_extension("xmp");
            fs::write(plan.path.join(companion), PLACEHOLDER)?;
        }
    }

    // Other things real folders contain that are not photos or videos.
    if plan.number.is_multiple_of(10) {
        fs::write(plan.path.join("notes.txt"), PLACEHOLDER)?;
    }
    if plan.number.is_multiple_of(15) {
        fs::write(plan.path.join(".DS_Store"), PLACEHOLDER)?;
        fs::write(plan.path.join("._IMG_0001.jpg"), PLACEHOLDER)?;
    }
    if plan.number.is_multiple_of(20) {
        fs::write(plan.path.join("Thumbs.db"), PLACEHOLDER)?;
    }
    if plan.number.is_multiple_of(25) {
        let hidden = plan.path.join(".thumbnails");
        fs::create_dir_all(&hidden)?;
        fs::write(hidden.join("cached.jpg"), TINY_JPEG)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lightfolder_core::metadata::{DateSource, FileDetails, Reader, Zone};

    /// 12 March 2019, 14:05:09.
    const MOMENT: u64 = 1_552_399_509;

    /// The scenes, drawn once for all the tests: drawing them takes a
    /// while.
    fn scenes() -> &'static Scenes {
        static SCENES: std::sync::OnceLock<Scenes> = std::sync::OnceLock::new();
        SCENES.get_or_init(|| Scenes::draw(1))
    }

    fn details_of(name: &str, camera: &Camera) -> FileDetails {
        let mut random = Random(3);
        let bytes = contents(name, scenes(), camera, PLACES[0], MOMENT, &mut random);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(name);
        fs::write(&path, bytes).unwrap();
        let zone = Zone::Fixed(chrono::FixedOffset::east_opt(3600).unwrap());
        Reader::default()
            .read(&File::open(path).unwrap(), name, zone)
            .unwrap()
    }

    #[test]
    fn dates_are_written_the_way_cameras_write_them() {
        assert_eq!(date_and_time(MOMENT), "2019:03:12 14:05:09");
        assert_eq!(date_and_time(0), "1970:01:01 00:00:00");
        assert_eq!(date_and_time(951_782_400), "2000:02:29 00:00:00");
        assert_eq!(date_and_time(1_798_761_599), "2026:12:31 23:59:59");
    }

    #[test]
    fn a_generated_jpeg_holds_what_a_camera_writes() {
        let details = details_of("IMG_0002.jpg", &CAMERAS[0]);

        assert_eq!(
            details.date,
            Some((MOMENT as i64 * 1000, DateSource::Taken))
        );
        assert_eq!(details.camera_make.as_deref(), Some("Canon"));
        assert_eq!(
            details.camera_model.as_deref(),
            Some("Canon EOS 5D Mark II")
        );
        assert_eq!(details.lens.as_deref(), Some("EF24-105mm f/4L IS USM"));
        assert!(
            details
                .exposure_s
                .is_some_and(|time| time > 0.0 && time < 0.1)
        );
        assert!(
            details
                .f_number
                .is_some_and(|number| (1.8..=11.0).contains(&number))
        );
        assert!(details.iso.is_some_and(|iso| (100..=3200).contains(&iso)));
        assert!(
            details
                .focal_length_mm
                .is_some_and(|length| (24.0..=105.0).contains(&length))
        );
        assert!(matches!(details.orientation, Some(1 | 6 | 8)));
        // A photo taken with the camera on its side is stored lying down.
        let (width, height) = (details.width.unwrap(), details.height.unwrap());
        let stored_as = if details.orientation == Some(1) {
            (width, height)
        } else {
            (height, width)
        };
        assert!(JPEG_SHAPES.contains(&stored_as), "{width} x {height}");
        assert_eq!((details.latitude, details.longitude), (None, None));
    }

    #[test]
    fn a_generated_phone_photo_says_where_it_was_taken() {
        let details = details_of("IMG_0002.jpg", &CAMERAS[1]);

        let (latitude, longitude) = (details.latitude.unwrap(), details.longitude.unwrap());
        assert!((latitude - PLACES[0].0).abs() < 0.01, "{latitude}");
        assert!((longitude - PLACES[0].1).abs() < 0.01, "{longitude}");
        assert_eq!(details.camera_model.as_deref(), Some("iPhone 12"));
    }

    /// The thumbnail the app makes of a generated file, as the picture
    /// it is, and what the camera wrote in the file. `None` where this
    /// computer has no helper program and the file needs one.
    fn thumbnail_of(name: &str, random: u64) -> Option<(image::RgbImage, FileDetails)> {
        use lightfolder_core::thumbs::picture::{LargePictures, MakeError, make_thumbnail};
        use lightfolder_core::thumbs::video::{VideoHelper, development_helper};

        let mut random = Random(random);
        let mut bytes = contents(name, scenes(), &CAMERAS[1], PLACES[0], MOMENT, &mut random);
        // As `fill` does, a few bytes of nothing after the end.
        bytes.extend_from_slice(&[0; 5]);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(name);
        fs::write(&path, bytes).unwrap();
        let zone = Zone::Fixed(chrono::FixedOffset::east_opt(3600).unwrap());
        let details = Reader::default()
            .read(&File::open(&path).unwrap(), name, zone)
            .unwrap();
        let helper = development_helper().map(VideoHelper::new);
        let made = make_thumbnail(
            File::open(&path).unwrap(),
            name,
            helper.as_ref(),
            &LargePictures::default(),
        );
        match made {
            Ok(jpeg) => Some((image::load_from_memory(&jpeg).unwrap().to_rgb8(), details)),
            Err(MakeError::NoHelper) => None,
            Err(error) => panic!("{name}: {error:?}"),
        }
    }

    /// Whether the top of a picture is lighter than its foot, as the sky
    /// is over the ground in every scene drawn upright.
    fn sky_is_on_top(picture: &image::RgbImage) -> bool {
        let light = |rows: std::ops::Range<u32>| -> u64 {
            rows.flat_map(|y| (0..picture.width()).map(move |x| (x, y)))
                .map(|(x, y)| {
                    picture
                        .get_pixel(x, y)
                        .0
                        .iter()
                        .map(|part| *part as u64)
                        .sum::<u64>()
                })
                .sum()
        };
        let band = picture.height() / 5;
        light(0..band) > light(picture.height() - band..picture.height()) * 2
    }

    #[test]
    fn a_generated_raw_file_holds_the_camera_notes_and_a_picture_to_show() {
        let details = details_of("IMG_0002.nef", &CAMERAS[2]);

        assert_eq!(
            details.date,
            Some((MOMENT as i64 * 1000, DateSource::Taken))
        );
        assert_eq!(details.camera_model.as_deref(), Some("NIKON D750"));
        assert_eq!(details.lens.as_deref(), Some("24.0-70.0 mm f/2.8"));
        // The size is the photo's, 24 megapixels or so, not that of the
        // small picture stored for showing.
        let (width, height) = (details.width.unwrap(), details.height.unwrap());
        assert_eq!(width.max(height), 6000);
        assert!(width.min(height) >= 3375);

        // Every kind of RAW file, with the camera held each way.
        for (number, name) in ["a.cr2", "a.nef", "a.arw", "a.dng"].iter().enumerate() {
            let mut ways = std::collections::BTreeSet::new();
            for random in 1..60 {
                let (thumbnail, details) =
                    thumbnail_of(name, random * 7 + number as u64).expect("no helper is needed");
                let (width, height) = thumbnail.dimensions();
                assert_eq!(width.max(height), 320, "{name}");
                // Shown the right way up, whichever way it is stored.
                let on_its_side = matches!(details.orientation, Some(6 | 8));
                let stored = (details.width.unwrap(), details.height.unwrap());
                assert_eq!(
                    width > height,
                    (stored.0 > stored.1) != on_its_side,
                    "{name}: {stored:?} held {:?}",
                    details.orientation
                );
                ways.extend(details.orientation);
            }
            assert_eq!(ways.into_iter().collect::<Vec<_>>(), [1, 6, 8], "{name}");
        }
    }

    #[test]
    fn a_generated_iphone_photo_holds_the_camera_notes_and_a_real_picture() {
        let mut shapes = std::collections::BTreeSet::new();
        for random in 1..40 {
            let Some((thumbnail, details)) = thumbnail_of("IMG_0002.heic", random) else {
                return;
            };
            assert_eq!(
                details.date,
                Some((MOMENT as i64 * 1000, DateSource::Taken))
            );
            assert_eq!(details.camera_model.as_deref(), Some("iPhone 12"));
            let (latitude, longitude) = (details.latitude.unwrap(), details.longitude.unwrap());
            assert!((latitude - PLACES[0].0).abs() < 0.01, "{latitude}");
            assert!((longitude - PLACES[0].1).abs() < 0.01, "{longitude}");

            // Every scene comes out upright, whichever way it is stored.
            assert!(sky_is_on_top(&thumbnail), "{:?}", details.orientation);
            let stored = (details.width.unwrap(), details.height.unwrap());
            let on_its_side = matches!(details.orientation, Some(6 | 8));
            let (width, height) = thumbnail.dimensions();
            assert_eq!(width > height, (stored.0 > stored.1) != on_its_side);
            shapes.insert((stored, details.orientation));
        }
        // All six scenes turn up.
        assert_eq!(shapes.len(), 6, "{shapes:?}");
    }

    #[test]
    fn generated_files_of_the_less_common_kinds_are_real_pictures() {
        for (name, size) in [
            ("IMG_0002.avif", (320, 240)),
            ("IMG_0002.jxl", (320, 240)),
            ("IMG_0002.psd", (64, 48)),
        ] {
            let Some((thumbnail, details)) = thumbnail_of(name, 3) else {
                continue;
            };
            assert_eq!(thumbnail.dimensions(), size, "{name}");
            assert!(details.width.is_some(), "{name}");
        }
    }

    #[test]
    fn generated_videos_hold_a_recording_date_a_length_and_a_size() {
        for name in ["MOV_0010.mp4", "MOV_0010.mov"] {
            let details = details_of(name, &CAMERAS[0]);

            // Videos give the moment in universal time; the zone the test
            // reads them in is an hour ahead.
            assert_eq!(
                details.date,
                Some(((MOMENT as i64 + 3600) * 1000, DateSource::Recorded)),
                "{name}"
            );
            assert!(
                details
                    .duration_ms
                    .is_some_and(|length| (5_000..180_000).contains(&length))
            );
            assert!(matches!(
                (details.width, details.height),
                (Some(1920), Some(1080)) | (Some(3840), Some(2160))
            ));
        }
    }

    // The opening picture is dark. A thumbnail taken from the very start
    // would be black, which is what taking it a tenth of the way in avoids.
    #[test]
    fn a_generated_video_can_be_opened_and_shows_its_scene_after_a_dark_opening() {
        use lightfolder_core::thumbs::video::{VideoHelper, development_helper};

        let Some(helper) = development_helper().map(VideoHelper::new) else {
            return;
        };
        let scenes = scenes();
        for name in ["MOV_0010.mp4", "MOV_0010.mov"] {
            let mut random = Random(3);
            let mut bytes = contents(name, scenes, &CAMERAS[1], PLACES[0], MOMENT, &mut random);
            // As `fill` does, a few bytes of nothing after the end.
            bytes.extend_from_slice(&[0; 5]);
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join(name);
            fs::write(&path, bytes).unwrap();
            let brightness = |jpeg: &[u8]| -> u64 {
                let picture = image::load_from_memory(jpeg).unwrap().to_luma8();
                assert_eq!(picture.dimensions(), VIDEO_PICTURE, "{name}");
                picture.pixels().map(|pixel| pixel.0[0] as u64).sum::<u64>()
                    / (picture.width() * picture.height()) as u64
            };

            // Not knowing the length, the helper finds it out.
            let found = helper.thumbnail(File::open(&path).unwrap(), None).unwrap();
            let length = found.length_ms.expect("the helper reads the length");
            assert!((5_000..180_000).contains(&length), "{name}: {length}");
            assert!(brightness(&found.jpeg) > 40, "{name}");

            // Knowing it, the picture comes from a tenth of the way in.
            let known = helper
                .thumbnail(File::open(&path).unwrap(), Some(length))
                .unwrap();
            assert!(brightness(&known.jpeg) > 40, "{name}");
            // From the very start it would have been the dark opening.
            assert!(brightness(&scenes.video_opening) < 10);
        }
    }

    #[test]
    fn a_generated_phone_video_says_what_the_clock_showed_where_it_was_recorded() {
        let details = details_of("MOV_0010.mov", &CAMERAS[1]);

        // Two hours ahead of universal time, whatever zone it is read in.
        assert_eq!(
            details.date,
            Some(((MOMENT as i64 + 7200) * 1000, DateSource::Recorded))
        );
        assert_eq!(details.camera_make.as_deref(), Some("Apple"));
        assert_eq!(details.camera_model.as_deref(), Some("iPhone 12"));
        let (latitude, longitude) = (details.latitude.unwrap(), details.longitude.unwrap());
        assert!((latitude - PLACES[0].0).abs() < 0.001, "{latitude}");
        assert!((longitude - PLACES[0].1).abs() < 0.001, "{longitude}");
    }

    #[test]
    fn other_generated_files_hold_no_details() {
        for name in ["MOV_0010.avi", "IMG_0002.png", "IMG_0002.psd"] {
            let details = details_of(name, &CAMERAS[0]);
            assert_eq!(details.date, None, "{name}");
            assert_eq!(details.camera_model, None, "{name}");
        }
    }
}
