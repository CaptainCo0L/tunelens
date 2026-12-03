//! Typed records shared across modules. Unknown values are None, never guessed.
//! Field names match the report schema (and the Python version's JSON).

use std::collections::BTreeMap;

use serde::Serialize;

/// TuneLens could not obtain some information. About the looking, not the audio.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    /// One of: scan, inspect, decode, measure, assess, toolchain.
    pub stage: &'static str,
    pub message: String,
    pub detail: Option<String>,
}

impl Problem {
    pub fn new(stage: &'static str, message: impl Into<String>) -> Self {
        Self {
            stage,
            message: message.into(),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FileInfo {
    pub path: String,
    pub name: String,
    pub size_bytes: Option<u64>,
    pub extension_mismatch: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct AudioProperties {
    pub container: Option<String>,
    pub codec: Option<String>,
    pub codec_profile: Option<String>,
    pub lossless: Option<bool>,
    pub duration_seconds: Option<f64>,
    pub stream_bitrate_bps: Option<u64>,
    pub container_bitrate_bps: Option<u64>,
    pub bitrate_mode: Option<String>,
    pub sample_rate_hz: Option<u32>,
    pub bit_depth: Option<u32>,
    pub sample_format: Option<String>,
    pub channels: Option<usize>,
    pub channel_layout: Option<String>,
    pub encoder: Option<String>,
    pub audio_stream_count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Artwork {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub mime: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tags {
    pub common: BTreeMap<String, String>,
    pub raw: BTreeMap<String, Vec<String>>,
    /// None: FFprobe couldn't look, so whether there is artwork is unknown.
    pub artwork: Option<Vec<Artwork>>,
    /// False when no tool could read the tags; their absence is then unknown.
    pub read: bool,
}

impl Tags {
    pub fn unknown() -> Self {
        Self {
            common: BTreeMap::new(),
            raw: BTreeMap::new(),
            artwork: None,
            read: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Inspection {
    pub file: FileInfo,
    pub audio: AudioProperties,
    pub tags: Tags,
    pub problems: Vec<Problem>,
}
