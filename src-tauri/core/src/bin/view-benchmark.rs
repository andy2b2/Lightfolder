//! Measures how long the core takes to answer what the grid asks: the
//! ordered list of every item in a view, and the details of one screenful.
//!
//!     view-benchmark <folder> [--expect 50000] [--target-seconds 0.2]
//!
//! The folder is scanned into a throwaway index first. Each question is then
//! asked several times and the slowest answer is reported. Fails if any is
//! slower than the target (v1 plan, section 17: opening a folder or changing
//! the sort takes under 0.2 second).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lightfolder_core::library::Library;
use lightfolder_core::views::{Filter, Sort, SortBy, View};

const REPEATS: usize = 5;
/// About as many tiles as fit in a large window at the smallest size.
const SCREENFUL: usize = 400;

/// Something the grid asks the core, returning how many items came back.
type Question<'a> = Box<dyn Fn() -> Result<usize, String> + 'a>;

fn main() -> ExitCode {
    let mut folder: Option<PathBuf> = None;
    let mut expect: Option<usize> = None;
    let mut target_seconds: f64 = 0.2;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let parsed = match argument.as_str() {
            "--expect" => number(arguments.next(), "--expect").map(|value| expect = Some(value)),
            "--target-seconds" => {
                number(arguments.next(), "--target-seconds").map(|value| target_seconds = value)
            }
            _ if folder.is_none() && !argument.starts_with("--") => {
                folder = Some(PathBuf::from(argument));
                Ok(())
            }
            other => Err(format!("unexpected argument: {other}")),
        };
        if let Err(message) = parsed {
            return usage(&message);
        }
    }
    let Some(folder) = folder else {
        return usage("say which folder to use");
    };

    match measure(&folder, expect, target_seconds) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn number<T: std::str::FromStr>(value: Option<String>, name: &str) -> Result<T, String> {
    value
        .and_then(|value| value.replace(['_', ','], "").parse().ok())
        .ok_or_else(|| format!("{name} needs a number after it"))
}

fn usage(problem: &str) -> ExitCode {
    eprintln!("error: {problem}");
    eprintln!("usage: view-benchmark <folder> [--expect 50000] [--target-seconds 0.2]");
    ExitCode::FAILURE
}

fn measure(folder: &Path, expect: Option<usize>, target_seconds: f64) -> Result<bool, String> {
    let scratch =
        std::env::temp_dir().join(format!("lightfolder-view-benchmark-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).map_err(|error| error.to_string())?;

    let outcome = (|| {
        let library = Library::open(&scratch.join("index.db"), Arc::new(|| {}))
            .map_err(|error| error.to_string())?;
        library
            .add_folder(folder)
            .map_err(|error| error.to_string())?;
        library.wait_for_scans();
        let passed = ask(&library, folder, expect, target_seconds);
        // Wait for the scan thread to let go, so dropping the library closes
        // the index file before the scratch folder is deleted.
        while Arc::strong_count(&library) > 1 {
            std::thread::sleep(Duration::from_millis(1));
        }
        passed
    })();

    let _ = std::fs::remove_dir_all(&scratch);
    outcome
}

fn ask(
    library: &Library,
    folder: &Path,
    expect: Option<usize>,
    target_seconds: f64,
) -> Result<bool, String> {
    let snapshot = library.snapshot().map_err(|error| error.to_string())?;
    let biggest = snapshot
        .library_folders
        .iter()
        .flat_map(|library_folder| &library_folder.folders)
        .max_by_key(|folder| folder.item_count)
        .ok_or("the folder has no photos or videos")?;

    let by_name = |descending| Sort {
        by: SortBy::Name,
        descending,
    };
    let view = |view: View, sort: Sort| {
        library
            .view_items(view, sort)
            .map(|ids| ids.len())
            .map_err(|error| error.to_string())
    };

    let all = library
        .view_items(View::All, by_name(false))
        .map_err(|error| error.to_string())?;
    println!(
        "Asking about {} ({} photos and videos)",
        folder.display(),
        all.len()
    );
    let mut passed = true;
    if let Some(expect) = expect
        && all.len() != expect
    {
        println!(
            "FAIL: \"All photos\" has {} items, expected {expect}.",
            all.len()
        );
        passed = false;
    }

    // Spread across the whole library, as a screenful is after a jump.
    let step = (all.len() / SCREENFUL).max(1);
    let screenful: Vec<u32> = all.iter().copied().step_by(step).take(SCREENFUL).collect();

    let in_biggest = View::Folder {
        folder_id: biggest.id,
    };
    let questions: Vec<(String, Question<'_>)> = vec![
        (
            "All photos, by name".into(),
            Box::new(|| view(View::All, by_name(false))),
        ),
        (
            "All photos, by name, reversed".into(),
            Box::new(|| view(View::All, by_name(true))),
        ),
        (
            format!("Biggest folder ({} items), by name", biggest.item_count),
            Box::new(|| view(in_biggest, by_name(false))),
        ),
        (
            "Every folder in one list, by name".into(),
            Box::new(|| {
                library
                    .continuous_items(by_name(false), false, Filter::default())
                    .map(|sections| sections.iter().map(|section| section.ids.len()).sum())
                    .map_err(|error| error.to_string())
            }),
        ),
        (
            "Every folder in one list, by date".into(),
            Box::new(|| {
                library
                    .continuous_items(
                        Sort {
                            by: SortBy::Date,
                            descending: false,
                        },
                        false,
                        Filter::default(),
                    )
                    .map(|sections| sections.iter().map(|section| section.ids.len()).sum())
                    .map_err(|error| error.to_string())
            }),
        ),
        (
            "The folder list, with each folder's date".into(),
            Box::new(|| {
                library
                    .snapshot()
                    .map(|snapshot| {
                        snapshot
                            .library_folders
                            .iter()
                            .map(|library_folder| library_folder.folders.len())
                            .sum()
                    })
                    .map_err(|error| error.to_string())
            }),
        ),
        (
            format!("Details for {} tiles", screenful.len()),
            Box::new(|| {
                library
                    .item_details(&screenful)
                    .map(|details| details.len())
                    .map_err(|error| error.to_string())
            }),
        ),
    ];

    let mut slowest_overall: f64 = 0.0;
    for (name, question) in &questions {
        let mut slowest: f64 = 0.0;
        let mut fastest = f64::MAX;
        for _ in 0..REPEATS {
            let started = Instant::now();
            question()?;
            let seconds = started.elapsed().as_secs_f64();
            slowest = slowest.max(seconds);
            fastest = fastest.min(seconds);
        }
        println!(
            "  {name}: slowest {:.1} ms, fastest {:.1} ms of {REPEATS}",
            slowest * 1000.0,
            fastest * 1000.0
        );
        slowest_overall = slowest_overall.max(slowest);
    }

    if slowest_overall > target_seconds {
        println!(
            "FAIL: the slowest answer took {:.1} ms; the target is {:.0} ms.",
            slowest_overall * 1000.0,
            target_seconds * 1000.0
        );
        passed = false;
    }
    if passed {
        println!(
            "PASS: slowest answer {:.1} ms against a target of {:.0} ms.",
            slowest_overall * 1000.0,
            target_seconds * 1000.0
        );
    }
    Ok(passed)
}
