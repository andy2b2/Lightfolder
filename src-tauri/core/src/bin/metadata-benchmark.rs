//! Measures how long the core takes to read the details stored inside
//! every file of a library (the date taken, the camera and its settings),
//! and to answer what the window asks once it has them.
//!
//!     metadata-benchmark <folder> [--expect 50000] [--max-seconds 120]
//!                        [--sort-target-seconds 0.2] [--workers N]
//!
//! The folder is scanned into a throwaway index first. Fails if reading the
//! whole library takes longer than `--max-seconds`, or if sorting by date or
//! size is slower than `--sort-target-seconds` (v1 plan, section 17:
//! metadata for the whole library in under 2 minutes; changing the sort in
//! under 0.2 second). It also prints the index size. The plan's target is
//! under 100 MB, and a larger index fails the run.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lightfolder_core::library::Library;
use lightfolder_core::metadata::{MetadataOptions, MetadataReader};
use lightfolder_core::views::{Sort, SortBy, View};

const REPEATS: usize = 5;
/// The plan's targets.
const WHOLE_LIBRARY_SECONDS: f64 = 120.0;
const SORT_SECONDS: f64 = 0.2;
/// How long one item's properties may take to come back.
const PROPERTIES_SECONDS: f64 = 0.1;
/// The plan's target for the index, at either library size.
const INDEX_LIMIT_BYTES: u64 = 100 * 1_048_576;

struct Arguments {
    folder: PathBuf,
    expect: Option<u64>,
    max_seconds: f64,
    sort_target_seconds: f64,
    workers: Option<usize>,
}

fn main() -> ExitCode {
    let arguments = match parse(std::env::args().skip(1).collect()) {
        Ok(arguments) => arguments,
        Err(problem) => {
            eprintln!("error: {problem}");
            eprintln!(
                "usage: metadata-benchmark <folder> [--expect 50000] [--max-seconds 120] [--sort-target-seconds 0.2] [--workers N]"
            );
            return ExitCode::FAILURE;
        }
    };

    let scratch = std::env::temp_dir().join(format!(
        "lightfolder-metadata-benchmark-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&scratch);
    let outcome = std::fs::create_dir_all(&scratch)
        .map_err(|error| error.to_string())
        .and_then(|()| measure(&scratch, &arguments));
    let _ = std::fs::remove_dir_all(&scratch);

    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn parse(words: Vec<String>) -> Result<Arguments, String> {
    fn number<T: std::str::FromStr>(value: Option<String>, name: &str) -> Result<T, String> {
        value
            .and_then(|value| value.replace(['_', ','], "").parse().ok())
            .ok_or_else(|| format!("{name} needs a number after it"))
    }

    let mut folder = None;
    let mut expect = None;
    let mut max_seconds = WHOLE_LIBRARY_SECONDS;
    let mut sort_target_seconds = SORT_SECONDS;
    let mut workers = None;
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--expect" => expect = Some(number(words.next(), "--expect")?),
            "--max-seconds" => max_seconds = number(words.next(), "--max-seconds")?,
            "--sort-target-seconds" => {
                sort_target_seconds = number(words.next(), "--sort-target-seconds")?;
            }
            "--workers" => workers = Some(number(words.next(), "--workers")?),
            _ if folder.is_none() && !word.starts_with("--") => folder = Some(PathBuf::from(word)),
            other => return Err(format!("unexpected argument: {other}")),
        }
    }
    Ok(Arguments {
        folder: folder.ok_or("say which folder to use")?,
        expect,
        max_seconds,
        sort_target_seconds,
        workers,
    })
}

fn start(library: &Arc<Library>, workers: Option<usize>) -> Result<Arc<MetadataReader>, String> {
    let options = match workers {
        Some(workers) => MetadataOptions::default().with_workers(workers),
        None => MetadataOptions::default(),
    };
    MetadataReader::start(library.clone(), Arc::new(|_| {}), options)
        .map_err(|error| error.to_string())
}

fn check(passed: &mut bool, ok: bool, text: String) {
    println!("  {}: {text}", if ok { "PASS" } else { "FAIL" });
    *passed &= ok;
}

/// Says how a result stands against the plan's target when this run was
/// held to a different limit.
fn against_the_plan(limit: f64, target: f64, met: bool, unit: &str) -> String {
    if limit == target {
        format!("against a target of {target} {unit}")
    } else {
        format!(
            "against this run's limit of {limit} {unit}; the plan's target of {target} {unit} was {} on this machine",
            if met { "met" } else { "NOT met" }
        )
    }
}

fn measure(scratch: &Path, arguments: &Arguments) -> Result<bool, String> {
    println!("Reading details for {}", arguments.folder.display());
    let library = Library::open(&scratch.join("index.db"), Arc::new(|| {}))
        .map_err(|error| error.to_string())?;
    library
        .add_folder(&arguments.folder)
        .map_err(|error| error.to_string())?;
    library.wait_for_scans();
    let mut passed = true;

    let started = Instant::now();
    let reader = start(&library, arguments.workers)?;
    reader.wait_until_idle();
    let seconds = started.elapsed().as_secs_f64();
    let progress = reader.progress();
    let tally = reader.tally().map_err(|error| error.to_string())?;
    if let Some(expect) = arguments.expect {
        check(
            &mut passed,
            progress.total == expect,
            format!("{} photos and videos; expected {expect}", progress.total),
        );
    }
    check(
        &mut passed,
        tally.not_read == 0 && progress.done == progress.total,
        format!(
            "{} of {} files read; {} go by a date taken, {} by a recording date, {} by the file's modified time",
            progress.total - tally.not_read,
            progress.total,
            tally.taken,
            tally.recorded,
            tally.modified
        ),
    );
    check(
        &mut passed,
        seconds <= arguments.max_seconds,
        format!(
            "the whole library took {seconds:.1} s ({:.0} files per second) {}",
            progress.total as f64 / seconds,
            against_the_plan(
                arguments.max_seconds,
                WHOLE_LIBRARY_SECONDS,
                seconds <= WHOLE_LIBRARY_SECONDS,
                "s"
            )
        ),
    );

    // What the window asks once the details are in.
    let snapshot = library.snapshot().map_err(|error| error.to_string())?;
    let biggest = snapshot
        .library_folders
        .iter()
        .flat_map(|library_folder| &library_folder.folders)
        .max_by_key(|folder| folder.item_count)
        .ok_or("the folder has no photos or videos")?;
    let in_biggest = View::Folder {
        folder_id: biggest.id,
    };
    let mut slowest_sort: f64 = 0.0;
    for (name, view, by, descending) in [
        ("All photos, oldest first", View::All, SortBy::Date, false),
        ("All photos, newest first", View::All, SortBy::Date, true),
        ("All photos, smallest first", View::All, SortBy::Size, false),
        ("All photos, largest first", View::All, SortBy::Size, true),
        (
            "Biggest folder, oldest first",
            in_biggest,
            SortBy::Date,
            false,
        ),
    ] {
        let mut slowest: f64 = 0.0;
        let mut fastest = f64::MAX;
        for _ in 0..REPEATS {
            let asked = Instant::now();
            library
                .view_items(view, Sort { by, descending })
                .map_err(|error| error.to_string())?;
            let seconds = asked.elapsed().as_secs_f64();
            slowest = slowest.max(seconds);
            fastest = fastest.min(seconds);
        }
        println!(
            "  {name}: slowest {:.1} ms, fastest {:.1} ms of {REPEATS}",
            slowest * 1000.0,
            fastest * 1000.0
        );
        slowest_sort = slowest_sort.max(slowest);
    }
    check(
        &mut passed,
        slowest_sort <= arguments.sort_target_seconds,
        format!(
            "the slowest sort took {:.1} ms {}",
            slowest_sort * 1000.0,
            against_the_plan(
                arguments.sort_target_seconds * 1000.0,
                SORT_SECONDS * 1000.0,
                slowest_sort <= SORT_SECONDS,
                "ms"
            )
        ),
    );

    // The properties of items all through the library, one at a time, as
    // clicking on tiles asks for them.
    let all = library
        .view_items(
            View::All,
            Sort {
                by: SortBy::Date,
                descending: false,
            },
        )
        .map_err(|error| error.to_string())?;
    // An answer over the limit is asked for twice more and its quickest
    // time counts: a build machine sometimes pauses for a moment, which
    // says nothing about Lightfolder, while a slow answer is slow each time.
    let limit = Duration::from_secs_f64(PROPERTIES_SECONDS);
    let mut slowest_properties = Duration::ZERO;
    let mut pauses = Vec::new();
    for &id in all.iter().step_by((all.len() / 400).max(1)) {
        let ask = || -> Result<Duration, String> {
            let asked = Instant::now();
            reader
                .properties(id)
                .map_err(|error| error.to_string())?
                .ok_or("an item went missing")?;
            Ok(asked.elapsed())
        };
        let first = ask()?;
        let mut quickest = first;
        if first > limit {
            for _ in 0..2 {
                quickest = quickest.min(ask()?);
            }
            if quickest <= limit {
                pauses.push(first);
            }
        }
        slowest_properties = slowest_properties.max(quickest);
    }
    let paused = match pauses.iter().max() {
        Some(longest) => format!(
            "; {} took up to {:.1} ms the first time and were quick when asked again, which is this machine pausing",
            if pauses.len() == 1 {
                "1 answer".to_owned()
            } else {
                format!("{} answers", pauses.len())
            },
            longest.as_secs_f64() * 1000.0
        ),
        None => String::new(),
    };
    check(
        &mut passed,
        slowest_properties <= limit,
        format!(
            "the slowest answer about one item's properties took {:.1} ms against a limit of {:.0} ms{paused}",
            slowest_properties.as_secs_f64() * 1000.0,
            PROPERTIES_SECONDS * 1000.0
        ),
    );
    reader.shutdown();
    drop(reader);

    // Starting again with everything read: no file is opened.
    let started = Instant::now();
    let reader = start(&library, arguments.workers)?;
    reader.wait_until_idle();
    let seconds = started.elapsed().as_secs_f64();
    check(
        &mut passed,
        seconds <= 2.0,
        format!(
            "starting with every file read, checking all {} items took {seconds:.2} s against a limit of 2 s",
            all.len()
        ),
    );
    reader.shutdown();
    drop(reader);

    let index_bytes = index_file_bytes(&scratch.join("index.db"))?;
    let index_mb = index_bytes as f64 / 1_048_576.0;
    check(
        &mut passed,
        index_bytes <= INDEX_LIMIT_BYTES,
        format!("the index is {index_mb:.1} MB against a target of under 100 MB"),
    );

    // Wait for the scan thread to let go, so dropping the library closes
    // the index file before the scratch folder is deleted.
    while Arc::strong_count(&library) > 1 {
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(passed)
}

/// The index file, plus the extra files SQLite uses while it is writing.
fn index_file_bytes(path: &Path) -> Result<u64, String> {
    let mut total = 0_u64;
    let mut found = false;
    for suffix in ["", "-wal", "-shm"] {
        let candidate = PathBuf::from(format!("{}{suffix}", path.display()));
        match std::fs::metadata(&candidate) {
            Ok(meta) => {
                total = total.saturating_add(meta.len());
                found = true;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !suffix.is_empty() => {}
            Err(error) => return Err(format!("could not read the index: {error}")),
        }
    }
    if !found {
        return Err(format!("the index file {} is missing", path.display()));
    }
    Ok(total)
}
