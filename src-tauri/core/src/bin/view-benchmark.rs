//! Measures how long the core takes to answer what the grid asks: the
//! ordered list of every item in a view, and the details of one screenful.
//!
//!     view-benchmark <folder> [--expect 50000] [--target-seconds 0.2]
//!
//! The folder is scanned into a throwaway index first. Each question is then
//! asked several times and the slowest answer is reported. Fails if any is
//! slower than the target (v1 plan, section 17: opening a folder, changing
//! the sort, or switching a filter takes under 0.2 second). A single try
//! that misses the limit, when the other tries met it, is asked once more.
//! If that try also misses, or more than one try missed, the run still
//! fails. When this run is held to a looser limit, the line still says
//! whether 0.2 second was met.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lightfolder_core::library::Library;
use lightfolder_core::views::{Filter, MediaFilter, Sort, SortBy, View};

const REPEATS: usize = 5;
/// The plan's target for opening a folder, changing the sort, or switching
/// a filter. A build machine may be held to a looser limit.
const PLAN_SECONDS: f64 = 0.2;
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

/// Says how a result stands against the plan's 0.2 second when this run
/// was held to a different limit.
fn against_the_plan(limit: f64, met: bool) -> String {
    if (limit - PLAN_SECONDS).abs() < 0.000_001 {
        format!("against a target of {:.0} ms", PLAN_SECONDS * 1000.0)
    } else {
        format!(
            "against this run's limit of {:.0} ms; the plan's target of {:.0} ms was {} on this machine",
            limit * 1000.0,
            PLAN_SECONDS * 1000.0,
            if met { "met" } else { "NOT met" }
        )
    }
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
            "Every folder, photos only".into(),
            Box::new(|| {
                library
                    .continuous_items(
                        by_name(false),
                        false,
                        Filter {
                            media: MediaFilter::Photos,
                            ..Filter::default()
                        },
                    )
                    .map(|sections| sections.iter().map(|section| section.ids.len()).sum())
                    .map_err(|error| error.to_string())
            }),
        ),
        (
            "Every folder, videos only".into(),
            Box::new(|| {
                library
                    .continuous_items(
                        by_name(false),
                        false,
                        Filter {
                            media: MediaFilter::Videos,
                            ..Filter::default()
                        },
                    )
                    .map(|sections| sections.iter().map(|section| section.ids.len()).sum())
                    .map_err(|error| error.to_string())
            }),
        ),
        (
            "Every folder, starred only".into(),
            Box::new(|| {
                library
                    .continuous_items(
                        by_name(false),
                        false,
                        Filter {
                            starred_only: true,
                            ..Filter::default()
                        },
                    )
                    .map(|sections| sections.iter().map(|section| section.ids.len()).sum())
                    .map_err(|error| error.to_string())
            }),
        ),
        (
            "Every folder, geotagged only".into(),
            Box::new(|| {
                library
                    .continuous_items(
                        by_name(false),
                        false,
                        Filter {
                            geotagged_only: true,
                            ..Filter::default()
                        },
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
        let mut times = Vec::with_capacity(REPEATS);
        for _ in 0..REPEATS {
            let started = Instant::now();
            question()?;
            times.push(started.elapsed().as_secs_f64());
        }
        let slowest = times.iter().copied().fold(0.0, f64::max);
        let fastest = times.iter().copied().fold(f64::MAX, f64::min);
        println!(
            "  {name}: slowest {:.1} ms, fastest {:.1} ms of {REPEATS}",
            slowest * 1000.0,
            fastest * 1000.0
        );
        let judged = slowest_that_counts(&times, target_seconds, || {
            let started = Instant::now();
            question()?;
            Ok(started.elapsed().as_secs_f64())
        })?;
        slowest_overall = slowest_overall.max(judged);
    }

    let met = slowest_overall <= PLAN_SECONDS;
    let words = against_the_plan(target_seconds, met);
    if slowest_overall > target_seconds {
        println!(
            "FAIL: the slowest answer took {:.1} ms, {words}.",
            slowest_overall * 1000.0
        );
        passed = false;
    }
    if passed {
        println!(
            "PASS: slowest answer {:.1} ms, {words}.",
            slowest_overall * 1000.0
        );
    }
    Ok(passed)
}

/// The slowest try that counts against `limit`.
///
/// A build machine sometimes stalls for one try and is fine on the others.
/// When exactly one try missed the limit, that try is asked once more and
/// the new time takes its place. When more than one try missed, nothing is
/// asked again: an answer that is slow every time still fails. The limit
/// itself is unchanged. The same rule is used for sorting in the metadata
/// benchmark.
fn slowest_that_counts(
    times: &[f64],
    limit: f64,
    again: impl FnOnce() -> Result<f64, String>,
) -> Result<f64, String> {
    let mut missed = times.iter().enumerate().filter(|(_, time)| **time > limit);
    let Some((index, stalled)) = missed.next() else {
        return Ok(times.iter().copied().fold(0.0, f64::max));
    };
    if missed.next().is_some() {
        return Ok(times.iter().copied().fold(0.0, f64::max));
    }
    let fresh = again()?;
    println!(
        "  one try took {:.1} ms, past the {:.0} ms limit, and the other tries met it, so that try was asked again and took {:.1} ms",
        stalled * 1000.0,
        limit * 1000.0,
        fresh * 1000.0
    );
    let mut slowest = fresh;
    for (i, time) in times.iter().enumerate() {
        if i != index {
            slowest = slowest.max(*time);
        }
    }
    Ok(slowest)
}

#[cfg(test)]
mod tests {
    use super::slowest_that_counts;

    fn without_asking_again(times: &[f64], limit: f64) -> f64 {
        let mut asked = false;
        let judged = slowest_that_counts(times, limit, || {
            asked = true;
            Ok(0.0)
        })
        .unwrap();
        assert!(!asked, "a try was asked again");
        judged
    }

    #[test]
    fn tries_that_all_meet_the_limit_are_not_asked_again() {
        let judged = without_asking_again(&[0.01, 0.04, 0.02, 0.03, 0.019], 0.2);
        assert!((judged - 0.04).abs() < 1e-9);
    }

    #[test]
    fn one_slow_try_is_asked_again_and_the_new_time_counts() {
        let mut asked = 0;
        let judged = slowest_that_counts(&[0.02, 0.246, 0.03, 0.04, 0.038], 0.2, || {
            asked += 1;
            Ok(0.041)
        })
        .unwrap();
        assert_eq!(asked, 1);
        assert!((judged - 0.041).abs() < 1e-9);
    }

    #[test]
    fn one_slow_try_keeps_a_slower_try_that_already_met_the_limit() {
        let judged = slowest_that_counts(&[0.05, 0.25, 0.03], 0.2, || Ok(0.01)).unwrap();
        assert!((judged - 0.05).abs() < 1e-9);
    }

    #[test]
    fn one_slow_try_whose_repeat_is_also_slow_still_fails() {
        let judged = slowest_that_counts(&[0.02, 0.246, 0.03], 0.2, || Ok(0.3)).unwrap();
        assert!(judged > 0.2);
        assert!((judged - 0.3).abs() < 1e-9);
    }

    #[test]
    fn an_answer_that_is_slow_on_every_try_is_not_asked_again() {
        let judged = without_asking_again(&[0.25, 0.30, 0.22, 0.28, 0.24], 0.2);
        assert!((judged - 0.30).abs() < 1e-9);
    }

    #[test]
    fn two_slow_tries_are_not_treated_as_one_stall() {
        let judged = without_asking_again(&[0.25, 0.04, 0.30, 0.02], 0.2);
        assert!((judged - 0.30).abs() < 1e-9);
    }
}
