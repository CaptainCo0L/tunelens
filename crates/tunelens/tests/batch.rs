//! analyze_all(): many files on several threads, reported as each finishes.

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;
use tunelens::batch::analyze_all;
use tunelens::export::to_value;
use tunelens::library::scan;
use tunelens::measurement::MeasurementSettings;
use tunelens::report::build_report;
use tunelens::toolchain::Toolchain;

fn fixture_paths() -> Option<Vec<PathBuf>> {
    let mut paths: Vec<PathBuf> = scan(common::fixtures()?).collect();
    paths.sort();
    Some(paths)
}

#[test]
fn every_path_is_reported_exactly_once() {
    let Some(paths) = fixture_paths() else { return };
    let mut reported = Vec::new();
    // 0 workers means one per core.
    analyze_all(
        paths.clone(),
        &Toolchain::detect(),
        &Default::default(),
        0,
        &AtomicBool::new(false),
        |path, _| reported.push(path),
    );
    reported.sort();
    assert_eq!(reported, paths);
}

#[test]
fn cancelling_stops_further_reports() {
    let Some(paths) = fixture_paths() else { return };
    let cancel = AtomicBool::new(false);
    let mut reported = 0;
    let settings = Default::default();
    analyze_all(
        paths.clone(),
        &Toolchain::detect(),
        &settings,
        2,
        &cancel,
        |_, _| {
            reported += 1;
            cancel.store(true, Ordering::Relaxed);
        },
    );
    assert!(reported >= 1);
    assert!(
        reported < paths.len(),
        "cancel stopped nothing: {reported} reported"
    );
}

#[test]
fn reports_match_analyzing_each_file_alone() {
    let Some(paths) = fixture_paths() else { return };
    let toolchain = Toolchain::detect();
    let comparable = |report: &tunelens::report::Report| {
        let mut value = to_value(report);
        value["generated_at"] = Value::Null;
        // FFmpeg's messages carry pointer addresses ("[mp3 @ 00000250293c33c0]").
        for problem in value["problems"].as_array_mut().into_iter().flatten() {
            problem["detail"] = Value::Null;
        }
        value
    };
    // Not the default, so this also shows the settings reach every worker.
    let settings = MeasurementSettings {
        true_peak: false,
        ..Default::default()
    };
    let mut compared = 0;
    analyze_all(
        paths,
        &toolchain,
        &settings,
        4,
        &AtomicBool::new(false),
        |path, report| {
            let alone = build_report(&path, &toolchain, &settings, None);
            assert_eq!(
                comparable(&report),
                comparable(&alone),
                "{}",
                path.display()
            );
            compared += 1;
        },
    );
    assert!(compared > 0);
}
