//! Smoke tests: the real Workspace in a headless GPUI window, on real fixture files. They
//! check what is drawn (elements found by their debug selectors), not internals; behaviour is
//! covered at Session and present.

#[path = "../../tunelens/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext};
use tunelens::toolchain::Toolchain;
use tunelens_gui::Workspace;

const SETTLE: Duration = Duration::from_secs(60);

/// A window showing `path`, with everything in the background finished.
fn window_on(path: &Path) -> (Entity<Workspace>, &'static mut VisualTestContext) {
    let cx: &'static mut TestAppContext = Box::leak(Box::new(TestAppContext::single()));
    cx.update(tunelens_gui::init);
    let (view, cx) =
        cx.add_window_view(|window, cx| Workspace::new(Toolchain::detect(), window, cx));
    view.update_in(cx, |workspace, window, cx| {
        workspace.open(path, window, cx);
        workspace.settle(SETTLE, cx);
    });
    cx.run_until_parked();
    (view, cx)
}

fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

#[test]
fn opening_a_library_lists_its_files() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let (_, cx) = window_on(dir);
    for file in ["file tone.flac", "file garbage.mp3", "file aac.m4a"] {
        assert!(drawn(cx, file), "{file} not drawn");
    }
    assert!(!drawn(cx, "file missing.flac"));
}

#[test]
fn the_overview_shows_the_headline_and_meters_in_their_zones() {
    let Some(path) = common::fixture("clipped.wav") else {
        return;
    };
    let (_, cx) = window_on(&path);
    assert!(drawn(cx, "headline clipped.wav"));
    assert!(drawn(cx, "fact PCM"));
    assert!(drawn(cx, "fact 16-bit"));
    // Sample peak at 0.00 dBFS sits in the amber zone; RMS -1.5 too; nothing over.
    assert!(drawn(cx, "meter Sample peak Caution"));
    assert!(drawn(cx, "meter RMS Caution"));
    assert!(!drawn(cx, "meter Sample peak Over"));
    assert!(drawn(cx, "note Full-scale run Caution"));
}

#[test]
fn an_unreadable_file_says_so_instead_of_drawing_meters() {
    let Some(path) = common::fixture("garbage.mp3") else {
        return;
    };
    let (_, cx) = window_on(&path);
    assert!(drawn(cx, "headline garbage.mp3"));
    assert!(drawn(cx, "headline warning"));
    assert!(drawn(cx, "not measured"));
    assert!(!drawn(cx, "meter Sample peak Signal"));
}

#[test]
fn the_spectrum_marks_where_content_stops() {
    let Some(path) = common::fixture("transcoded.flac") else {
        return;
    };
    let (_, cx) = window_on(&path);
    assert!(drawn(cx, "spectrum"));
    assert!(drawn(cx, "cutoff marker"));
    assert!(drawn(cx, "axis 2k"));
    assert!(drawn(cx, "spectrum note"));
}

#[test]
fn a_full_band_spectrum_has_no_marker() {
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let (_, cx) = window_on(&path);
    assert!(drawn(cx, "spectrum"));
    assert!(!drawn(cx, "cutoff marker"));
}
