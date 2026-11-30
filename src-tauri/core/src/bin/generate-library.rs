//! Makes a pretend photo library for speed tests: thousands of small files
//! with realistic names, folders, and dates.
//!
//!     generate-library <new folder> [--files 50000] [--seed 1]
//!
//! One file in ten is a video. JPEG, PNG, TIFF and WebP files are real
//! pictures, small ones, drawn here: a hundred or so different scenes shared
//! out among the files. About one JPEG in 400 is damaged on purpose. The
//! other formats (HEIC, camera RAW, videos) hold placeholder bytes, which is
//! all the scan looks at.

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
/// (extension, how many in every 100 photos)
const PHOTO_EXTENSIONS: &[(&str, u64)] = &[
    ("jpg", 78),
    ("JPG", 4),
    ("heic", 8),
    ("png", 3),
    ("cr2", 2),
    ("nef", 1),
    ("arw", 1),
    ("dng", 1),
    ("tif", 1),
    ("webp", 1),
];
const VIDEO_EXTENSIONS: &[(&str, u64)] = &[("mp4", 60), ("mov", 30), ("avi", 5), ("mts", 5)];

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
    jpeg: Vec<Vec<u8>>,
    png: Vec<Vec<u8>>,
    tiff: Vec<Vec<u8>>,
    webp: Vec<Vec<u8>>,
}

impl Scenes {
    fn draw(seed: u64) -> Self {
        let mut random = Random(seed.wrapping_mul(0xA24B_AED4_963E_E407) | 1);
        let jpeg = (0..JPEG_SCENES)
            .map(|number| {
                let (width, height) = JPEG_SHAPES[number as usize % JPEG_SHAPES.len()];
                let picture = scene(width, height, &mut random, false);
                let mut bytes = Vec::new();
                JpegEncoder::new_with_quality(&mut bytes, 72)
                    .encode_image(&picture)
                    .expect("writing a JPEG to memory cannot fail");
                bytes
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
        Scenes {
            jpeg,
            png: others(ImageFormat::Png, 160, 120),
            tiff: others(ImageFormat::Tiff, 96, 64),
            webp: others(ImageFormat::WebP, 160, 120),
        }
    }

    /// The bytes for a file with this name, or `None` for a format that
    /// gets placeholder bytes.
    fn for_file(&self, name: &str, random: &mut Random) -> Option<&[u8]> {
        let extension = name.rsplit('.').next()?.to_ascii_lowercase();
        let scenes = match extension.as_str() {
            // A damaged photo now and then, as real libraries have.
            "jpg" if random.below(400) == 0 => return None,
            "jpg" => &self.jpeg,
            "png" => &self.png,
            "tif" => &self.tiff,
            "webp" => &self.webp,
            _ => return None,
        };
        Some(&scenes[random.below(scenes.len() as u64) as usize])
    }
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
        let mut file = File::create(plan.path.join(&name))?;
        file.write_all(scenes.for_file(&name, &mut random).unwrap_or(PLACEHOLDER))?;
        // Extra bytes after the end, so that sizes differ from file to file.
        file.write_all(&padding[..random.below(padding.len() as u64) as usize])?;
        file.set_modified(UNIX_EPOCH + Duration::from_secs(plan.starts_at + offset * 37))?;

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
