//! The `tunelens` binary, run as a user or a script would: output, exit codes, JSON shape.

#[path = "../../tunelens/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::process::{Command, Output};

fn tunelens(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tunelens"))
        .args(args)
        .output()
        .expect("run tunelens")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("UTF-8 output")
}

fn arg(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn inspect_shows_what_the_file_is_its_levels_and_observations() {
    let Some(path) = common::fixture("tone.flac") else {
        return;
    };
    let output = tunelens(&["inspect", arg(&path)]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    for expected in [
        "tone.flac",
        "FLAC",
        "24-bit",
        "48 kHz",
        "Sample peak",
        "-6.02 dBFS",
        "-6.0 LUFS",
        "-6.0 dBTP",
        "Content reaches the format's 24 kHz limit.",
        "High-resolution lossless",
        "lossless.high_resolution",
    ] {
        assert!(text.contains(expected), "lacks {expected:?}:\n{text}");
    }
    assert!(text.contains('█'), "meter bars:\n{text}");
    assert!(!text.contains('\x1b'), "no colour when piped:\n{text}");
}

#[test]
fn every_meter_bar_is_the_same_width() {
    let Some(path) = common::fixture("transcoded.flac") else {
        return;
    };
    let text = stdout(&tunelens(&["inspect", arg(&path)]));
    let widths: Vec<usize> = text
        .lines()
        .filter(|l| l.contains('│'))
        .map(|l| l.chars().filter(|c| "█▏▎▍▌▋▊▉·│".contains(*c)).count())
        .collect();
    assert_eq!(widths.len(), 4, "{text}");
    assert!(widths.iter().all(|&w| w == widths[0]), "{widths:?}\n{text}");
}

#[test]
fn json_is_an_object_for_one_file_and_an_array_otherwise() {
    let (Some(dir), Some(tone), Some(mp3)) = (
        common::fixtures(),
        common::fixture("tone.flac"),
        common::fixture("tone.mp3"),
    ) else {
        return;
    };
    let json = |args: &[&str]| -> serde_json::Value {
        let output = tunelens(args);
        assert_eq!(output.status.code(), Some(0));
        serde_json::from_str(&stdout(&output)).expect("strict JSON")
    };
    assert_eq!(
        json(&["inspect", "--json", arg(&tone)])["audio"]["codec"],
        "flac"
    );
    assert_eq!(
        json(&["inspect", "--json", arg(&tone), arg(&mp3)])
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let library = json(&["audit", "--json", arg(dir)]);
    let built = common::recipe_names()
        .into_iter()
        .filter(|n| dir.join(n).exists())
        .count();
    assert_eq!(library.as_array().unwrap().len(), built);
}

#[test]
fn no_true_peak_skips_it_and_says_so() {
    let Some(path) = common::fixture("isp.wav") else {
        return;
    };
    let output = tunelens(&["inspect", "--no-true-peak", arg(&path)]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert!(
        text.lines()
            .any(|l| l.contains("True peak") && l.trim_end().ends_with(" off")),
        "{text}"
    );
    assert!(!text.contains("dBTP"), "{text}");
    assert!(text.contains("LUFS"), "loudness still measured:\n{text}");

    let output = tunelens(&["inspect", "--json", "--no-true-peak", arg(&path)]);
    let data: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("strict JSON");
    assert_eq!(data["loudness"]["true_peak_dbtp"], serde_json::Value::Null);
    assert_eq!(data["signal"]["settings"]["true_peak"], false);
}

#[test]
fn a_missing_path_is_an_error_not_an_empty_result() {
    let output = tunelens(&["inspect", "no/such/file.flac"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("no such file or folder"));
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(
        tunelens(&["audit", arg(empty.path())]).status.code(),
        Some(2)
    );
    assert_eq!(
        tunelens(&["inspect"]).status.code(),
        Some(2),
        "a PATH is required"
    );
}

#[test]
fn audit_summarises_the_library_and_lists_what_needs_attention() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let output = tunelens(&["audit", arg(dir)]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    for expected in ["Codecs", "Sample rates", "Observations", "Needs attention"] {
        assert!(text.contains(expected), "lacks {expected:?}:\n{text}");
    }
    let flagged = |name: &str| {
        text.lines()
            .find(|l| l.contains(name))
            .unwrap_or("")
            .to_owned()
    };
    assert!(flagged("garbage.mp3").contains('!'), "{text}");
    assert!(flagged("clipped.wav").contains("Clipping"), "{text}");
    assert!(
        !text.contains("tone.flac"),
        "clean files aren't listed:\n{text}"
    );
}

#[test]
fn fail_on_sets_the_exit_code_when_a_file_reaches_the_level() {
    let (Some(tone), Some(clipped), Some(garbage)) = (
        common::fixture("tone.flac"),
        common::fixture("clipped.wav"),
        common::fixture("garbage.mp3"),
    ) else {
        return;
    };
    let code = |level: &str, path: &Path| {
        tunelens(&["inspect", "--fail-on", level, arg(path)])
            .status
            .code()
    };
    assert_eq!(code("warning", &tone), Some(0));
    assert_eq!(code("warning", &clipped), Some(1));
    assert_eq!(code("problem", &clipped), Some(0));
    assert_eq!(code("problem", &garbage), Some(1));
    assert_eq!(code("warning", &garbage), Some(1));
    assert_eq!(
        code("sometimes", &tone),
        Some(2),
        "an unknown level is a usage error"
    );
}

#[test]
fn control_characters_in_tags_are_neutralised() {
    let Some(source) = common::fixture("tone.flac") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let hostile = dir.path().join("hostile.flac");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i", arg(&source), "-c", "copy"])
        .args(["-metadata", "title=Bad\x1b[31mRed\x07Bell", arg(&hostile)])
        .status()
        .unwrap();
    assert!(status.success());
    let text = stdout(&tunelens(&["inspect", arg(&hostile)]));
    assert!(
        !text.contains('\x1b') && !text.contains('\x07'),
        "raw control characters reached the terminal"
    );
    // Shown, not silently dropped: an inspector should reveal that the tag holds them.
    assert!(text.contains("Bad\u{FFFD}[31mRed\u{FFFD}Bell"), "{text}");
}

#[test]
fn colour_can_be_forced_for_pagers() {
    let Some(path) = common::fixture("clipped.wav") else {
        return;
    };
    let text = stdout(&tunelens(&["inspect", "--color", "always", arg(&path)]));
    // The warning's tag in amber, bold: what a terminal would show.
    assert!(text.contains("\x1b[1;38;2;227;179;65mwarning"), "{text:?}");
    let plain = stdout(&tunelens(&["inspect", "--color", "never", arg(&path)]));
    assert!(!plain.contains('\x1b'));
}
