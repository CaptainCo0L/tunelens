//! inspect(): container/stream properties (FFprobe) and tags (lofty) on generated fixtures.

mod common;

use tunelens::inspection::inspect;
use tunelens::toolchain::Toolchain;

/// The named fixture, or skip the test (return) when it can't be built here.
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

fn approx(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not {expected} ± {tolerance}"
    );
}

#[test]
fn flac_stream_properties_come_from_the_file() {
    let path = fixture_or_skip!("tone.flac");
    let audio = inspect(&path, &Toolchain::detect()).audio;
    assert_eq!(audio.container.as_deref(), Some("flac"));
    assert_eq!(audio.codec.as_deref(), Some("flac"));
    assert_eq!(audio.lossless, Some(true));
    assert_eq!(audio.sample_rate_hz, Some(48_000));
    assert_eq!(audio.bit_depth, Some(24));
    assert_eq!(audio.channels, Some(2));
    assert_eq!(audio.channel_layout.as_deref(), Some("stereo"));
    approx(audio.duration_seconds.unwrap(), 2.0, 0.01);
}

#[test]
fn mp3_has_no_bit_depth_because_lossy_codecs_have_none() {
    let audio = inspect(&fixture_or_skip!("tone.mp3"), &Toolchain::detect()).audio;
    assert_eq!(audio.lossless, Some(false));
    assert_eq!(audio.bit_depth, None);
    assert_eq!(audio.sample_format.as_deref(), Some("fltp"));
    assert_eq!(audio.stream_bitrate_bps, Some(192_000));
}

#[test]
fn flac_has_container_bitrate_from_size_and_duration() {
    let result = inspect(&fixture_or_skip!("tone.flac"), &Toolchain::detect());
    assert_eq!(result.audio.stream_bitrate_bps, None);
    let expected = result.file.size_bytes.unwrap() as f64 * 8.0 / 2.0;
    approx(
        result.audio.container_bitrate_bps.unwrap() as f64,
        expected,
        expected * 0.01,
    );
}

#[test]
fn mp3_renamed_to_flac_is_detected_as_mp3_with_extension_mismatch() {
    let result = inspect(
        &fixture_or_skip!("mp3_in_disguise.flac"),
        &Toolchain::detect(),
    );
    assert_eq!(result.audio.container.as_deref(), Some("mp3"));
    assert_eq!(result.file.extension_mismatch, Some(true));
}

#[test]
fn matching_extension_is_not_a_mismatch() {
    let result = inspect(&fixture_or_skip!("tone.flac"), &Toolchain::detect());
    assert_eq!(result.file.extension_mismatch, Some(false));
}

#[test]
fn attached_cover_art_is_artwork_not_an_audio_stream() {
    let result = inspect(&fixture_or_skip!("with_art.mp3"), &Toolchain::detect());
    assert_eq!(result.audio.audio_stream_count, 1);
    assert_eq!(result.audio.codec.as_deref(), Some("mp3"));
    let artwork = result.tags.artwork.expect("ffprobe looked");
    assert_eq!(artwork.len(), 1);
    assert_eq!(
        (
            artwork[0].mime.as_deref(),
            artwork[0].width,
            artwork[0].height
        ),
        (Some("image/png"), Some(64), Some(48))
    );
}

#[test]
fn non_audio_file_becomes_a_problem_not_a_panic() {
    let result = inspect(&fixture_or_skip!("garbage.mp3"), &Toolchain::detect());
    assert_eq!(result.audio.codec, None);
    let probe: Vec<_> = result
        .problems
        .iter()
        .filter(|p| p.message.starts_with("ffprobe"))
        .collect();
    assert_eq!(probe.len(), 1);
    assert_eq!(probe[0].message, "ffprobe could not read the file");
    assert!(
        probe[0].detail.as_deref().is_some_and(|d| !d.is_empty()),
        "ffprobe's own stderr explains why"
    );
}

#[test]
fn missing_file_becomes_a_problem() {
    let dir = tempfile::tempdir().unwrap();
    let result = inspect(&dir.path().join("nope.flac"), &Toolchain::detect());
    assert_eq!(result.file.size_bytes, None);
    let messages: Vec<_> = result.problems.iter().map(|p| p.message.as_str()).collect();
    assert_eq!(messages, ["File cannot be read"]);
}

#[test]
fn missing_ffprobe_is_a_toolchain_problem_and_artwork_is_unknown_not_absent() {
    let result = inspect(
        &fixture_or_skip!("with_art.mp3"),
        &Toolchain::new(None, None),
    );
    let stages: Vec<_> = result.problems.iter().map(|p| p.stage).collect();
    assert_eq!(stages, ["toolchain"]);
    assert_eq!(result.tags.artwork, None);
}

#[test]
fn every_generated_format_has_the_stream_properties_it_was_encoded_with() {
    let toolchain = Toolchain::detect();
    for f in common::FORMATS {
        let Some(path) = common::fixture(f.name) else {
            eprintln!(
                "skipped {}: this FFmpeg lacks the {} encoder",
                f.name, f.encoder
            );
            continue;
        };
        let result = inspect(&path, &toolchain);
        let a = &result.audio;
        assert_eq!(
            (
                a.container.as_deref(),
                a.codec.as_deref(),
                a.lossless,
                a.bit_depth
            ),
            (
                Some(f.container),
                Some(f.codec),
                Some(f.lossless),
                f.bit_depth
            ),
            "{}",
            f.name
        );
        assert_eq!(
            (a.sample_rate_hz, a.channels),
            (Some(48_000), Some(2)),
            "{}",
            f.name
        );
        approx(a.duration_seconds.unwrap(), 2.0, 0.05);
        assert_eq!(result.file.extension_mismatch, Some(false), "{}", f.name);
    }
}

/// A 16-bit mono WAV whose RIFF INFO title is Latin-1 ("Café"), as old taggers wrote.
fn latin1_info_wav(path: &std::path::Path) {
    let pcm = vec![0u8; 9_600];
    let mut fmt = Vec::new();
    for v in [1u16, 1] {
        fmt.extend(v.to_le_bytes());
    }
    fmt.extend(48_000u32.to_le_bytes());
    fmt.extend(96_000u32.to_le_bytes());
    fmt.extend(2u16.to_le_bytes());
    fmt.extend(16u16.to_le_bytes());
    let title = [b'C', b'a', b'f', 0xE9, 0]; // "Café\0" in Latin-1, odd length: pad to even
    let mut info = b"INFOINAM".to_vec();
    info.extend((title.len() as u32).to_le_bytes());
    info.extend(title);
    info.push(0);
    let mut chunks = Vec::new();
    for (id, body) in [(&b"fmt "[..], &fmt), (b"LIST", &info), (b"data", &pcm)] {
        chunks.extend(id);
        chunks.extend((body.len() as u32).to_le_bytes());
        chunks.extend(body);
    }
    let mut file = b"RIFF".to_vec();
    file.extend((4 + chunks.len() as u32).to_le_bytes());
    file.extend(b"WAVE");
    file.extend(chunks);
    std::fs::write(path, file).unwrap();
}

#[test]
fn non_utf8_tags_do_not_break_inspection() {
    if !common::have_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("latin1.wav");
    latin1_info_wav(&path);
    let result = inspect(&path, &Toolchain::detect());
    assert_eq!(result.audio.codec.as_deref(), Some("pcm_s16le"));
}

// ---------- tags ----------

fn copy_fixture(name: &str, dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let source = common::fixture(name)?;
    let target = dir.join(name);
    std::fs::copy(source, &target).unwrap();
    Some(target)
}

fn ffmpeg_retag(source: &std::path::Path, target: &std::path::Path, metadata: &[&str]) {
    let mut args = vec![
        "-v",
        "error",
        "-y",
        "-i",
        source.to_str().unwrap(),
        "-c",
        "copy",
    ];
    for m in metadata {
        args.extend(["-metadata", m]);
    }
    args.push(target.to_str().unwrap());
    assert!(
        std::process::Command::new("ffmpeg")
            .args(&args)
            .status()
            .unwrap()
            .success()
    );
}

fn common_title_artist_album(
    result: &tunelens::model::Inspection,
) -> (Option<&str>, Option<&str>, Option<&str>) {
    let get = |k: &str| result.tags.common.get(k).map(String::as_str);
    (get("title"), get("artist"), get("album"))
}

const TEST_TAGS: (Option<&str>, Option<&str>, Option<&str>) =
    (Some("Test Tone"), Some("TuneLens"), Some("Fixtures"));

#[test]
fn common_tags_are_normalised_across_every_tagged_format() {
    let toolchain = Toolchain::detect();
    let names = ["tone.flac", "tone.mp3"]
        .into_iter()
        .chain(common::FORMATS.iter().filter(|f| f.tagged).map(|f| f.name));
    for name in names {
        let Some(path) = common::fixture(name) else {
            continue;
        };
        let result = inspect(&path, &toolchain);
        assert_eq!(result.problems, [], "{name}");
        assert_eq!(common_title_artist_album(&result), TEST_TAGS, "{name}");
    }
}

#[test]
fn raw_tags_keep_the_format_specific_frame_names() {
    let raw = inspect(&fixture_or_skip!("tone.mp3"), &Toolchain::detect())
        .tags
        .raw;
    assert_eq!(
        raw.get("TIT2").map(Vec::as_slice),
        Some(&["Test Tone".to_owned()][..])
    );
}

#[test]
fn binary_tag_frames_are_summarised_not_dumped() {
    let raw = inspect(&fixture_or_skip!("with_art.mp3"), &Toolchain::detect())
        .tags
        .raw;
    let apic: Vec<_> = raw.iter().filter(|(k, _)| k.starts_with("APIC")).collect();
    assert_eq!(apic.len(), 1);
    assert!(apic[0].1[0].starts_with("<binary, "), "{:?}", apic[0].1);
}

#[test]
fn tags_are_read_by_content_not_by_extension() {
    let result = inspect(
        &fixture_or_skip!("mp3_in_disguise.flac"),
        &Toolchain::detect(),
    );
    assert_eq!(
        result.tags.common.get("title").map(String::as_str),
        Some("Test Tone")
    );
    assert_eq!(result.problems, []);
}

#[test]
fn missing_ffprobe_still_returns_tags() {
    let result = inspect(&fixture_or_skip!("tone.flac"), &Toolchain::new(None, None));
    assert_eq!(
        result.tags.common.get("title").map(String::as_str),
        Some("Test Tone")
    );
}

#[test]
fn mp3_bitrate_mode_comes_from_its_lame_info_header() {
    let audio = inspect(&fixture_or_skip!("tone.mp3"), &Toolchain::detect()).audio;
    assert_eq!(audio.bitrate_mode.as_deref(), Some("CBR"));
}

fn write_ape(path: &std::path::Path, items: &[(&str, &str)]) {
    use lofty::ape::{ApeItem, ApeTag};
    use lofty::config::WriteOptions;
    use lofty::prelude::TagExt;
    use lofty::tag::ItemValue;
    let mut tag = ApeTag::new();
    for (key, value) in items {
        tag.insert(ApeItem::new((*key).to_owned(), ItemValue::Text((*value).to_owned())).unwrap());
    }
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

#[test]
fn multi_value_ape_tags_are_joined_not_nul_separated() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = copy_fixture("tone.wv", dir.path()) else {
        return;
    };
    write_ape(&path, &[("Title", "Test Tone"), ("Artist", "A\0B")]);
    let result = inspect(&path, &Toolchain::detect());
    assert_eq!(
        result.tags.common.get("artist").map(String::as_str),
        Some("A; B")
    );
    assert_eq!(
        result.tags.raw.get("Artist"),
        Some(&vec!["A".to_owned(), "B".to_owned()])
    );
}

#[test]
fn apev2_tags_use_their_own_key_names() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = copy_fixture("tone.wv", dir.path()) else {
        return;
    };
    write_ape(
        &path,
        &[
            ("Year", "2001"),
            ("Track", "3/12"),
            ("Disc", "1"),
            ("Album Artist", "Various"),
        ],
    );
    let common = inspect(&path, &Toolchain::detect()).tags.common;
    let get = |k: &str| common.get(k).map(String::as_str);
    assert_eq!(
        (
            get("date"),
            get("tracknumber"),
            get("discnumber"),
            get("albumartist")
        ),
        (Some("2001"), Some("3/12"), Some("1"), Some("Various"))
    );
}

#[test]
fn numeric_id3_genre_is_translated_to_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let Some(source) = common::fixture("tone.mp3") else {
        return;
    };
    let path = dir.path().join("genre.mp3");
    ffmpeg_retag(&source, &path, &["genre=(17)"]);
    let common = inspect(&path, &Toolchain::detect()).tags.common;
    assert_eq!(common.get("genre").map(String::as_str), Some("Rock"));
}

#[test]
fn tag_values_are_length_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let Some(source) = common::fixture("silence.wav") else {
        return;
    };
    let path = dir.path().join("long.wav");
    let title = format!(
        "title={}",
        "x".repeat(tunelens::inspection::MAX_TAG_CHARS + 5_000)
    );
    ffmpeg_retag(&source, &path, &[&title]);
    let result = inspect(&path, &Toolchain::detect());
    assert_eq!(
        result.tags.common["title"].chars().count(),
        tunelens::inspection::MAX_TAG_CHARS
    );
    let limit = tunelens::inspection::MAX_TAG_CHARS;
    assert!(
        result
            .tags
            .raw
            .values()
            .flatten()
            .all(|v| v.chars().count() <= limit)
    );
}

#[test]
fn ffprobe_fills_common_tags_from_containers_the_tag_reader_cannot_open() {
    // lofty has no Matroska support; FFprobe reads its tags.
    let dir = tempfile::tempdir().unwrap();
    let Some(source) = common::fixture("tone.flac") else {
        return;
    };
    let path = dir.path().join("tone.mka");
    ffmpeg_retag(&source, &path, &["title=Song"]);
    let result = inspect(&path, &Toolchain::detect());
    assert_eq!(result.audio.container.as_deref(), Some("matroska"));
    assert_eq!(
        result.tags.common.get("title").map(String::as_str),
        Some("Song")
    );
    assert_eq!(
        result.tags.raw.get("ffprobe:title"),
        Some(&vec!["Song".to_owned()])
    );
}
