//! Report serialisation to strict JSON.
//!
//! JSON has no infinity, and serde_json silently writes non-finite floats as `null`, which
//! would turn silence's "-inf dBFS" into "unknown". Infinite levels are therefore written as
//! the strings "-inf"/"inf" (NaN as null), matching the Python version's reports.

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::report::Report;

pub const RMS_REFERENCE: &str = "unweighted, full-scale square = 0 dBFS";

/// Replace the non-finite floats that serde_json would turn into null. Works on the typed
/// value because, once serialised, an infinity and a genuine null can't be told apart.
fn level(x: f64) -> Value {
    if x.is_finite() {
        json!(x)
    } else if x.is_nan() {
        Value::Null
    } else if x > 0.0 {
        json!("inf")
    } else {
        json!("-inf")
    }
}

fn opt_level(x: Option<f64>) -> Value {
    x.map_or(Value::Null, level)
}

fn object(value: impl Serialize) -> Map<String, Value> {
    match serde_json::to_value(value).expect("serialisable") {
        Value::Object(map) => map,
        _ => unreachable!("structs serialise to objects"),
    }
}

pub fn to_value(r: &Report) -> Value {
    let signal = r.signal.as_ref().map_or(Value::Null, |s| {
        let mut settings = object(&r.signal_settings);
        settings.insert("rms_reference".into(), json!(RMS_REFERENCE));
        let mut out = Map::new();
        out.insert("settings".into(), Value::Object(settings));
        out.extend(object(s));
        out.insert("sample_peak_dbfs".into(), level(s.sample_peak_dbfs));
        out.insert("rms_dbfs".into(), level(s.rms_dbfs));
        out.insert("crest_factor_db".into(), opt_level(s.crest_factor_db));
        out.insert("channel_balance_db".into(), opt_level(s.channel_balance_db));
        let bands: Vec<Value> = s
            .spectrum_bands
            .iter()
            .map(|&(hz, db)| json!([hz, level(db)]))
            .collect();
        out.insert("spectrum_bands".into(), Value::Array(bands));
        Value::Object(out)
    });
    let loudness = r.loudness.as_ref().map_or(Value::Null, |l| {
        json!({
            "integrated_lufs": opt_level(l.integrated_lufs),
            "loudness_range_lu": level(l.loudness_range_lu),
            "true_peak_dbtp": opt_level(l.true_peak_dbtp),
        })
    });
    json!({
        "schema_version": r.schema_version,
        "tunelens_version": r.tunelens_version,
        "generated_at": r.generated_at,
        "tools": r.tools,
        "file": r.file,
        "audio": r.audio,
        "tags": r.tags,
        "signal": signal,
        "loudness": loudness,
        "observations": r.observations,
        "problems": r.problems,
    })
}

/// One report as a JSON object.
pub fn to_json(report: &Report) -> String {
    serde_json::to_string_pretty(&to_value(report)).expect("serialisable")
}

/// Several reports as a JSON array.
pub fn to_json_array(reports: &[Report]) -> String {
    serde_json::to_string_pretty(&reports.iter().map(to_value).collect::<Vec<_>>())
        .expect("serialisable")
}
