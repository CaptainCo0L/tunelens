//! Session: a library of files analyzed in the background, driven the way a front end drives it.

mod common;

use std::path::Path;
use std::time::Duration;

use tunelens::session::{AnalyzeError, FileState, Session, Status};
use tunelens::toolchain::Toolchain;

const SETTLE: Duration = Duration::from_secs(60);

fn session_on(path: &Path) -> Session {
    let mut session = Session::new(Toolchain::detect());
    session.open(path);
    session.settle(SETTLE);
    session
}

fn state_of(session: &Session, path: &Path) -> Option<FileState> {
    session
        .files()
        .iter()
        .find(|f| f.path == path)
        .map(|f| f.state)
}

#[test]
fn analyzing_a_library_marks_every_file_and_flags_the_broken_ones() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let mut session = session_on(dir);
    session.analyze_all().unwrap();
    session.settle(SETTLE);
    let built = common::recipe_names()
        .into_iter()
        .filter(|n| dir.join(n).exists())
        .count();
    assert_eq!(session.files().len(), built);
    assert!(
        session
            .files()
            .iter()
            .all(|f| f.state != FileState::Pending && f.state != FileState::Analyzing)
    );
    assert_eq!(
        state_of(&session, &dir.join("garbage.mp3")),
        Some(FileState::Problem)
    );
    assert_eq!(
        state_of(&session, &dir.join("tone.flac")),
        Some(FileState::Analyzed)
    );
    assert!(session.report(&dir.join("tone.flac")).is_some());
}

#[test]
fn focusing_a_pending_file_analyzes_it() {
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let mut session = session_on(&path);
    assert_eq!(state_of(&session, &path), Some(FileState::Pending));
    session.focus(&path);
    session.settle(SETTLE);
    assert_eq!(
        session.report(&path).unwrap().audio.codec.as_deref(),
        Some("flac")
    );
}

#[test]
fn files_analyzed_after_turning_true_peak_off_skip_it() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let (tone, isp) = (dir.join("tone.flac"), dir.join("isp.wav"));
    let mut session = session_on(dir);
    assert!(session.settings().true_peak, "on by default");
    session.focus(&tone);
    session.settle(SETTLE);
    session.set_true_peak(false);
    session.analyze_all().unwrap();
    session.settle(SETTLE);
    let true_peak = |path: &Path| {
        let report = session.report(path).unwrap();
        (
            report.signal_settings.true_peak,
            report.loudness.as_ref().unwrap().true_peak_dbtp.is_some(),
        )
    };
    assert_eq!(true_peak(&tone), (true, true), "analyzed before: kept");
    assert_eq!(true_peak(&isp), (false, false));
}

#[test]
fn opening_a_second_library_drops_the_first_scans_results() {
    let Some(tone) = common::fixture("tone.flac") else {
        return;
    };
    let big = tempfile::tempdir().unwrap();
    for n in 0..5_000 {
        std::fs::write(big.path().join(format!("{n:05}.mp3")), b"").unwrap();
    }
    let second = tempfile::tempdir().unwrap();
    std::fs::copy(&tone, second.path().join("only.flac")).unwrap();
    let mut session = Session::new(Toolchain::detect());
    session.open(big.path());
    // Unpolled, the first scan's results queue up; they must not reach the second library.
    std::thread::sleep(Duration::from_millis(200));
    session.open(second.path());
    session.settle(SETTLE);
    let names: Vec<_> = session
        .files()
        .iter()
        .map(|f| f.path.file_name().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["only.flac"]);
}

#[test]
fn analyze_all_mid_batch_is_refused_not_duplicated() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let mut session = session_on(dir);
    session.analyze_all().unwrap();
    assert!(matches!(session.analyze_all(), Err(AnalyzeError::Busy)));
    session.settle(SETTLE);
    assert!(matches!(
        session.analyze_all(),
        Err(AnalyzeError::NothingPending)
    ));
}

#[test]
fn cancel_stops_a_running_batch_and_leaves_nothing_analyzing() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let mut session = session_on(dir);
    session.analyze_all().unwrap();
    session.cancel();
    session.settle(SETTLE);
    let analyzed = session
        .files()
        .iter()
        .filter(|f| matches!(f.state, FileState::Analyzed | FileState::Problem))
        .count();
    assert!(
        analyzed < session.files().len(),
        "cancel stopped nothing: {analyzed} analyzed"
    );
    assert!(
        session
            .files()
            .iter()
            .all(|f| f.state != FileState::Analyzing)
    );
    assert!(!session.busy());
}

#[test]
fn export_writes_strict_json_for_analyzed_files() {
    let Some(path) = common::fixture("tone.mp3") else {
        return;
    };
    let out = tempfile::tempdir().unwrap();
    let mut session = session_on(&path);
    session.focus(&path);
    session.settle(SETTLE);
    let (target, count) = session.export(out.path()).unwrap();
    assert_eq!(count, 1);
    let reports: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(target).unwrap()).unwrap();
    assert_eq!(reports[0]["audio"]["codec"], "mp3");
}

#[test]
fn reports_from_the_previous_library_never_appear() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let other = tempfile::tempdir().unwrap();
    let mut session = session_on(dir);
    session.analyze_all().unwrap();
    // Unpolled, the batch's finished reports queue up while it is cancelled.
    std::thread::sleep(Duration::from_millis(300));
    session.open(other.path());
    session.settle(SETTLE);
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        assert!(session.report(&path).is_none(), "{} leaked", path.display());
    }
    assert_eq!(session.status(), Status::Scanned { files: 0 });
}
