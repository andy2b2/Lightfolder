//! Makes a pretend photo library for speed tests: thousands of small files
//! with realistic names, folders, and dates.
//!
//!     generate-library <new folder> [--files 50000] [--seed 1]
//!
//! One file in ten is a video. JPEG files are real (tiny) pictures; the other
//! formats hold placeholder bytes, which is all the scan looks at.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

const TINY_JPEG: &[u8] = include_bytes!("../../assets/tiny.jpg");
const PLACEHOLDER: &[u8] = b"Lightfolder generated placeholder\n";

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
    let plans = plan_folders(&root, files, seed);
    let threads = thread::available_parallelism().map_or(4, |count| count.get());
    let chunk = plans.len().div_ceil(threads).max(1);
    let outcome: std::io::Result<()> = thread::scope(|scope| {
        let workers: Vec<_> = plans
            .chunks(chunk)
            .map(|plans| scope.spawn(move || plans.iter().try_for_each(|plan| fill(plan, seed))))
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

fn fill(plan: &FolderPlan, seed: u64) -> std::io::Result<()> {
    let mut random = Random((seed ^ (plan.number + 1).wrapping_mul(0xD6E8_FEB8_6659_FD93)) | 1);
    fs::create_dir_all(&plan.path)?;
    let padding = [0u8; 2048];

    for offset in 0..plan.files {
        // Every tenth file overall is a video.
        let is_video = (plan.first_file + offset) % 10 == 9;
        let name = if is_video {
            format!("MOV_{:04}.{}", offset + 1, random.pick(VIDEO_EXTENSIONS))
        } else {
            format!("IMG_{:04}.{}", offset + 1, random.pick(PHOTO_EXTENSIONS))
        };
        let mut file = File::create(plan.path.join(&name))?;
        let is_jpeg = name.to_ascii_lowercase().ends_with(".jpg");
        file.write_all(if is_jpeg { TINY_JPEG } else { PLACEHOLDER })?;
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
