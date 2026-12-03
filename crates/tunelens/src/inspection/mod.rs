//! inspect(): what is in an audio file, from FFprobe (streams) and lofty (tags).
//!
//! Never fails for a bad file: anything that can't be read becomes a Problem. Stream
//! properties prefer FFprobe; tags prefer lofty, and FFprobe fills common tags lofty lacks.

mod streams;
mod tags;

use std::path::Path;

use crate::model::{AudioProperties, FileInfo, Inspection, Problem, Tags};

/// Bound on any single tag value, in characters (malformed or hostile tags).
pub const MAX_TAG_CHARS: usize = 10_000;

/// FFprobe's normalised tag names -> TuneLens common keys.
const FFPROBE_KEYS: &[(&str, &str)] = &[
    ("title", "title"),
    ("artist", "artist"),
    ("album", "album"),
    ("album_artist", "albumartist"),
    ("genre", "genre"),
    ("date", "date"),
    ("track", "tracknumber"),
    ("disc", "discnumber"),
    ("composer", "composer"),
    ("publisher", "organization"),
    ("copyright", "copyright"),
];
use crate::toolchain::Toolchain;

/// Which detected containers each extension may honestly hold.
fn allowed_containers(extension: &str) -> Option<&'static [&'static str]> {
    Some(match extension {
        "mp3" => &["mp3"],
        "flac" => &["flac"],
        "wav" => &["wav"],
        "aif" | "aiff" => &["aiff"],
        "m4a" | "mp4" => &["mp4"],
        "aac" => &["aac"],
        "ogg" | "oga" | "opus" => &["ogg"],
        "wv" => &["wv"],
        "ape" => &["ape"],
        _ => return None,
    })
}

pub fn inspect(path: &Path, toolchain: &Toolchain) -> Inspection {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let file = |size, mismatch| FileInfo {
        path: path.display().to_string(),
        name: name.clone(),
        size_bytes: size,
        extension_mismatch: mismatch,
    };
    let size = match std::fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(e) => {
            return Inspection {
                file: file(None, None),
                audio: AudioProperties::default(),
                tags: Tags::unknown(),
                problems: vec![
                    Problem::new("inspect", "File cannot be read").with_detail(e.to_string()),
                ],
            };
        }
    };

    let probed = streams::probe(path, toolchain, size);
    let mut audio = probed.audio;
    let mut problems = probed.problems;
    let mut read = tags::read_tags(path);
    problems.extend(read.problems.iter().cloned());
    if audio.bitrate_mode.is_none() {
        audio.bitrate_mode = read.bitrate_mode.clone();
    }
    let tags_read = read.problems.is_empty() || probed.artwork.is_some();
    // Tags prefer lofty; FFprobe fills only the common keys lofty lacks, since it reads
    // containers lofty doesn't (e.g. Matroska). Raw keys say where they came from.
    let raw_was_empty = read.raw.is_empty();
    for (theirs, ours) in FFPROBE_KEYS {
        if let Some(value) = probed.tags.get(*theirs).filter(|v| !v.is_empty()) {
            if !read.common.contains_key(*ours) {
                read.common.insert((*ours).to_owned(), tags::bounded(value));
                if !raw_was_empty {
                    read.raw
                        .insert(format!("ffprobe:{theirs}"), vec![tags::bounded(value)]);
                }
            }
        }
    }
    if raw_was_empty {
        for (key, value) in &probed.tags {
            read.raw
                .insert(format!("ffprobe:{key}"), vec![tags::bounded(value)]);
        }
    }

    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mismatch = match (allowed_containers(&extension), &audio.container) {
        (Some(allowed), Some(container)) => Some(!allowed.contains(&container.as_str())),
        _ => None,
    };
    Inspection {
        file: file(Some(size), mismatch),
        audio,
        tags: Tags {
            common: read.common,
            raw: read.raw,
            artwork: probed.artwork,
            read: tags_read,
        },
        problems,
    }
}
