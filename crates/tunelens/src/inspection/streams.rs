//! FFprobe: container and stream properties, plus artwork dimensions.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::model::{Artwork, AudioProperties, Problem};
use crate::toolchain::{Toolchain, media_url};

const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

const LOSSLESS: &[&str] = &["flac", "alac", "wavpack", "ape", "tta", "truehd", "mlp"];
const LOSSY: &[&str] = &[
    "mp3", "mp2", "aac", "vorbis", "opus", "ac3", "eac3", "wmav1", "wmav2", "dts",
];

#[derive(Default)]
pub struct Probe {
    pub audio: AudioProperties,
    /// None until FFprobe has actually read the file.
    pub artwork: Option<Vec<Artwork>>,
    /// Container-level tags, keys lowercased.
    pub tags: BTreeMap<String, String>,
    pub problems: Vec<Problem>,
}

impl Probe {
    fn failed(problem: Problem) -> Self {
        Self {
            problems: vec![problem],
            ..Self::default()
        }
    }
}

fn is_lossless(codec: &str) -> Option<bool> {
    if LOSSLESS.contains(&codec) || codec.starts_with("pcm_") {
        Some(true)
    } else if LOSSY.contains(&codec) {
        Some(false)
    } else {
        None
    }
}

/// FFprobe's demuxer names, normalised to the container name we report.
fn container_name(format_name: &str) -> String {
    match format_name {
        "mov,mp4,m4a,3gp,3g2,mj2" => "mp4".into(),
        "matroska,webm" => "matroska".into(),
        other => other.into(),
    }
}

fn picture_mime(codec: &str) -> Option<String> {
    let mime = match codec {
        "mjpeg" => "image/jpeg",
        "png" => "image/png",
        "bmp" => "image/bmp",
        "gif" => "image/gif",
        _ => return None,
    };
    Some(mime.into())
}

/// "Cover (front)" -> "cover_front"
fn picture_type(stream: &Value) -> Option<String> {
    let comment = stream.pointer("/tags/comment")?.as_str()?;
    (!comment.is_empty()).then(|| {
        comment
            .to_lowercase()
            .replace(['(', ')'], "")
            .replace(' ', "_")
    })
}

/// FFprobe writes numbers as JSON strings ("48000") or numbers, depending on the field.
fn number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn int<T: TryFrom<u64>>(v: Option<&Value>) -> Option<T> {
    number(v)
        .filter(|n| *n >= 0.0)
        .and_then(|n| T::try_from(n as u64).ok())
}

fn text(v: Option<&Value>) -> Option<String> {
    v?.as_str().map(str::to_owned)
}

pub fn probe(path: &Path, toolchain: &Toolchain, size_bytes: u64) -> Probe {
    let Some(ffprobe) = &toolchain.ffprobe else {
        return Probe::failed(Problem::new("toolchain", "ffprobe not found on PATH"));
    };
    let url = media_url(path);
    let args = [
        "-v",
        "error",
        "-show_format",
        "-show_streams",
        "-of",
        "json",
        &url,
    ];
    let result = toolchain.run(ffprobe, &args, PROBE_TIMEOUT);
    if !result.ok() {
        return Probe::failed(
            Problem::new("inspect", "ffprobe could not read the file")
                .with_detail(result.stderr_tail(8)),
        );
    }
    // Lenient decode: some FFprobe builds pass non-UTF-8 tag bytes straight through.
    let data: Value = match serde_json::from_str(&String::from_utf8_lossy(&result.stdout)) {
        Ok(data) => data,
        Err(e) => {
            return Probe::failed(
                Problem::new("inspect", "ffprobe output was not valid JSON")
                    .with_detail(e.to_string()),
            );
        }
    };
    let empty = Vec::new();
    let streams = data["streams"].as_array().unwrap_or(&empty);
    let format = &data["format"];
    // Embedded cover art is a *video* stream with attached_pic: artwork, not audio.
    let artwork: Vec<Artwork> = streams
        .iter()
        .filter(|s| {
            s.pointer("/disposition/attached_pic")
                .and_then(Value::as_i64)
                == Some(1)
        })
        .map(|s| Artwork {
            kind: picture_type(s),
            mime: s["codec_name"].as_str().and_then(picture_mime),
            width: int(s.get("width")),
            height: int(s.get("height")),
        })
        .collect();
    let audio_streams: Vec<&Value> = streams
        .iter()
        .filter(|s| s["codec_type"].as_str() == Some("audio"))
        .collect();
    let Some(a) = audio_streams.first() else {
        return Probe {
            artwork: Some(artwork),
            problems: vec![Problem::new("inspect", "No audio stream in the file")],
            ..Probe::default()
        };
    };

    let codec = text(a.get("codec_name"));
    let lossless = codec.as_deref().and_then(is_lossless);
    let duration = number(a.get("duration")).or_else(|| number(format.get("duration")));
    let bit_depth = if lossless == Some(true) {
        int(a.get("bits_per_raw_sample"))
            .or_else(|| int(a.get("bits_per_sample")))
            .filter(|&b| b > 0)
    } else {
        None // lossy codecs have no inherent bit depth
    };
    let tags: BTreeMap<String, String> = format["tags"]
        .as_object()
        .map(|t| {
            t.iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.to_lowercase(), v.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let audio = AudioProperties {
        container: format["format_name"].as_str().map(container_name),
        codec,
        codec_profile: text(a.get("profile")),
        lossless,
        duration_seconds: duration,
        stream_bitrate_bps: int(a.get("bit_rate")),
        container_bitrate_bps: duration
            .filter(|d| *d > 0.0)
            .map(|d| (size_bytes as f64 * 8.0 / d).round() as u64),
        bitrate_mode: None,
        sample_rate_hz: int(a.get("sample_rate")),
        bit_depth,
        sample_format: text(a.get("sample_fmt")),
        channels: int(a.get("channels")),
        channel_layout: text(a.get("channel_layout")),
        encoder: tags.get("encoder").cloned(),
        audio_stream_count: audio_streams.len(),
    };
    Probe {
        audio,
        artwork: Some(artwork),
        tags,
        problems: Vec::new(),
    }
}
