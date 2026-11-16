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

/// Whether an element with this selector has been drawn in this window. GPUI never clears
/// its debug bounds between frames, so this means "ever drawn here": a test that changes
/// what's shown checks the new thing in a fresh window, and only asserts absence of things
/// that were never on screen.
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

/// Click the element drawn with this selector, as a user would.
fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} not drawn"));
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
}

#[test]
fn each_tab_shows_its_part_of_the_report() {
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let tabs: [(&'static str, &[&'static str]); 3] = [
        (
            "tab Details",
            &["section File", "row Extension matches", "row Cutoff"],
        ),
        ("tab Tags", &["row Title", "section Artwork"]),
        (
            "tab Observations",
            &["observation lossless.high_resolution"],
        ),
    ];
    for (tab, expected) in tabs {
        let (_, cx) = window_on(&path);
        for &selector in expected {
            assert!(
                !drawn(cx, selector),
                "{selector} shows before {tab} is open"
            );
        }
        click(cx, tab);
        for &selector in expected {
            assert!(drawn(cx, selector), "{tab}: {selector} not drawn");
        }
    }
}

#[test]
fn raw_tags_and_the_audit_cover_what_the_file_and_library_hold() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let (_, cx) = window_on(dir);
    click(cx, "file tagged.wav");
    view_settle(cx);
    click(cx, "tab Raw tags");
    assert!(drawn(cx, "raw tags"));
    click(cx, "tab Audit");
    assert!(drawn(cx, "audit Codecs"));
    assert!(drawn(cx, "audit Sample rates"));
}

/// Let the background analysis a click started finish.
fn view_settle(cx: &mut VisualTestContext) {
    let view = cx
        .update(|window, _| window.root::<Workspace>())
        .flatten()
        .expect("a Workspace window");
    view.update(cx, |workspace, cx| workspace.settle(SETTLE, cx));
    cx.run_until_parked();
}

#[test]
fn analyze_all_marks_every_file_with_what_it_needs() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let (_, cx) = window_on(dir);
    assert!(!drawn(cx, "marker ! garbage.mp3"));
    click(cx, "button Analyze all");
    view_settle(cx);
    assert!(drawn(cx, "marker ! garbage.mp3"));
    assert!(drawn(cx, "marker ▲ clipped.wav"));
    assert!(drawn(cx, "marker ✓ tone.flac"));
    // The dialogs can't run headless (GPUI's test platform has no file dialog); they and
    // drag and drop all call the same `open` the other tests use.
    assert!(drawn(cx, "button Open folder"));
    assert!(drawn(cx, "button Open file"));
}

/// A selector built at run time; debug_bounds wants a `&'static str`.
fn selector(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

#[test]
fn the_filter_narrows_the_library_and_escape_clears_it() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let total = common::recipe_names()
        .into_iter()
        .filter(|n| dir.join(n).exists())
        .count();
    let (_, cx) = window_on(dir);
    click(cx, "filter");
    cx.simulate_input("noise");
    cx.run_until_parked();
    assert!(
        drawn(cx, selector(format!("count 2 of {total}"))),
        "noise.flac and noise_128k.mp3"
    );
    // Esc empties the box: without it, the next word would extend "noise" and match nothing.
    cx.simulate_keystrokes("escape");
    cx.simulate_input("tone");
    cx.run_until_parked();
    assert!(
        drawn(cx, selector(format!("count 5 of {total}"))),
        "the five tone.* files"
    );
}
