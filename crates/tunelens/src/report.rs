//! build_report(): the one call the UI makes per file.
//!
//! Runs inspect -> decode -> measure -> assess. A stage that fails becomes a Problem and the
//! later stages still run on whatever evidence exists.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::assessment::{Observation, assess};
use crate::decoding::{decode, decode_timeout};
use crate::inspection::inspect;
use crate::measurement::{Loudness, MeasurementSettings, SignalMeasurements, measure};
use crate::model::{AudioProperties, FileInfo, Problem, Tags};
use crate::toolchain::Toolchain;

/// 1.1: added "loudness". 1.2: added "signal.settings.true_peak"; when it is false,
/// "loudness.true_peak_dbtp" is null.
pub const SCHEMA_VERSION: &str = "1.2";

#[derive(Clone, Debug)]
pub struct Report {
    pub schema_version: &'static str,
    pub tunelens_version: &'static str,
    pub generated_at: String,
    pub tools: BTreeMap<String, Option<String>>,
    pub file: FileInfo,
    pub audio: AudioProperties,
    pub tags: Tags,
    pub signal: Option<SignalMeasurements>,
    pub loudness: Option<Loudness>,
    pub signal_settings: MeasurementSettings,
    pub observations: Vec<Observation>,
    pub problems: Vec<Problem>,
}

pub fn build_report(
    path: &Path,
    toolchain: &Toolchain,
    settings: &MeasurementSettings,
    cancel: Option<&AtomicBool>,
) -> Report {
    let inspection = inspect(path, toolchain);
    let mut problems = inspection.problems.clone();
    let (signal, loudness) = measure_file(
        path,
        toolchain,
        &inspection.audio,
        settings,
        cancel,
        &mut problems,
    );
    let observations = assess(&inspection, signal.as_ref(), loudness.as_ref());
    Report {
        schema_version: SCHEMA_VERSION,
        tunelens_version: env!("CARGO_PKG_VERSION"),
        generated_at: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        tools: toolchain.versions().clone(),
        file: inspection.file,
        audio: inspection.audio,
        tags: inspection.tags,
        signal,
        loudness,
        signal_settings: settings.clone(),
        observations,
        problems,
    }
}

fn measure_file(
    path: &Path,
    toolchain: &Toolchain,
    audio: &AudioProperties,
    settings: &MeasurementSettings,
    cancel: Option<&AtomicBool>,
    problems: &mut Vec<Problem>,
) -> (Option<SignalMeasurements>, Option<Loudness>) {
    if toolchain.ffmpeg.is_none() {
        problems.push(Problem::new(
            "toolchain",
            "ffmpeg not found; signal not measured",
        ));
        return (None, None);
    }
    let (Some(channels), Some(rate)) = (audio.channels.filter(|&c| c > 0), audio.sample_rate_hz)
    else {
        problems.push(Problem::new("decode", "No decodable audio stream"));
        return (None, None);
    };
    let timeout = decode_timeout(audio.duration_seconds);
    let decoded = match decode(
        path,
        toolchain,
        rate,
        channels,
        timeout,
        settings.true_peak,
        cancel,
    ) {
        Ok(decoded) => decoded,
        Err(e) => {
            problems.push(Problem {
                stage: "decode",
                message: e.message,
                detail: e.detail,
            });
            return (None, None);
        }
    };
    let signal = measure(decoded.stream, settings);
    let outcome = decoded.outcome.lock().expect("outcome lock");
    if let Some(e) = &outcome.error {
        problems.push(Problem {
            stage: "decode",
            message: e.message.clone(),
            detail: e.detail.clone(),
        });
        return (None, None);
    }
    if !outcome.messages.is_empty() {
        problems.push(
            Problem::new(
                "decode",
                "Decoder reported errors; measurements include concealed audio",
            )
            .with_detail(outcome.messages.join("\n")),
        );
    }
    (Some(signal), outcome.loudness.clone())
}
