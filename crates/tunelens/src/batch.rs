//! Analyze many files at once, one worker thread per core.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::thread;

use crate::measurement::MeasurementSettings;
use crate::report::{Report, build_report};
use crate::toolchain::Toolchain;

/// Analyze `paths` on up to `workers` threads (0 means one per core), calling `on_report` on
/// the calling thread as each file finishes, in completion order. Blocks until every file is
/// reported or `cancel` is set: then the files not yet started are skipped, the ones under
/// way stop mid-file, and neither is reported.
pub fn analyze_all(
    paths: Vec<PathBuf>,
    toolchain: &Toolchain,
    settings: &MeasurementSettings,
    workers: usize,
    cancel: &AtomicBool,
    mut on_report: impl FnMut(PathBuf, Report),
) {
    let workers = match workers {
        0 => thread::available_parallelism().map_or(2, usize::from),
        n => n,
    }
    .min(paths.len());
    let next = AtomicUsize::new(0);
    let (tx, rx) = channel();
    thread::scope(|scope| {
        for _ in 0..workers {
            let (tx, paths, next) = (tx.clone(), &paths, &next);
            scope.spawn(move || {
                while let Some(path) = paths.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    let report = build_report(path, toolchain, settings, Some(cancel));
                    if cancel.load(Ordering::Relaxed) || tx.send((path.clone(), report)).is_err() {
                        return;
                    }
                }
            });
        }
        drop(tx); // the loop below ends when the last worker hangs up
        for (path, report) in rx {
            on_report(path, report);
        }
    });
}
