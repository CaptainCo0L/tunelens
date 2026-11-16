//! UI smoke tests: drive the real App headless (ratatui TestBackend) with real fixture files.

#[path = "../../tunelens/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tunelens::toolchain::Toolchain;
use tunelens_cli::app::App;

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
