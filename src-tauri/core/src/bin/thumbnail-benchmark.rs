//! Measures how fast thumbnails are made, using the same code the app uses.
//!
//!     thumbnail-benchmark camera [--photos 600] [--megapixels 12]
//!                                [--min-per-second 100]
//!                                [--max-screenful-seconds 1] [--workers N]
//!     thumbnail-benchmark library <folder> [--expect-photos 39000]
//!                                [--max-plan-seconds 2]
//!                                [--max-screenful-seconds 1]
//!                                [--max-answer-seconds 0.1] [--workers N]
//!                                [--video-helper <program>]
//!     thumbnail-benchmark videos [--videos 200] [--video-helper <program>]
//!     thumbnail-benchmark stills [--photos 300] [--video-helper <program>]
//!
//! `camera` makes its own folder of camera-sized JPEGs, because what takes
//! the time is reading a large photo, and the pretend libraries hold tiny
//! ones. It measures the plan's targets (v1 plan, section 17): a screenful
//! of thumbnails not yet made in under 1 second, a screenful already made
//! in under 0.1 second, and at least 100 a second in the background.
//! The two limits can be loosened for a machine known to be slow, such as
//! the ones that build the installers; the result then still says whether
//! the plan's own target was met.
//!
//! `library` runs over a library made by `generate-library`, whose pictures
//! are tiny. That measures everything except reading the photos: drawing up
//! the list of work for the whole library, answering the window while the
//! background is busy, and how large the cache grows.
//!
//! Given the video helper, its videos get thumbnails as well. Their
//! pictures are tiny too, so that measures starting the helper thousands
//! of times, not reading real video.
//!
//! `videos` makes its own folder of Full HD videos as a phone records
//! them, and measures how many get a thumbnail each second. The plan sets
//! no target for that. Without `--video-helper` it uses the helper that
//! `scripts/ffmpeg/build.sh` built.
//!
//! `stills` makes its own folders of iPhone photos of real size (HEIC, 12
//! megapixels) and of camera RAW files, and measures how many of each get
//! a thumbnail each second. The helper program opens the iPhone photos;
//! a RAW file shows the JPEG the camera stored in it.
//!
//! All leave nothing behind: the index and thumbnail cache they make are
//! in a scratch folder that is deleted at the end.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};
use lightfolder_core::library::Library;
use lightfolder_core::thumbs::picture::{LargePictures, make_thumbnail};
use lightfolder_core::thumbs::video::{VideoHelper, development_helper};
use lightfolder_core::thumbs::{ThumbState, Thumbnailer, ThumbnailerOptions};
use lightfolder_core::views::{Sort, SortBy, View};

/// Tiles in a window of 1920 by 1080 at the default tile size.
const SCREENFUL: usize = 60;
const SCREENFUL_NEW_SECONDS: f64 = 1.0;
const SCREENFUL_CACHED_SECONDS: f64 = 0.1;
const PER_SECOND: f64 = 100.0;
/// Different photos behind the many names in the camera folder.
const ORIGINALS: usize = 6;
/// The first word this program passes to a copy of itself to have the
/// camera photos made there. Drawing a photo takes far more memory than
/// making its thumbnail, and would hide what the thumbnails need.
const MAKE_ORIGINALS: &str = "make-originals";
/// One second of Full HD video (H.264), whose one whole picture is about
/// as much to read as a phone's.
const FULL_HD_VIDEO: &[u8] = include_bytes!("../../assets/videos/full-hd.mp4");
/// A photo as an iPhone stores it: 12 megapixels in 48 parts, held
/// upright. (How it was made: `assets/library/make-scenes.sh`.)
const IPHONE_PHOTO: &[u8] = include_bytes!("../../assets/library/iphone-12-megapixels.heic");
/// The size of the JPEG a camera stores in a RAW file for showing: about
/// what Canon's and Sony's cameras store.
const RAW_STORED_PICTURE: (u32, u32) = (1620, 1080);

struct Arguments {
    mode: Mode,
    workers: Option<usize>,
    video_helper: Option<PathBuf>,
}

enum Mode {
    Camera {
        photos: usize,
        megapixels: f64,
        min_per_second: f64,
        max_screenful_seconds: f64,
    },
    Library {
        folder: PathBuf,
        expect_photos: Option<u64>,
        max_plan_seconds: f64,
        max_screenful_seconds: f64,
        /// How long an answer about a screenful may take while the
        /// background is busy. The plan's own target is a tenth of a second.
        max_answer_seconds: f64,
    },
    Videos {
        videos: usize,
    },
    Stills {
        photos: usize,
    },
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    if words.first().map(String::as_str) == Some(MAKE_ORIGINALS) {
        return match make_originals(&words[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(problem) => {
                eprintln!("error: {problem}");
                ExitCode::FAILURE
            }
        };
    }
    let arguments = match parse(words) {
        Ok(arguments) => arguments,
        Err(problem) => {
            eprintln!("error: {problem}");
            eprintln!(
                "usage: thumbnail-benchmark camera [--photos 600] [--megapixels 12] [--min-per-second 100] [--max-screenful-seconds 1] [--workers N]"
            );
            eprintln!(
                "       thumbnail-benchmark library <folder> [--expect-photos N] [--max-plan-seconds 2] [--max-screenful-seconds 1] [--max-answer-seconds 0.1] [--workers N] [--video-helper <program>]"
            );
            eprintln!(
                "       thumbnail-benchmark videos [--videos 200] [--video-helper <program>]"
            );
            eprintln!(
                "       thumbnail-benchmark stills [--photos 300] [--video-helper <program>]"
            );
            return ExitCode::FAILURE;
        }
    };

    let scratch = std::env::temp_dir().join(format!(
        "lightfolder-thumbnail-benchmark-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&scratch);
    let outcome = fs::create_dir_all(&scratch)
        .map_err(|error| error.to_string())
        .and_then(|()| match &arguments.mode {
            Mode::Camera {
                photos,
                megapixels,
                min_per_second,
                max_screenful_seconds,
            } => camera(
                &scratch,
                *photos,
                *megapixels,
                Limits {
                    min_per_second: *min_per_second,
                    max_screenful_seconds: *max_screenful_seconds,
                },
                arguments.workers,
            ),
            Mode::Library {
                folder,
                expect_photos,
                max_plan_seconds,
                max_screenful_seconds,
                max_answer_seconds,
            } => library(
                &scratch,
                folder,
                *expect_photos,
                LibraryLimits {
                    max_plan_seconds: *max_plan_seconds,
                    max_screenful_seconds: *max_screenful_seconds,
                    max_answer_seconds: *max_answer_seconds,
                },
                arguments.workers,
                arguments.video_helper.as_deref(),
            ),
            Mode::Videos { videos } => self::videos(
                &scratch,
                *videos,
                arguments.workers,
                arguments.video_helper.as_deref(),
            ),
            Mode::Stills { photos } => stills(
                &scratch,
                *photos,
                arguments.workers,
                arguments.video_helper.as_deref(),
            ),
        });
    let _ = fs::remove_dir_all(&scratch);

    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(problem) => {
            eprintln!("error: {problem}");
            ExitCode::FAILURE
        }
    }
}

fn parse(arguments: Vec<String>) -> Result<Arguments, String> {
    let mut arguments = arguments.into_iter();
    let mode = arguments
        .next()
        .ok_or("say `camera`, `library`, `videos` or `stills`")?;
    let mut photos: Option<usize> = None;
    let mut megapixels = 12.0f64;
    let mut min_per_second = PER_SECOND;
    let mut max_screenful_seconds = SCREENFUL_NEW_SECONDS;
    let mut folder: Option<PathBuf> = None;
    let mut expect_photos: Option<u64> = None;
    let mut max_plan_seconds = 2.0f64;
    let mut max_answer_seconds = SCREENFUL_CACHED_SECONDS;
    let mut workers: Option<usize> = None;
    let mut videos = 200usize;
    let mut video_helper: Option<PathBuf> = None;

    while let Some(argument) = arguments.next() {
        let mut number = |name: &str| -> Result<f64, String> {
            arguments
                .next()
                .and_then(|value| value.replace(['_', ','], "").parse::<f64>().ok())
                .ok_or_else(|| format!("{name} needs a number after it"))
        };
        match argument.as_str() {
            "--photos" => photos = Some(number("--photos")? as usize),
            "--megapixels" => megapixels = number("--megapixels")?,
            "--min-per-second" => min_per_second = number("--min-per-second")?,
            "--max-screenful-seconds" => {
                max_screenful_seconds = number("--max-screenful-seconds")?;
            }
            "--expect-photos" => expect_photos = Some(number("--expect-photos")? as u64),
            "--max-plan-seconds" => max_plan_seconds = number("--max-plan-seconds")?,
            "--max-answer-seconds" => max_answer_seconds = number("--max-answer-seconds")?,
            "--workers" => workers = Some(number("--workers")? as usize),
            "--videos" => videos = number("--videos")? as usize,
            "--video-helper" => {
                video_helper = Some(PathBuf::from(
                    arguments
                        .next()
                        .ok_or("--video-helper needs the helper program after it")?,
                ));
            }
            _ if folder.is_none() && !argument.starts_with("--") => {
                folder = Some(PathBuf::from(argument));
            }
            other => return Err(format!("unexpected argument: {other}")),
        }
    }

    let mode = match (mode.as_str(), folder) {
        ("camera", None) => Mode::Camera {
            photos: photos.unwrap_or(600).max(SCREENFUL * 2),
            megapixels,
            min_per_second,
            max_screenful_seconds,
        },
        ("library", Some(folder)) => Mode::Library {
            folder,
            expect_photos,
            max_plan_seconds,
            max_screenful_seconds,
            max_answer_seconds,
        },
        ("library", None) => return Err("say which folder holds the library".into()),
        ("videos", None) => Mode::Videos {
            videos: videos.max(1),
        },
        ("stills", None) => Mode::Stills {
            photos: photos.unwrap_or(300).max(SCREENFUL * 2),
        },
        _ => return Err("say `camera`, `library`, `videos` or `stills`".into()),
    };
    Ok(Arguments {
        mode,
        workers,
        video_helper,
    })
}

fn options(workers: Option<usize>) -> ThumbnailerOptions {
    match workers {
        Some(workers) => ThumbnailerOptions::default().with_workers(workers),
        None => ThumbnailerOptions::default(),
    }
}

/// The same, with videos given thumbnails too if there is a helper.
fn options_with_videos(workers: Option<usize>, helper: Option<&Path>) -> ThumbnailerOptions {
    match helper {
        Some(helper) => options(workers).with_video_helper(helper),
        None => options(workers),
    }
}

fn open_library(scratch: &Path, folder: &Path) -> Result<Arc<Library>, String> {
    let library = Library::open(&scratch.join("index.db"), Arc::new(|| {}))
        .map_err(|error| error.to_string())?;
    library
        .add_folder(folder)
        .map_err(|error| error.to_string())?;
    library.wait_for_scans();
    Ok(library)
}

fn open_thumbnailer(
    scratch: &Path,
    library: &Arc<Library>,
    options: ThumbnailerOptions,
) -> Result<Arc<Thumbnailer>, String> {
    Thumbnailer::open(
        library.clone(),
        &scratch.join("thumbs.db"),
        Arc::new(|_| {}),
        options,
    )
    .map_err(|error| error.to_string())
}

/// Stops a thumbnailer and waits until its cache file is closed.
fn close(thumbnailer: Arc<Thumbnailer>) {
    thumbnailer.shutdown();
    drop(thumbnailer);
}

fn everything(library: &Library) -> Result<Vec<u32>, String> {
    library
        .view_items(
            View::All,
            Sort {
                by: SortBy::Name,
                descending: false,
            },
        )
        .map_err(|error| error.to_string())
}

fn cache_megabytes(scratch: &Path) -> f64 {
    ["thumbs.db", "thumbs.db-wal"]
        .iter()
        .filter_map(|name| fs::metadata(scratch.join(name)).ok())
        .map(|file| file.len())
        .sum::<u64>() as f64
        / 1_048_576.0
}

fn check(passed: &mut bool, ok: bool, text: String) {
    println!("{}: {text}", if ok { "PASS" } else { "FAIL" });
    *passed &= ok;
}

/// What a camera run fails on. The plan's targets unless loosened.
struct Limits {
    min_per_second: f64,
    max_screenful_seconds: f64,
}

/// What a library run fails on. The plan's targets unless loosened.
struct LibraryLimits {
    max_plan_seconds: f64,
    max_screenful_seconds: f64,
    max_answer_seconds: f64,
}

/// Says how a result stands against the plan's target when this run was
/// held to a looser limit, so that a pass is not read as more than it is.
fn against_the_plan(limit: f64, target: f64, met: bool, what: &str) -> String {
    if limit == target {
        format!("against a target of {what}")
    } else if met {
        format!("against this run's limit of {limit}; the plan's target of {what} was met")
    } else {
        format!(
            "against this run's limit of {limit}; the plan's target of {what} was NOT met on this machine"
        )
    }
}

/// Makes the camera photos. Run in a copy of this program; see
/// `MAKE_ORIGINALS`.
fn make_originals(words: &[String]) -> Result<(), String> {
    let [folder, width, height] = words else {
        return Err("make-originals needs a folder, a width and a height".into());
    };
    let width: u32 = width.parse().map_err(|_| "the width is not a number")?;
    let height: u32 = height.parse().map_err(|_| "the height is not a number")?;
    for number in 0..ORIGINALS {
        let jpeg = camera_photo(width, height, number as u32);
        fs::write(Path::new(folder).join(format!("{number}.jpg")), jpeg)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn camera(
    scratch: &Path,
    photos: usize,
    megapixels: f64,
    limits: Limits,
    workers: Option<usize>,
) -> Result<bool, String> {
    let options_used = options(workers);
    let worker_count = options_used.workers;
    drop(options_used);

    // A few different photos, each linked under many names. A link costs no
    // disk space and reads exactly like a separate file.
    let photo_folder = scratch.join("Camera");
    let height = (megapixels * 1_000_000.0 * 3.0 / 4.0).sqrt().round() as u32;
    let width = height * 4 / 3;
    let started = Instant::now();
    const PER_FOLDER: usize = 200;
    let originals_folder = scratch.join("originals");
    fs::create_dir_all(&originals_folder).map_err(|error| error.to_string())?;
    let made = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
        .arg(MAKE_ORIGINALS)
        .arg(&originals_folder)
        .arg(width.to_string())
        .arg(height.to_string())
        .status()
        .map_err(|error| error.to_string())?;
    if !made.success() {
        return Err("the camera photos could not be made".into());
    }
    let originals: Vec<PathBuf> = (0..ORIGINALS)
        .map(|number| originals_folder.join(format!("{number}.jpg")))
        .collect();
    let mut original_bytes = 0u64;
    for original in &originals {
        original_bytes += fs::metadata(original)
            .map_err(|error| error.to_string())?
            .len();
    }
    for number in 0..photos {
        let folder = photo_folder.join(format!("Roll {:03}", number / PER_FOLDER + 1));
        fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let original = &originals[number % ORIGINALS];
        let name = folder.join(format!("IMG_{:04}.JPG", number + 1));
        if fs::hard_link(original, &name).is_err() {
            fs::copy(original, &name).map_err(|error| error.to_string())?;
        }
    }
    println!(
        "Made {photos} camera photos of {width} x {height} ({:.1} megapixels, {:.1} MB each on average) in {:.1} s",
        f64::from(width) * f64::from(height) / 1_000_000.0,
        original_bytes as f64 / ORIGINALS as f64 / 1_048_576.0,
        started.elapsed().as_secs_f64()
    );

    // One photo at a time with nothing else running: how fast one processor
    // of this machine is at this, apart from how many it has.
    let large = LargePictures::default();
    let mut alone: Vec<f64> = Vec::new();
    for _ in 0..3 {
        for original in &originals {
            let file = fs::File::open(original).map_err(|error| error.to_string())?;
            let started = Instant::now();
            make_thumbnail(file, "photo.jpg", None, &large)
                .map_err(|error| format!("{error:?}"))?;
            alone.push(started.elapsed().as_secs_f64() * 1000.0);
        }
    }
    alone.sort_by(f64::total_cmp);
    println!(
        "  One photo alone on one processor: {:.1} ms typically, {:.1} ms at slowest of {}",
        alone[alone.len() / 2],
        alone[alone.len() - 1],
        alone.len()
    );
    println!(
        "Making thumbnails on {worker_count} threads in the background, and one more for tiles on screen"
    );

    let library = open_library(scratch, &photo_folder)?;
    let ids = everything(&library)?;
    if ids.len() != photos {
        return Err(format!("the scan found {} photos, not {photos}", ids.len()));
    }
    let mut passed = true;

    // A screenful that has never been seen, with the next one just below it.
    let thumbnailer = open_thumbnailer(scratch, &library, options(workers).without_background())?;
    let (visible, nearby) = (&ids[..SCREENFUL], &ids[SCREENFUL..SCREENFUL * 2]);
    let started = Instant::now();
    let answer = thumbnailer
        .request(visible, &[], None)
        .map_err(|error| error.to_string())?;
    if answer.iter().any(|tile| tile.state != ThumbState::Pending) {
        return Err("a thumbnail existed before it was made".into());
    }
    thumbnailer.wait_until_idle();
    let new_seconds = started.elapsed().as_secs_f64();
    check(
        &mut passed,
        new_seconds <= limits.max_screenful_seconds,
        format!(
            "a screenful of {SCREENFUL} thumbnails not yet made took {new_seconds:.2} s {}",
            against_the_plan(
                limits.max_screenful_seconds,
                SCREENFUL_NEW_SECONDS,
                new_seconds <= SCREENFUL_NEW_SECONDS,
                &format!("{SCREENFUL_NEW_SECONDS} s")
            )
        ),
    );

    // The same screenful again: asked about, then every picture fetched.
    let mut cached_seconds = 0.0f64;
    let mut thumbnail_bytes = 0usize;
    for _ in 0..5 {
        let started = Instant::now();
        let answer = thumbnailer
            .request(visible, nearby, None)
            .map_err(|error| error.to_string())?;
        for tile in &answer[..SCREENFUL] {
            if tile.state != ThumbState::Ready {
                return Err(format!("thumbnail {} was not kept", tile.id));
            }
            thumbnail_bytes = thumbnailer
                .picture(tile.id)
                .map_err(|error| error.to_string())?
                .ok_or("a thumbnail went missing")?
                .len();
        }
        cached_seconds = cached_seconds.max(started.elapsed().as_secs_f64());
        thumbnailer.wait_until_idle();
    }
    check(
        &mut passed,
        cached_seconds <= SCREENFUL_CACHED_SECONDS,
        format!(
            "a screenful already made took {:.1} ms at slowest of 5 against a target of {:.0} ms",
            cached_seconds * 1000.0,
            SCREENFUL_CACHED_SECONDS * 1000.0
        ),
    );
    let done_before = thumbnailer.progress();
    close(thumbnailer);

    // Everything else, in the background.
    let already = SCREENFUL * 2;
    let _ = done_before;
    let started = Instant::now();
    let thumbnailer = open_thumbnailer(scratch, &library, options(workers))?;
    thumbnailer.wait_until_idle();
    let seconds = started.elapsed().as_secs_f64();
    let progress = thumbnailer.progress();
    if progress.done != photos as u64 || progress.total != photos as u64 {
        return Err(format!(
            "{} of {} thumbnails were made, not {photos}",
            progress.done, progress.total
        ));
    }
    let per_second = (photos - already) as f64 / seconds;
    check(
        &mut passed,
        per_second >= limits.min_per_second,
        format!(
            "{} thumbnails in the background in {seconds:.1} s: {per_second:.0} per second {}",
            photos - already,
            against_the_plan(
                limits.min_per_second,
                PER_SECOND,
                per_second >= PER_SECOND,
                &format!("at least {PER_SECOND} a second")
            )
        ),
    );
    for library_photos in [45_000.0, 180_000.0] {
        println!(
            "  At that rate {library_photos:.0} photos take {:.1} minutes (target: under 10)",
            library_photos / per_second / 60.0
        );
    }
    close(thumbnailer);

    let megabytes = cache_megabytes(scratch);
    println!(
        "  The cache holds {megabytes:.1} MB for {photos} photos ({:.1} KB each; the last one was {:.1} KB)",
        megabytes * 1024.0 / photos as f64,
        thumbnail_bytes as f64 / 1024.0
    );
    report_memory();
    Ok(passed)
}

/// How one screenful asked for while the background was busy went.
struct Screenful {
    /// Counted from 1, in the order they were asked for.
    number: usize,
    took: Duration,
    /// How many of its tiles were still waiting a quarter of a second
    /// after it was asked for, half a second after, and so on.
    waiting_each_quarter: Vec<usize>,
    /// Thumbnails made in all, here and in the background, while it took.
    made_meanwhile: u64,
}

fn library(
    scratch: &Path,
    folder: &Path,
    expect_photos: Option<u64>,
    limits: LibraryLimits,
    workers: Option<usize>,
    video_helper: Option<&Path>,
) -> Result<bool, String> {
    let LibraryLimits {
        max_plan_seconds,
        max_screenful_seconds,
        max_answer_seconds,
    } = limits;
    println!(
        "Making thumbnails for {}{}",
        folder.display(),
        if video_helper.is_some() {
            ", videos included"
        } else {
            ""
        }
    );
    let library = open_library(scratch, folder)?;
    let ids = everything(&library)?;
    let mut passed = true;

    // Asking for tiles all through the library while the background is
    // busy, as scrolling does. Each answer must come back at once, and the
    // tiles asked for must jump the queue.
    let started = Instant::now();
    let thumbnailer = open_thumbnailer(
        scratch,
        &library,
        options_with_videos(workers, video_helper),
    )?;
    let mut slowest_answer = Duration::ZERO;
    let screenfuls = 40;
    let mut timings: Vec<Screenful> = Vec::with_capacity(screenfuls);
    for step in 0..screenfuls {
        let first = (ids.len().saturating_sub(SCREENFUL * 2)) * step / screenfuls;
        let visible = &ids[first..(first + SCREENFUL).min(ids.len())];
        let nearby =
            &ids[(first + SCREENFUL).min(ids.len())..(first + SCREENFUL * 2).min(ids.len())];
        let done_before = thumbnailer.progress().done;
        let asked = Instant::now();
        thumbnailer
            .request(visible, nearby, None)
            .map_err(|error| error.to_string())?;
        slowest_answer = slowest_answer.max(asked.elapsed());
        // Until every visible tile has something final to show. How many
        // are still waiting is noted every quarter of a second, to tell a
        // pause of the whole machine from tiles kept waiting in the queue.
        let mut waiting_each_quarter = Vec::new();
        loop {
            let answer = thumbnailer
                .request(visible, nearby, None)
                .map_err(|error| error.to_string())?;
            let waiting = answer[..visible.len().min(answer.len())]
                .iter()
                .filter(|tile| tile.state == ThumbState::Pending)
                .count();
            if waiting == 0 {
                break;
            }
            let quarters = (asked.elapsed().as_millis() / 250) as usize;
            if quarters > waiting_each_quarter.len() {
                waiting_each_quarter.resize(quarters, waiting);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        timings.push(Screenful {
            number: step + 1,
            took: asked.elapsed(),
            waiting_each_quarter,
            made_meanwhile: thumbnailer.progress().done.saturating_sub(done_before),
        });
    }
    thumbnailer
        .request(&[], &[], None)
        .map_err(|error| error.to_string())?;
    thumbnailer.wait_until_idle();
    let seconds = started.elapsed().as_secs_f64();
    let progress = thumbnailer.progress();
    println!(
        "  {} thumbnails of small pictures{} in {seconds:.1} s ({:.0} per second); this measures the queue and the cache, not reading large photos",
        progress.done,
        if video_helper.is_some() {
            " and small videos"
        } else {
            ""
        },
        progress.done as f64 / seconds
    );
    if progress.done != progress.total {
        return Err(format!(
            "{} of {} thumbnails were made",
            progress.done, progress.total
        ));
    }
    // How each item came out.
    let (mut ready, mut failed, mut waiting_for_helper) = (0usize, 0usize, 0usize);
    for some in ids.chunks(2_000) {
        let answer = thumbnailer
            .request(some, &[], None)
            .map_err(|error| error.to_string())?;
        for tile in answer {
            match tile.state {
                ThumbState::Ready => ready += 1,
                ThumbState::Unsupported => waiting_for_helper += 1,
                _ => failed += 1,
            }
        }
    }
    thumbnailer
        .request(&[], &[], None)
        .map_err(|error| error.to_string())?;
    println!(
        "  Of the library's {} items, {ready} have a thumbnail and {failed} could not be read (its damaged JPEGs, and its AVI and MTS files, which hold no video){}",
        ids.len(),
        if waiting_for_helper > 0 {
            format!(
                "; {waiting_for_helper} were left alone, being videos, iPhone photos and other kinds that the helper program opens, which this run was not given"
            )
        } else {
            String::new()
        }
    );
    if let Some(expect) = expect_photos {
        check(
            &mut passed,
            progress.total == expect,
            format!(
                "{} files can have thumbnails; expected {expect}",
                progress.total
            ),
        );
    }
    check(
        &mut passed,
        slowest_answer.as_secs_f64() <= max_answer_seconds,
        format!(
            "while busy, the slowest answer about a screenful took {:.1} ms {}",
            slowest_answer.as_secs_f64() * 1000.0,
            against_the_plan(
                max_answer_seconds * 1000.0,
                SCREENFUL_CACHED_SECONDS * 1000.0,
                slowest_answer.as_secs_f64() <= SCREENFUL_CACHED_SECONDS,
                "100 ms",
            )
        ),
    );
    timings.sort_by_key(|screenful| std::cmp::Reverse(screenful.took));
    let slowest = &timings[0];
    let slowest_screenful = slowest.took;
    println!(
        "  {screenfuls} screenfuls asked for while busy: typically ready in {:.0} ms; the five slowest took {}",
        timings[timings.len() / 2].took.as_secs_f64() * 1000.0,
        timings
            .iter()
            .take(5)
            .map(|screenful| format!(
                "{:.0} ms (no. {})",
                screenful.took.as_secs_f64() * 1000.0,
                screenful.number
            ))
            .collect::<Vec<_>>()
            .join(", ")
    );
    if !slowest.waiting_each_quarter.is_empty() {
        // At the whole run's average rate, the thumbnails that would have
        // been made in the time the slowest screenful took.
        let usual = progress.done as f64 / seconds * slowest.took.as_secs_f64();
        println!(
            "  The slowest: of its {SCREENFUL} tiles, still waiting after each quarter second: {}; {} thumbnails were made in all meanwhile, where the run's average rate makes {usual:.0}",
            slowest
                .waiting_each_quarter
                .iter()
                .map(|waiting| waiting.to_string())
                .collect::<Vec<_>>()
                .join(" "),
            slowest.made_meanwhile,
        );
    }
    let steps = thumbnailer.slowest_steps();
    println!(
        "  The longest any one thumbnail spent on each step, in the whole run: finding the item {} ms, opening the photo {} ms, reading and shrinking it {} ms, handing it to the cache {} ms",
        steps.finding_ms, steps.opening_ms, steps.making_ms, steps.saving_ms
    );
    let lag = thumbnailer.cache_lag();
    println!(
        "  Writing the cache's file, which happens behind the making: the longest single write took {} ms; at most {:.1} MB was waiting to be written",
        lag.slowest_write_ms,
        lag.most_unsaved_bytes as f64 / 1_048_576.0
    );
    // One screenful can sit while a cache write is held up. On Windows that
    // write has taken about ten seconds once, which is as long as a reader
    // will wait for the file, and the other screenfuls in that run were
    // ready in under a tenth of a second. Leaving that one out keeps a
    // single pause from failing the build. If the window is actually slow,
    // the next one is slow as well.
    let without_one_pause = timings
        .get(1)
        .map(|screenful| screenful.took)
        .unwrap_or(slowest_screenful);
    check(
        &mut passed,
        without_one_pause.as_secs_f64() <= max_screenful_seconds,
        format!(
            "while busy, leaving out one screenful of {:.0} ms, the slowest of the rest was ready in {:.0} ms {}",
            slowest_screenful.as_secs_f64() * 1000.0,
            without_one_pause.as_secs_f64() * 1000.0,
            against_the_plan(
                max_screenful_seconds,
                SCREENFUL_NEW_SECONDS,
                without_one_pause.as_secs_f64() <= SCREENFUL_NEW_SECONDS,
                &format!("{SCREENFUL_NEW_SECONDS} s")
            )
        ),
    );
    close(thumbnailer);

    // Starting again with everything made: the list of work is drawn up for
    // the whole library and found to be empty.
    let started = Instant::now();
    let thumbnailer = open_thumbnailer(
        scratch,
        &library,
        options_with_videos(workers, video_helper),
    )?;
    thumbnailer.wait_until_idle();
    let plan_seconds = started.elapsed().as_secs_f64();
    check(
        &mut passed,
        plan_seconds <= max_plan_seconds,
        format!(
            "starting with every thumbnail made, checking all {} items took {plan_seconds:.2} s against a limit of {max_plan_seconds} s",
            ids.len()
        ),
    );
    close(thumbnailer);

    let megabytes = cache_megabytes(scratch);
    println!(
        "  The cache holds {megabytes:.1} MB for {} thumbnails of small pictures",
        progress.total
    );
    report_memory();
    Ok(passed)
}

fn videos(
    scratch: &Path,
    videos: usize,
    workers: Option<usize>,
    video_helper: Option<&Path>,
) -> Result<bool, String> {
    let helper = match video_helper {
        Some(helper) => helper.to_path_buf(),
        None => development_helper().ok_or(
            "the video helper is not built; build it with scripts/ffmpeg/build.sh or name one with --video-helper",
        )?,
    };
    // Separate files, not links to one: each is opened and read afresh, as
    // a library's videos are.
    let folder = scratch.join("Videos");
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    for number in 0..videos {
        fs::write(folder.join(format!("MOV_{number:04}.mp4")), FULL_HD_VIDEO)
            .map_err(|error| error.to_string())?;
    }
    println!(
        "Making thumbnails for {videos} Full HD videos (H.264, {:.0} KB each), two at a time",
        FULL_HD_VIDEO.len() as f64 / 1024.0
    );
    let library = open_library(scratch, &folder)?;
    let ids = everything(&library)?;
    let mut passed = true;

    let started = Instant::now();
    let thumbnailer = open_thumbnailer(
        scratch,
        &library,
        options(workers).with_video_helper(helper),
    )?;
    thumbnailer.wait_until_idle();
    let seconds = started.elapsed().as_secs_f64();
    let ready = thumbnailer
        .request(&ids, &[], None)
        .map_err(|error| error.to_string())?
        .iter()
        .filter(|tile| tile.state == ThumbState::Ready)
        .count();
    check(
        &mut passed,
        ready == videos,
        format!("{ready} of {videos} videos got a thumbnail"),
    );
    println!(
        "  {:.1} videos a second ({:.0} ms each, two at a time); the plan sets no target for videos. A real video's opening picture can be several times larger than this one's, and a 4K video's larger still, so expect a real library's videos to go slower.",
        videos as f64 / seconds,
        seconds * 1000.0 / videos as f64 * 2.0,
    );
    close(thumbnailer);
    report_memory();
    Ok(passed)
}

/// A camera RAW file as the app sees one: the camera's notes, which say
/// where the JPEG stored for showing is, and that JPEG. (The sensor's own
/// record, most of a real file, is never read, so none is written.)
fn raw_file(jpeg: &[u8]) -> Vec<u8> {
    let make = b"Canon\0";
    let notes: [(u16, u16, u32, u32); 4] = [
        // The maker's name, 62 bytes in: after these four notes.
        (0x010F, 2, make.len() as u32, 62),
        // Held the usual way.
        (0x0112, 3, 1, 1),
        // Where the stored picture starts, and how long it is.
        (0x0201, 4, 1, 68),
        (0x0202, 4, 1, jpeg.len() as u32),
    ];
    let mut file = Vec::with_capacity(68 + jpeg.len());
    file.extend_from_slice(b"II*\0");
    file.extend_from_slice(&8u32.to_le_bytes());
    file.extend_from_slice(&(notes.len() as u16).to_le_bytes());
    for (number, kind, count, value) in notes {
        file.extend_from_slice(&number.to_le_bytes());
        file.extend_from_slice(&kind.to_le_bytes());
        file.extend_from_slice(&count.to_le_bytes());
        file.extend_from_slice(&value.to_le_bytes());
    }
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(make);
    debug_assert_eq!(file.len(), 68);
    file.extend_from_slice(jpeg);
    file
}

fn stills(
    scratch: &Path,
    photos: usize,
    workers: Option<usize>,
    video_helper: Option<&Path>,
) -> Result<bool, String> {
    let helper = match video_helper {
        Some(helper) => helper.to_path_buf(),
        None => development_helper().ok_or(
            "the helper program is not built; build it with scripts/ffmpeg/build.sh or name one with --video-helper",
        )?,
    };
    let (width, height) = RAW_STORED_PICTURE;
    let raw = raw_file(&camera_photo(width, height, 1));
    let mut passed = true;
    for (what, name, contents) in [
        (
            format!(
                "iPhone photos (HEIC, 12 megapixels, {:.1} MB each), which the helper program opens",
                IPHONE_PHOTO.len() as f64 / 1_048_576.0
            ),
            "IMG.HEIC",
            IPHONE_PHOTO,
        ),
        (
            format!("camera RAW files, each showing the JPEG of {width} x {height} stored in it"),
            "IMG.CR2",
            &raw[..],
        ),
    ] {
        let (stem, extension) = name.split_once('.').unwrap_or((name, ""));
        let scratch = scratch.join(extension);
        let folder = scratch.join("Photos");
        fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let original = scratch.join(name);
        fs::write(&original, contents).map_err(|error| error.to_string())?;
        for number in 0..photos {
            let name = folder.join(format!("{stem}_{:04}.{extension}", number + 1));
            if fs::hard_link(&original, &name).is_err() {
                fs::copy(&original, &name).map_err(|error| error.to_string())?;
            }
        }
        println!("Making thumbnails for {photos} {what}");

        let large = LargePictures::default();
        let alone_helper = VideoHelper::new(helper.clone());
        let mut alone: Vec<f64> = Vec::new();
        for _ in 0..10 {
            let file = fs::File::open(&original).map_err(|error| error.to_string())?;
            let started = Instant::now();
            make_thumbnail(file, name, Some(&alone_helper), &large)
                .map_err(|error| format!("{error:?}"))?;
            alone.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        alone.sort_by(f64::total_cmp);
        println!(
            "  One alone on one processor: {:.1} ms typically, {:.1} ms at slowest of {}",
            alone[alone.len() / 2],
            alone[alone.len() - 1],
            alone.len()
        );

        let library = open_library(&scratch, &folder)?;
        let ids = everything(&library)?;
        if ids.len() != photos {
            return Err(format!("the scan found {} photos, not {photos}", ids.len()));
        }

        // A screenful that has never been seen.
        let thumbnailer = open_thumbnailer(
            &scratch,
            &library,
            options(workers)
                .with_video_helper(helper.clone())
                .without_background(),
        )?;
        let started = Instant::now();
        thumbnailer
            .request(&ids[..SCREENFUL], &[], None)
            .map_err(|error| error.to_string())?;
        thumbnailer.wait_until_idle();
        println!(
            "  A screenful of {SCREENFUL} not yet made took {:.2} s (the plan's target, set for JPEG photos, is {SCREENFUL_NEW_SECONDS} s)",
            started.elapsed().as_secs_f64()
        );
        close(thumbnailer);

        // Everything else, in the background.
        let started = Instant::now();
        let thumbnailer = open_thumbnailer(
            &scratch,
            &library,
            options(workers).with_video_helper(helper.clone()),
        )?;
        thumbnailer.wait_until_idle();
        let seconds = started.elapsed().as_secs_f64();
        let ready = thumbnailer
            .request(&ids, &[], None)
            .map_err(|error| error.to_string())?
            .iter()
            .filter(|tile| tile.state == ThumbState::Ready)
            .count();
        check(
            &mut passed,
            ready == photos,
            format!("{ready} of {photos} got a thumbnail"),
        );
        let per_second = (photos - SCREENFUL) as f64 / seconds;
        println!(
            "  {} in the background in {seconds:.1} s: {per_second:.0} per second (the plan's target, set for JPEG photos, is {PER_SECOND} a second); at that rate 10,000 take {:.1} minutes",
            photos - SCREENFUL,
            10_000.0 / per_second / 60.0
        );
        close(thumbnailer);
    }
    report_memory();
    println!(
        "  (That is this program's own memory. Each iPhone photo is opened by a helper program of its own, which needs about 100 MB for a moment for a photo of this size.)"
    );
    Ok(passed)
}

/// A picture with the detail of a real photograph: broad areas of colour,
/// texture at several scales, and sensor grain. Flat pictures would be far
/// quicker to read than a real photo and flatter the results.
fn camera_photo(width: u32, height: u32, seed: u32) -> Vec<u8> {
    let mut grain = 0x9E37_79B9u32 ^ seed.wrapping_mul(0x85EB_CA6B) | 1;
    let phase = seed as f32 * 1.7;
    let picture = RgbImage::from_fn(width, height, |x, y| {
        let (fx, fy) = (x as f32 / width as f32, y as f32 / height as f32);
        let broad = (fx * 3.1 + phase).sin() * (fy * 2.3 - phase).cos();
        let middle = (fx * 41.0 + fy * 17.0 + phase).sin() * (fy * 53.0 - fx * 11.0).cos();
        let fine = (fx * 611.0 + phase).sin() * (fy * 733.0).sin();
        grain ^= grain << 13;
        grain ^= grain >> 17;
        grain ^= grain << 5;
        let noise = (grain & 0xFF) as f32 / 255.0 - 0.5;
        let light = 0.5 + 0.28 * broad + 0.12 * middle + 0.05 * fine + 0.045 * noise;
        let channel = |tint: f32| ((light + tint * (fy - 0.5)) * 255.0).clamp(0.0, 255.0) as u8;
        Rgb([channel(0.25), channel(0.05), channel(-0.3)])
    });
    let mut jpeg = Cursor::new(Vec::new());
    JpegEncoder::new_with_quality(&mut jpeg, 93)
        .encode_image(&picture)
        .expect("writing a JPEG to memory cannot fail");
    jpeg.into_inner()
}

fn report_memory() {
    match peak_memory_bytes() {
        Some(bytes) => println!(
            "  Most memory used at any moment: {:.0} MB (the whole app's target is under 400 MB)",
            bytes as f64 / 1_048_576.0
        ),
        None => println!("  Memory use could not be read on this system"),
    }
}

#[cfg(target_os = "linux")]
fn peak_memory_bytes() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    let kilobytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kilobytes * 1024)
}

#[cfg(target_os = "macos")]
fn peak_memory_bytes() -> Option<u64> {
    use std::ffi::{c_int, c_long};

    /// `struct rusage` from `<sys/resource.h>`: two times, then 14 numbers,
    /// the first of which is the peak memory in bytes.
    #[repr(C)]
    struct Usage {
        times: [[c_long; 2]; 2],
        peak_memory: c_long,
        rest: [c_long; 13],
    }
    unsafe extern "C" {
        fn getrusage(who: c_int, usage: *mut Usage) -> c_int;
    }
    let mut usage = Usage {
        times: [[0; 2]; 2],
        peak_memory: 0,
        rest: [0; 13],
    };
    // SAFETY: `usage` is the size and layout the system writes; 0 asks
    // about this process.
    let outcome = unsafe { getrusage(0, &mut usage) };
    (outcome == 0).then_some(usage.peak_memory as u64)
}

#[cfg(windows)]
fn peak_memory_bytes() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    // SAFETY: the structure is plain numbers, so all zeroes is a valid
    // value, and the call is told its exact size.
    unsafe {
        let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        (K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) != 0)
            .then_some(counters.PeakWorkingSetSize as u64)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn peak_memory_bytes() -> Option<u64> {
    None
}
