//! Measures how long the first scan of a folder takes, using the same code
//! the app uses: listing the folder tree and saving it to a fresh index.
//!
//!     scan-benchmark <folder> [--expect 50000] [--runs 3] [--target-seconds 10]
//!                    [--keep-index <new file>]
//!
//! Fails if any run is slower than the target (v1 plan, section 17: under 10
//! seconds for 50,000 files) or finds a different number of files than
//! expected.
//!
//! Each run uses a fresh throwaway index. `--keep-index` saves the last
//! run's index to a file instead of throwing it away, so the app can be
//! opened on a ready-made library; the automatic build uses this.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lightfolder_core::library::{AddOutcome, Library, ScanSnapshot};

struct Run {
    seconds: f64,
    files: u64,
    folders: usize,
}

fn main() -> ExitCode {
    let mut folder: Option<PathBuf> = None;
    let mut expect: Option<u64> = None;
    let mut runs: u64 = 3;
    let mut target_seconds: f64 = 10.0;
    let mut keep_index: Option<PathBuf> = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = |name: &str| {
            arguments
                .next()
                .map(|value| value.replace(['_', ','], ""))
                .ok_or_else(|| format!("{name} needs a number after it"))
        };
        let bad = |name: &str| format!("{name} needs a number after it");
        let parsed = match argument.as_str() {
            "--expect" => value("--expect")
                .and_then(|value| value.parse().map_err(|_| bad("--expect")))
                .map(|value| expect = Some(value)),
            "--runs" => value("--runs")
                .and_then(|value| value.parse().map_err(|_| bad("--runs")))
                .map(|value| runs = value),
            "--target-seconds" => value("--target-seconds")
                .and_then(|value| value.parse().map_err(|_| bad("--target-seconds")))
                .map(|value| target_seconds = value),
            "--keep-index" => arguments
                .next()
                .map(|path| keep_index = Some(PathBuf::from(path)))
                .ok_or_else(|| "--keep-index needs a file name after it".to_owned()),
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
        return usage("say which folder to scan");
    };
    if let Some(path) = &keep_index
        && path.exists()
    {
        return usage(&format!(
            "{} already exists; --keep-index will not replace a file",
            path.display()
        ));
    }

    println!("Scanning {}", folder.display());
    let mut results = Vec::new();
    let runs = runs.max(1);
    for number in 1..=runs {
        let keep = keep_index.as_deref().filter(|_| number == runs);
        match run(&folder, keep) {
            Ok(result) => {
                println!(
                    "  Run {number}: {} files in {} folders in {:.2} s ({:.0} files per second)",
                    result.files,
                    result.folders,
                    result.seconds,
                    result.files as f64 / result.seconds
                );
                results.push(result);
            }
            Err(message) => {
                eprintln!("error: {message}");
                return ExitCode::FAILURE;
            }
        }
    }

    if let Some(path) = &keep_index {
        println!("Saved the index to {}", path.display());
    }

    let slowest = results.iter().map(|run| run.seconds).fold(0.0, f64::max);
    let files = results[0].files;
    let mut passed = true;
    if results.iter().any(|run| run.files != files) {
        println!("FAIL: the runs did not all find the same number of files.");
        passed = false;
    }
    if let Some(expect) = expect
        && files != expect
    {
        println!("FAIL: found {files} files, expected {expect}.");
        passed = false;
    }
    if slowest > target_seconds {
        println!("FAIL: the slowest run took {slowest:.2} s; the target is {target_seconds} s.");
        passed = false;
    }
    if passed {
        println!(
            "PASS: {files} files, slowest run {slowest:.2} s against a target of {target_seconds} s."
        );
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn usage(problem: &str) -> ExitCode {
    eprintln!("error: {problem}");
    eprintln!(
        "usage: scan-benchmark <folder> [--expect 50000] [--runs 3] [--target-seconds 10] [--keep-index <new file>]"
    );
    ExitCode::FAILURE
}

/// Adds the folder to a brand-new index and times it until the scan is done.
/// The index is then copied to `keep_index`, if given.
fn run(folder: &Path, keep_index: Option<&Path>) -> Result<Run, String> {
    let scratch =
        std::env::temp_dir().join(format!("lightfolder-scan-benchmark-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).map_err(|error| error.to_string())?;

    let outcome = (|| {
        let index_path = scratch.join("index.db");
        let library =
            Library::open(&index_path, Arc::new(|| {})).map_err(|error| error.to_string())?;
        let started = Instant::now();
        match library.add_folder(folder) {
            Ok(AddOutcome::Added { .. }) => {}
            Ok(other) => return Err(format!("unexpected result: {other:?}")),
            Err(error) => return Err(error.to_string()),
        }
        library.wait_for_scans();
        let seconds = started.elapsed().as_secs_f64();

        let snapshot = library.snapshot().map_err(|error| error.to_string())?;
        // Counted straight from the index file, as a check on the app's own totals.
        let indexed: u64 = rusqlite::Connection::open(&index_path)
            .and_then(|index| index.query_row("SELECT count(*) FROM items", [], |row| row.get(0)))
            .map(|count: i64| count as u64)
            .map_err(|error| error.to_string())?;
        let scanned = &snapshot.library_folders[0];
        if let ScanSnapshot::Failed { message } = &scanned.scan {
            return Err(format!("the scan failed: {message}"));
        }
        if indexed != snapshot.total_items {
            return Err(format!(
                "the index holds {indexed} files but the folder counts add up to {}",
                snapshot.total_items
            ));
        }
        let run = Run {
            seconds,
            files: indexed,
            folders: scanned.folders.len(),
        };
        // Wait for the scan thread to let go, so dropping the library closes
        // the index file before the scratch folder is deleted.
        while Arc::strong_count(&library) > 1 {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(run)
    })();

    // The library is closed by now, so the index is complete in one file.
    let outcome = outcome.and_then(|run| {
        if let Some(keep_index) = keep_index {
            if let Some(parent) = keep_index.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            std::fs::copy(scratch.join("index.db"), keep_index)
                .map_err(|error| format!("could not save the index: {error}"))?;
            let saved: u64 = rusqlite::Connection::open(keep_index)
                .and_then(|index| {
                    index.query_row("SELECT count(*) FROM items", [], |row| row.get(0))
                })
                .map(|count: i64| count as u64)
                .map_err(|error| error.to_string())?;
            if saved != run.files {
                return Err(format!(
                    "the saved index holds {saved} files, not the {} that were scanned",
                    run.files
                ));
            }
        }
        Ok(run)
    });

    let _ = std::fs::remove_dir_all(&scratch);
    outcome
}
