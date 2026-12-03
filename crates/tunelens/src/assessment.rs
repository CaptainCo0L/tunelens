//! assess(): turn measurements into observations using named, documented rules.
//!
//! Pure: no I/O. Observations, never a score (ADR 0001). A rule may say `warning` only when
//! its measurement is unambiguous; spectral heuristics stay `info` at most.

use serde::Serialize;
use serde_json::{Value, json};

use crate::measurement::{Loudness, SignalMeasurements};
use crate::model::Inspection;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Observation {
    pub rule: &'static str,
    pub observed: serde_json::Map<String, Value>,
    pub why_it_matters: String,
    pub limitations: Vec<String>,
    /// "info" or "warning"; None when no severity is defensible.
    pub severity: Option<&'static str>,
}

type Rule = fn(&Inspection, Option<&SignalMeasurements>, Option<&Loudness>) -> Option<Observation>;

fn observation(
    rule: &'static str,
    observed: Value,
    why_it_matters: &str,
    limitations: &[&str],
    severity: &'static str,
) -> Option<Observation> {
    let Value::Object(observed) = observed else {
        unreachable!("observed is always an object")
    };
    Some(Observation {
        rule,
        observed,
        why_it_matters: why_it_matters.to_owned(),
        limitations: limitations.iter().map(|&l| l.to_owned()).collect(),
        severity: Some(severity),
    })
}

fn round(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale
}

/// Bitrates below these (bits/s) are low for the codec. Rough community norms, not standards.
const LOW_BITRATE_BPS: &[(&str, u64)] = &[
    ("mp3", 192_000),
    ("aac", 128_000),
    ("vorbis", 128_000),
    ("opus", 96_000),
];
const FULL_SCALE_RUN_SAMPLES: u64 = 4;
/// Well above MP3/AAC encoder delay and padding (~0.03 s).
const LENGTH_TOLERANCE_S: f64 = 0.25;
const DC_OFFSET_LIMIT: f64 = 0.01; // -40 dBFS
const MONO_CORRELATION: f64 = 0.999;
const MONO_BALANCE_DB: f64 = 0.1;
const MISSING_TAG_KEYS: [&str; 3] = ["title", "artist", "album"];

fn file_decoded_length_mismatch(
    i: &Inspection,
    s: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    let (declared, s) = (i.audio.duration_seconds?, s?);
    if declared <= 0.0 || s.analysis_sample_rate_hz == 0 {
        return None;
    }
    let decoded = s.decoded_frames as f64 / f64::from(s.analysis_sample_rate_hz);
    if (decoded - declared).abs() <= LENGTH_TOLERANCE_S.max(0.01 * declared) {
        return None;
    }
    observation(
        "file.decoded_length_mismatch",
        json!({"declared_seconds": round(declared, 3), "decoded_seconds": round(decoded, 3)}),
        "The file decodes to a different length than its header declares: \
         typically an interrupted download or copy, or a damaged file.",
        &["Some VBR files without a length header declare an estimated duration."],
        "warning",
    )
}

fn lossy_low_bitrate(
    i: &Inspection,
    _: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    let a = &i.audio;
    let codec = a.codec.as_deref()?;
    let threshold = LOW_BITRATE_BPS.iter().find(|(c, _)| *c == codec)?.1;
    let bitrate = a.stream_bitrate_bps.or(a.container_bitrate_bps)?;
    if a.lossless != Some(false) || bitrate >= threshold {
        return None;
    }
    observation(
        "lossy.low_bitrate",
        json!({"codec": codec, "bitrate_bps": bitrate, "threshold_bps": threshold}),
        "Lossy codecs discard more audible detail at lower bitrates.",
        &[
            "Audibility depends on encoder, material and listener.",
            "Modern encoders can be transparent below this threshold.",
        ],
        "info",
    )
}

fn stream_low_sample_rate(
    i: &Inspection,
    _: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    let rate = i.audio.sample_rate_hz.filter(|&r| r < 44_100)?;
    observation(
        "stream.low_sample_rate",
        json!({"sample_rate_hz": rate}),
        "Below 44.1 kHz the stream cannot carry the full audible range (Nyquist).",
        &["Speech, archival and some lo-fi material are legitimately recorded this way."],
        "info",
    )
}

fn lossless_high_resolution(
    i: &Inspection,
    _: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    let a = &i.audio;
    let hi_rate = a.sample_rate_hz.is_some_and(|r| r > 48_000);
    let hi_depth = a.bit_depth.is_some_and(|d| d > 16);
    if a.lossless != Some(true) || !(hi_rate || hi_depth) {
        return None;
    }
    observation(
        "lossless.high_resolution",
        json!({"sample_rate_hz": a.sample_rate_hz, "bit_depth": a.bit_depth}),
        "High-resolution parameters are often marketed as higher quality.",
        &[
            "Encoding parameters do not establish the resolution of the source recording.",
            "The file may be upsampled or padded from a lower-resolution source.",
        ],
        "info",
    )
}

fn lossy_high_sample_rate(
    i: &Inspection,
    _: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    let a = &i.audio;
    let rate = a.sample_rate_hz.filter(|&r| r > 48_000)?;
    if a.lossless != Some(false) {
        return None;
    }
    observation(
        "lossy.high_sample_rate",
        json!({"codec": a.codec, "sample_rate_hz": rate}),
        "A lossy encoding at a high sample rate spends bits above hearing.",
        &["Unusual rather than wrong; it does not by itself indicate a problem."],
        "info",
    )
}

fn file_extension_mismatch(
    i: &Inspection,
    _: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    if i.file.extension_mismatch != Some(true) {
        return None;
    }
    observation(
        "file.extension_mismatch",
        json!({"name": i.file.name, "detected_container": i.audio.container}),
        "The extension claims a different format than the file contains.",
        &["Says nothing about the audio quality, only that the label is wrong."],
        "warning",
    )
}

fn tags_missing_common(
    i: &Inspection,
    _: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    if !i.tags.read {
        return None; // unknown, not missing
    }
    let missing: Vec<&str> = MISSING_TAG_KEYS
        .into_iter()
        .filter(|k| i.tags.common.get(*k).is_none_or(String::is_empty))
        .collect();
    if missing.is_empty() {
        return None;
    }
    observation(
        "tags.missing_common",
        json!({"missing": missing}),
        "Players and libraries sort and display by these tags.",
        &["Some players fall back to folder and file names."],
        "info",
    )
}

fn tags_no_artwork(
    i: &Inspection,
    _: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    // None: unknown, not missing.
    if !i.tags.artwork.as_ref().is_some_and(Vec::is_empty) {
        return None;
    }
    observation(
        "tags.no_artwork",
        json!({"artwork_count": 0}),
        "Players show no cover for this file.",
        &["Artwork may live in a folder image (cover.jpg) instead."],
        "info",
    )
}

fn signal_full_scale_runs(
    _: &Inspection,
    s: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    let s = s.filter(|s| s.longest_full_scale_run >= FULL_SCALE_RUN_SAMPLES)?;
    observation(
        "signal.full_scale_runs",
        json!({
            "longest_full_scale_run": s.longest_full_scale_run,
            "full_scale_samples": s.full_scale_samples,
            "threshold_run": FULL_SCALE_RUN_SAMPLES,
        }),
        "Consecutive samples pinned at full scale are the signature of clipping.",
        &[
            "Some masters are deliberately limited to full scale.",
            "Sample-domain only: inter-sample overs are not detected (see true peak).",
        ],
        "warning",
    )
}

fn signal_true_peak_over(
    _: &Inspection,
    _: Option<&SignalMeasurements>,
    l: Option<&Loudness>,
) -> Option<Observation> {
    let true_peak = l?.true_peak_dbtp.filter(|&tp| tp > 0.0)?;
    observation(
        "signal.true_peak_over",
        json!({"true_peak_dbtp": true_peak}),
        "The reconstructed waveform exceeds full scale between samples, so it can clip \
         in a DAC or when re-encoded to a lossy format.",
        &[
            "Whether it is audible depends on the playback chain.",
            "Measured to 0.1 dB by FFmpeg's ebur128 (4x oversampling).",
        ],
        "warning",
    )
}

fn signal_silent(
    _: &Inspection,
    s: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    let s = s.filter(|s| s.decoded_frames > 0 && s.analysis_sample_rate_hz > 0)?;
    let duration = s.decoded_frames as f64 / f64::from(s.analysis_sample_rate_hz);
    if s.leading_silence_s < duration {
        return None;
    }
    observation(
        "signal.silent",
        json!({"silent_seconds": round(duration, 3)}),
        "The whole file is below the silence threshold: no audible content.",
        &["Threshold -60 dBFS: extremely quiet recordings would also be flagged."],
        "warning",
    )
}

fn signal_spectral_cutoff(
    i: &Inspection,
    s: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    // Lossy encoders low-pass by design, so a cutoff is only notable in a lossless file.
    if i.audio.lossless != Some(true) {
        return None;
    }
    let s = s?;
    let cutoff = s.spectral_cutoff_hz?;
    observation(
        "signal.spectral_cutoff",
        json!({"cutoff_hz": cutoff.round(), "nyquist_hz": s.analysis_sample_rate_hz / 2}),
        "Content stops well below the format's limit, as it would if this lossless file \
         had been made from a lossy source.",
        &[
            "Mastering, recording equipment, the source material and processing all cause cutoffs too.",
            "A lossy-to-lossless transcode cannot be proven from the final file alone.",
            "Estimated from the whole-file average spectrum; unreliable for quiet or sparse music.",
        ],
        "info", // never higher: see spec 5.5 and ADR 0001
    )
}

fn signal_dc_offset(
    _: &Inspection,
    s: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    let s = s?;
    let worst = s.dc_offset.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    if worst <= DC_OFFSET_LIMIT {
        return None;
    }
    let rounded: Vec<f64> = s.dc_offset.iter().map(|&v| round(v, 5)).collect();
    observation(
        "signal.dc_offset",
        json!({"dc_offset": rounded}),
        "A DC offset wastes headroom and can cause clicks at edits and track joins.",
        &["A whole-file average; a short offset in one passage is diluted."],
        "info",
    )
}

fn signal_negative_correlation(
    _: &Inspection,
    s: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    let correlation = s?.stereo_correlation.filter(|&c| c < 0.0)?;
    observation(
        "signal.negative_correlation",
        json!({"stereo_correlation": round(correlation, 3)}),
        "Left and right are mostly out of phase: one channel may have inverted polarity, \
         and the mono sum will lose content.",
        &["Some wide stereo effects are negative on purpose; whole-file average only."],
        "info",
    )
}

fn signal_mono_as_stereo(
    _: &Inspection,
    s: Option<&SignalMeasurements>,
    _: Option<&Loudness>,
) -> Option<Observation> {
    let s = s?;
    let correlation = s.stereo_correlation.filter(|&c| c >= MONO_CORRELATION)?;
    let balance = s
        .channel_balance_db
        .filter(|b| b.abs() <= MONO_BALANCE_DB)?;
    observation(
        "signal.mono_as_stereo",
        json!({"stereo_correlation": round(correlation, 5), "channel_balance_db": round(balance, 3)}),
        "Both channels carry the same audio: a mono recording stored as stereo.",
        &["Not a defect for mono-era recordings; it only costs storage."],
        "info",
    )
}

pub const DEFAULT_RULES: &[Rule] = &[
    file_decoded_length_mismatch,
    lossy_low_bitrate,
    stream_low_sample_rate,
    lossless_high_resolution,
    lossy_high_sample_rate,
    file_extension_mismatch,
    tags_missing_common,
    tags_no_artwork,
    signal_full_scale_runs,
    signal_true_peak_over,
    signal_silent,
    signal_spectral_cutoff,
    signal_dc_offset,
    signal_negative_correlation,
    signal_mono_as_stereo,
];

pub fn assess(
    inspection: &Inspection,
    signal: Option<&SignalMeasurements>,
    loudness: Option<&Loudness>,
) -> Vec<Observation> {
    DEFAULT_RULES
        .iter()
        .filter_map(|rule| rule(inspection, signal, loudness))
        .collect()
}
