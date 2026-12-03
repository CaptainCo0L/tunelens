//! End to end: real file -> build_report() -> JSON. Includes the comparison against the
//! Python version's reports in tests/golden/.

mod common;

use std::sync::atomic::AtomicBool;

use serde_json::Value;
use tunelens::export::{to_json, to_value};
use tunelens::measurement::MeasurementSettings;
use tunelens::report::build_report;
use tunelens::toolchain::Toolchain;

macro_rules! fixture_or_skip {
    ($name:expr) => {
        match common::fixture($name) {
            Some(path) => path,
            None => {
                eprintln!("skipped: fixture {} unavailable", $name);
                return;
            }
        }
    };
}

fn report_json(name: &str) -> Option<Value> {
    let path = common::fixture(name)?;
    let report = build_report(&path, &Toolchain::detect(), &Default::default(), None);
    // Through the text form: proves the export is strict JSON that parses back.
    Some(serde_json::from_str(&to_json(&report)).expect("strict JSON"))
}

fn approx(actual: &Value, expected: f64, tolerance: f64) {
    let actual = actual
        .as_f64()
        .unwrap_or_else(|| panic!("{actual} is not a number"));
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not {expected} ± {tolerance}"
    );
}

fn rules(data: &Value) -> Vec<&str> {
    data["observations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["rule"].as_str().unwrap())
        .collect()
}

fn observation<'a>(data: &'a Value, rule: &str) -> &'a Value {
    let all = data["observations"].as_array().unwrap();
    all.iter()
        .find(|o| o["rule"] == rule)
        .unwrap_or_else(|| panic!("no {rule} in {:?}", rules(data)))
}

#[test]
fn flac_report_measures_the_decoded_half_scale_sine() {
    let Some(data) = report_json("tone.flac") else {
        return;
    };
    approx(&data["signal"]["sample_peak_dbfs"], -6.02, 0.01);
    approx(&data["signal"]["rms_dbfs"], -9.03, 0.01);
    assert_eq!(data["signal"]["decoded_frames"], 96_000);
}

#[test]
fn report_carries_schema_app_and_tool_versions() {
    let Some(data) = report_json("tone.flac") else {
        return;
    };
    assert_eq!(data["schema_version"], "1.2");
    assert_eq!(data["tunelens_version"], env!("CARGO_PKG_VERSION"));
    assert!(data["generated_at"].as_str().unwrap().ends_with('Z'));
    for tool in ["ffmpeg", "ffprobe", "lofty"] {
        assert!(data["tools"][tool].is_string(), "{tool} version");
    }
    assert_eq!(
        data["signal"]["settings"]["full_scale_threshold_dbfs"],
        -0.1
    );
    assert_eq!(data["signal"]["settings"]["true_peak"], true);
}

#[test]
fn clipped_wav_gets_a_full_scale_runs_warning() {
    let Some(data) = report_json("clipped.wav") else {
        return;
    };
    assert_eq!(
        observation(&data, "signal.full_scale_runs")["severity"],
        "warning"
    );
}

#[test]
fn digital_silence_exports_as_valid_json_with_infinite_levels_as_strings() {
    let Some(data) = report_json("silence.wav") else {
        return;
    };
    assert_eq!(data["signal"]["sample_peak_dbfs"], "-inf");
    assert_eq!(data["signal"]["crest_factor_db"], Value::Null);
    assert_eq!(data["loudness"]["integrated_lufs"], Value::Null); // below the -70 LUFS gate
    assert_eq!(data["loudness"]["true_peak_dbtp"], "-inf");
    assert_eq!(data["problems"], serde_json::json!([])); // a channel-layout warning is not a problem
    assert!(rules(&data).contains(&"signal.silent"));
}

#[test]
fn unreadable_file_gives_a_report_of_problems_not_a_panic() {
    let Some(data) = report_json("garbage.mp3") else {
        return;
    };
    assert_eq!(data["signal"], Value::Null);
    let stages: Vec<&str> = data["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["stage"].as_str().unwrap())
        .collect();
    assert!(
        stages.contains(&"inspect") && stages.contains(&"decode"),
        "{stages:?}"
    );
}

#[test]
fn missing_ffmpeg_skips_signal_but_keeps_inspection() {
    let path = fixture_or_skip!("tone.flac");
    let detected = Toolchain::detect();
    let no_ffmpeg = Toolchain::new(detected.ffprobe.clone(), None);
    let data = to_value(&build_report(&path, &no_ffmpeg, &Default::default(), None));
    assert_eq!(data["audio"]["codec"], "flac");
    assert_eq!(data["signal"], Value::Null);
    assert_eq!(data["problems"][0]["stage"], "toolchain");
    assert_eq!(data["problems"].as_array().unwrap().len(), 1);
}

#[test]
fn cancelled_analysis_records_a_decode_problem() {
    let path = fixture_or_skip!("tone.flac");
    let cancel = AtomicBool::new(true);
    let data = to_value(&build_report(
        &path,
        &Toolchain::detect(),
        &Default::default(),
        Some(&cancel),
    ));
    assert_eq!(data["signal"], Value::Null);
    let messages: Vec<&str> = data["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["message"].as_str().unwrap())
        .collect();
    assert_eq!(messages, ["Analysis cancelled"]);
}

#[test]
fn source_file_is_byte_identical_after_analysis() {
    let path = fixture_or_skip!("with_art.mp3");
    let before = std::fs::read(&path).unwrap();
    build_report(&path, &Toolchain::detect(), &Default::default(), None);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn damaged_frames_keep_measurements_but_record_the_decoder_errors() {
    let Some(data) = report_json("damaged.flac") else {
        return;
    };
    assert!(data["signal"].is_object());
    let problems = data["problems"].as_array().unwrap();
    let decode: Vec<_> = problems.iter().filter(|p| p["stage"] == "decode").collect();
    assert_eq!(decode.len(), 1);
    assert_eq!(
        decode[0]["message"],
        "Decoder reported errors; measurements include concealed audio"
    );
    assert!(
        decode[0]["detail"]
            .as_str()
            .unwrap()
            .contains("Invalid data")
    );
}

#[test]
fn truncated_file_is_flagged_by_its_decoded_length() {
    let Some(data) = report_json("truncated.flac") else {
        return;
    };
    let obs = observation(&data, "file.decoded_length_mismatch");
    assert_eq!(obs["severity"], "warning");
    assert_eq!(obs["observed"]["declared_seconds"], 2.0);
    approx(&obs["observed"]["decoded_seconds"], 0.94, 0.1);
}

#[test]
fn half_scale_stereo_sine_measures_minus_6_lufs_and_minus_6_dbtp() {
    // BS.1770: a stereo 1 kHz sine's integrated loudness equals its peak level in dBFS.
    let Some(data) = report_json("tone.flac") else {
        return;
    };
    approx(&data["loudness"]["integrated_lufs"], -6.0, 0.1);
    approx(&data["loudness"]["true_peak_dbtp"], -6.0, 0.1);
    approx(&data["loudness"]["loudness_range_lu"], 0.0, 0.1);
}

#[test]
fn true_peak_finds_the_inter_sample_peak_the_samples_miss() {
    let Some(data) = report_json("isp.wav") else {
        return;
    };
    approx(&data["signal"]["sample_peak_dbfs"], 0.0, 0.01);
    approx(&data["loudness"]["true_peak_dbtp"], 3.01, 0.15); // ebur128 prints 0.1 dB
    assert_eq!(
        observation(&data, "signal.true_peak_over")["severity"],
        "warning"
    );
}

#[test]
fn true_peak_off_skips_only_the_true_peak() {
    let Some(path) = common::fixture("isp.wav") else {
        return;
    };
    let settings = MeasurementSettings {
        true_peak: false,
        ..Default::default()
    };
    let report = build_report(&path, &Toolchain::detect(), &settings, None);
    let data: Value = serde_json::from_str(&to_json(&report)).expect("strict JSON");
    assert_eq!(data["signal"]["settings"]["true_peak"], false);
    assert_eq!(data["loudness"]["true_peak_dbtp"], Value::Null);
    assert!(data["loudness"]["integrated_lufs"].is_number());
    assert!(data["loudness"]["loudness_range_lu"].is_number());
    assert!(!rules(&data).contains(&"signal.true_peak_over"));
    assert!(report.problems.is_empty(), "{:?}", report.problems);
}

#[test]
fn spectral_cutoff_on_real_encodes() {
    for (name, cut, observed) in [
        ("noise.flac", false, false),
        ("noise_128k.mp3", true, false),
        ("transcoded.flac", true, true),
    ] {
        let Some(data) = report_json(name) else {
            continue;
        };
        let cutoff = &data["signal"]["spectral_cutoff_hz"];
        if cut {
            let hz = cutoff
                .as_f64()
                .unwrap_or_else(|| panic!("{name}: no cutoff"));
            assert!((14_000.0..20_000.0).contains(&hz), "{name}: {hz}");
        } else {
            assert_eq!(cutoff, &Value::Null, "{name}");
        }
        assert_eq!(
            rules(&data).contains(&"signal.spectral_cutoff"),
            observed,
            "{name}"
        );
    }
}

#[test]
fn every_generated_format_decodes_to_the_half_scale_sine() {
    for f in common::FORMATS {
        let Some(data) = report_json(f.name) else {
            continue;
        };
        assert_eq!(data["problems"], serde_json::json!([]), "{}", f.name);
        // Lossless must be exact; lossy codecs may move the peak a little.
        approx(
            &data["signal"]["sample_peak_dbfs"],
            -6.02,
            if f.lossless { 0.01 } else { 0.5 },
        );
    }
}

// ---------- the reference comparison ----------

/// Paths whose values legitimately differ from the Python reports.
fn ignored(path: &str) -> bool {
    matches!(
        path,
        "tunelens_version" | "generated_at" | "tools" | "file.path" | "tags.raw"
        // Schema 1.2 added the true peak setting; the Python reports are 1.1.
        | "schema_version" | "signal.settings.true_peak"
    ) || path.ends_with(".detail") // tool stderr text, compared by the targeted tests instead
}

fn tolerance(path: &str) -> f64 {
    if path.ends_with("bitrate_bps") {
        1.0 // Python rounds half-to-even, Rust half-away-from-zero
    } else {
        1e-6
    }
}

fn compare(path: &str, actual: &Value, expected: &Value, out: &mut Vec<String>) {
    if ignored(path) {
        return;
    }
    match (actual, expected) {
        (Value::Number(a), Value::Number(e)) => {
            let (a, e) = (a.as_f64().unwrap(), e.as_f64().unwrap());
            if (a - e).abs() > tolerance(path) {
                out.push(format!("{path}: {a} != {e}"));
            }
        }
        (Value::Array(a), Value::Array(e)) if a.len() == e.len() => {
            for (n, (a, e)) in a.iter().zip(e).enumerate() {
                compare(&format!("{path}[{n}]"), a, e, out);
            }
        }
        (Value::Object(a), Value::Object(e)) => {
            for key in a
                .keys()
                .chain(e.keys())
                .collect::<std::collections::BTreeSet<_>>()
            {
                let child = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                compare(
                    &child,
                    a.get(key).unwrap_or(&Value::Null),
                    e.get(key).unwrap_or(&Value::Null),
                    out,
                );
            }
        }
        (a, e) if a == e => {}
        (a, e) => out.push(format!("{path}: {a} != {e}")),
    }
}

#[test]
fn reports_match_the_python_reference_for_every_fixture() {
    let golden_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let mut differences = Vec::new();
    let mut compared = 0;
    for name in common::recipe_names() {
        let Some(actual) = report_json(name) else {
            continue;
        };
        let golden = std::fs::read_to_string(golden_dir.join(format!("{name}.json"))).unwrap();
        let expected: Value = serde_json::from_str(&golden).unwrap();
        let mut found = Vec::new();
        compare("", &actual, &expected, &mut found);
        differences.extend(found.into_iter().map(|d| format!("{name}: {d}")));
        compared += 1;
    }
    assert!(compared > 0, "no fixtures compared");
    assert!(
        differences.is_empty(),
        "{} differences:\n{}",
        differences.len(),
        differences.join("\n")
    );
}
