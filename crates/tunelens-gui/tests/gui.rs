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

#[test]
fn turning_true_peak_off_skips_it_in_files_analyzed_after() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let (_, cx) = window_on(dir);
    assert!(drawn(cx, "toggle True peak on"));
    click(cx, "button True peak");
    assert!(drawn(cx, "toggle True peak off"));
    assert!(drawn(
        cx,
        "status True peak off: files analyzed from now on skip it, about twice as fast."
    ));
    click(cx, "button Analyze all");
    view_settle(cx);
    click(cx, "file isp.wav");
    assert!(drawn(cx, "meter True peak Mute"));
    assert!(!drawn(cx, "meter True peak Over"));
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

// ---------- export ----------

#[test]
fn export_saves_the_analyzed_reports_and_says_where() {
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let out = tempfile::tempdir().unwrap();
    let (view, cx) = window_on(&path);
    assert!(drawn(cx, "button Export"));
    view.update(cx, |workspace, cx| workspace.export_to(out.path(), cx));
    cx.run_until_parked();
    let saved: Vec<_> = std::fs::read_dir(out.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(saved.len(), 1, "one report file");
    let json = std::fs::read_to_string(&saved[0]).unwrap();
    assert!(json.contains("tone.flac"));
    assert!(drawn(
        cx,
        selector(format!("status Saved 1 report to {}", saved[0].display()))
    ));
}

#[test]
fn export_with_nothing_analyzed_says_so_and_writes_nothing() {
    let Some(_) = common::fixtures() else {
        return;
    };
    let empty = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let (view, cx) = window_on(empty.path());
    view.update(cx, |workspace, cx| workspace.export_to(out.path(), cx));
    cx.run_until_parked();
    assert!(drawn(
        cx,
        "status Nothing analyzed yet, so there's nothing to export."
    ));
    assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
}

// ---------- keyboard ----------

#[test]
fn number_keys_switch_tabs() {
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let (_, cx) = window_on(&path);
    assert!(!drawn(cx, "section File"));
    cx.simulate_keystrokes("2");
    cx.run_until_parked();
    assert!(drawn(cx, "section File"), "2 opens Details");
    cx.simulate_keystrokes("4");
    cx.run_until_parked();
    assert!(
        drawn(cx, "observation lossless.high_resolution"),
        "4 opens Observations"
    );
}

#[test]
fn down_selects_and_analyzes_the_next_file() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let second = tunelens::library::scan(dir)
        .nth(1)
        .expect("two fixtures")
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let headline = selector(format!("headline {second}"));
    let (_, cx) = window_on(dir);
    assert!(!drawn(cx, headline));
    cx.simulate_keystrokes("down");
    view_settle(cx);
    assert!(drawn(cx, headline), "{second} shown after Down");
}

#[test]
fn r_analyzes_everything() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let (_, cx) = window_on(dir);
    assert!(!drawn(cx, "marker ! garbage.mp3"));
    cx.simulate_keystrokes("r");
    view_settle(cx);
    assert!(drawn(cx, "marker ! garbage.mp3"));
}

#[test]
fn slash_focuses_the_filter_and_typed_letters_go_into_it() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let names: Vec<String> = tunelens::library::scan(dir)
        .map(|p| p.file_name().unwrap().to_string_lossy().to_lowercase())
        .collect();
    let (_, cx) = window_on(dir);
    // "r" and "2" are shortcuts outside the filter; inside it they are text.
    cx.simulate_keystrokes("/ r 2");
    cx.run_until_parked();
    let matching = names.iter().filter(|n| n.contains("r2")).count();
    assert!(
        drawn(cx, selector(format!("count {matching} of {}", names.len()))),
        "the filter holds \"r2\""
    );
    assert!(!drawn(cx, "section File"), "2 didn't switch tabs");
}

// ---------- focus and keyboard reach (UI standards) ----------

#[test]
fn tab_walks_the_controls_and_shows_where_focus_is() {
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let (_, cx) = window_on(&path);
    assert!(!drawn(cx, "focus Open folder"), "no ring before Tab");
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert!(drawn(cx, "focus Open folder"));
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert!(drawn(cx, "focus Open file"));
}

#[test]
fn space_on_the_focused_switch_flips_it() {
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let (_, cx) = window_on(&path);
    // Open folder, Open file, Export, True peak.
    cx.simulate_keystrokes("tab tab tab tab");
    cx.run_until_parked();
    assert!(drawn(cx, "focus True peak"));
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    assert!(drawn(cx, "toggle True peak off"));
}

#[test]
fn t_toggles_true_peak() {
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let (_, cx) = window_on(&path);
    cx.simulate_keystrokes("t");
    cx.run_until_parked();
    assert!(drawn(cx, "toggle True peak off"));
}

#[test]
fn arrows_move_between_tabs_once_the_tab_row_has_focus() {
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let (_, cx) = window_on(&path);
    // Open folder, Open file, Export, True peak, Analyze all, filter, library, tabs.
    cx.simulate_keystrokes("tab tab tab tab tab tab tab tab");
    cx.run_until_parked();
    assert!(drawn(cx, "focus tab Overview"));
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    assert!(drawn(cx, "section File"), "Right opens Details");
    assert!(drawn(cx, "selected tab Details"));
}

#[test]
fn the_selected_row_has_an_edge_not_only_a_fill() {
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let (_, cx) = window_on(&path);
    assert!(drawn(cx, "select edge tone.flac"));
}
