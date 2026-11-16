//! UI smoke tests: drive the real App headless (ratatui TestBackend) with real fixture files.

#[path = "../../tunelens/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tunelens::toolchain::Toolchain;
use tunelens_cli::app::{App, FileState};

const SETTLE: Duration = Duration::from_secs(60);

fn press(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

/// The whole screen as text, one line per row.
fn screen(app: &mut App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(140, 60)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn app_on(path: &Path) -> App {
    let mut app = App::new(Toolchain::detect(), Some(path.to_path_buf()));
    app.settle(SETTLE);
    app
}

#[test]
fn analyzing_a_library_marks_every_file_and_flags_the_broken_ones() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let mut app = app_on(dir);
    press(&mut app, KeyCode::Char('r'));
    app.settle(SETTLE);
    let built = common::recipe_names()
        .into_iter()
        .filter(|n| dir.join(n).exists())
        .count();
    assert_eq!(app.files().len(), built);
    assert!(
        app.files()
            .iter()
            .all(|f| f.state != FileState::Pending && f.state != FileState::Analyzing)
    );
    assert_eq!(
        app.state_of(&dir.join("garbage.mp3")),
        Some(FileState::Problem)
    );
    assert_eq!(
        app.state_of(&dir.join("tone.flac")),
        Some(FileState::Analyzed)
    );
}

#[test]
fn selecting_a_file_shows_its_report_in_every_tab() {
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let mut app = app_on(&path);
    // Overview: what the file is, the meter bridge, the spectrum, the observations.
    let overview = screen(&mut app);
    for expected in [
        "FLAC",
        "24-bit",
        "48 kHz",
        "-6.02 dBFS",
        "-6.0 LUFS",
        "-6.0 dBTP",
    ] {
        assert!(
            overview.contains(expected),
            "Overview lacks {expected:?}:\n{overview}"
        );
    }
    assert!(overview.contains('█'), "meter and spectrum bars");
    assert!(overview.contains("High-resolution lossless"), "{overview}");
    // Details: every property and measurement.
    press(&mut app, KeyCode::Char('2'));
    let details = screen(&mut app);
    for expected in [
        "Extension matches",
        "none below Nyquist",
        "1.000",
        "-9.03 dBFS",
    ] {
        assert!(
            details.contains(expected),
            "Details lacks {expected:?}:\n{details}"
        );
    }
    // Observations: the rule ID stays visible next to its plain-language title.
    press(&mut app, KeyCode::Char('4'));
    assert!(screen(&mut app).contains("lossless.high_resolution"));
}

#[test]
fn control_characters_in_tags_are_neutralised() {
    let Some(source) = common::fixture("tone.flac") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let hostile = dir.path().join("hostile.flac");
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-i",
            source.to_str().unwrap(),
            "-c",
            "copy",
        ])
        .args([
            "-metadata",
            "title=Bad\x1b[31mRed\x07Bell",
            hostile.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success());
    let mut app = app_on(&hostile);
    press(&mut app, KeyCode::Char('3')); // Tags
    let tags = screen(&mut app);
    assert!(
        !tags.contains('\x1b') && !tags.contains('\x07'),
        "raw control characters reached the screen"
    );
    // Shown, not silently dropped: an inspector should reveal that the tag holds them.
    assert!(tags.contains("Bad\u{FFFD}[31mRed\u{FFFD}Bell"), "{tags}");
}

#[test]
fn key_releases_are_ignored() {
    // Windows terminals report a release for every press; acting on both doubles every key.
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let mut app = app_on(&path);
    let mut release = KeyEvent::new(KeyCode::Char('4'), KeyModifiers::NONE);
    release.kind = crossterm::event::KeyEventKind::Release;
    app.handle_key(release);
    assert!(
        screen(&mut app).contains("Levels"),
        "still on the Overview tab"
    );
}

#[test]
fn export_writes_strict_json_for_analyzed_files() {
    let Some(path) = common::fixture("tone.mp3") else {
        return;
    };
    let out = tempfile::tempdir().unwrap();
    let mut app = app_on(&path);
    app.set_export_dir(out.path());
    press(&mut app, KeyCode::Char('e'));
    let exported: Vec<_> = std::fs::read_dir(out.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(exported.len(), 1);
    let reports: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&exported[0]).unwrap()).unwrap();
    assert_eq!(reports[0]["audio"]["codec"], "mp3");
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
    let mut app = App::new(Toolchain::detect(), None);
    app.open(big.path());
    while app.files().is_empty() {
        app.pump(Duration::from_millis(5)); // the first scan is running and has delivered a batch
    }
    app.open(second.path());
    app.settle(SETTLE);
    let names: Vec<_> = app
        .files()
        .iter()
        .map(|f| f.path.file_name().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["only.flac"]);
}

#[test]
fn pressing_analyze_again_mid_batch_is_refused_not_duplicated() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let mut app = app_on(dir);
    press(&mut app, KeyCode::Char('r'));
    press(&mut app, KeyCode::Char('r'));
    assert!(
        app.notice()
            .is_some_and(|n| n.contains("Already analyzing")),
        "{:?}",
        app.notice()
    );
    app.settle(SETTLE);
}

#[test]
fn escape_cancels_a_running_batch() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let mut app = app_on(dir);
    press(&mut app, KeyCode::Char('r'));
    press(&mut app, KeyCode::Esc);
    app.settle(SETTLE);
    let analyzed = app
        .files()
        .iter()
        .filter(|f| matches!(f.state, FileState::Analyzed | FileState::Problem))
        .count();
    assert!(
        analyzed < app.files().len(),
        "Esc stopped nothing: {analyzed} analyzed"
    );
    assert!(app.files().iter().all(|f| f.state != FileState::Analyzing));
}

#[test]
fn filter_narrows_the_library_and_escape_clears_it() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let mut app = app_on(dir);
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "noise");
    let filtered = screen(&mut app);
    assert!(
        filtered.contains("noise.flac") && !filtered.contains("tone.flac"),
        "{filtered}"
    );
    press(&mut app, KeyCode::Esc);
    assert!(screen(&mut app).contains("tone.flac"));
}
