//! Generated audio fixtures. Built with FFmpeg's lavfi sources; no real music is committed.
//!
//! Each file is built only if missing, and the whole set is rebuilt when this file changes.
//! A file whose encoder this FFmpeg build lacks is not built; tests that need it skip.
//! The recipes match the Python version's exactly, so `tests/golden/` still applies.

#![allow(dead_code)] // each test binary uses a different subset

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

pub const SINE: &str = "sine=frequency=1000:sample_rate=48000:duration=2";
pub const NOISE: &str = "anoisesrc=color=white:amplitude=0.3:seed=42:sample_rate=44100:duration=3";
pub const HALF_SINE: &str = "aevalsrc=0.5*sin(2*PI*1000*t)|0.5*sin(2*PI*1000*t):s=48000:d=2";
const TAGS: [&str; 6] = [
    "-metadata",
    "title=Test Tone",
    "-metadata",
    "artist=TuneLens",
    "-metadata",
    "album=Fixtures",
];

/// A generated target format and what it must contain (what the encoder was asked for).
pub struct Format {
    pub name: &'static str,
    pub encoder: &'static str,
    pub args: &'static [&'static str],
    pub container: &'static str,
    pub codec: &'static str,
    pub lossless: bool,
    pub bit_depth: Option<u32>,
    pub tagged: bool,
}

pub const FORMATS: &[Format] = &[
    Format {
        name: "aac.m4a",
        encoder: "aac",
        args: &["-c:a", "aac", "-b:a", "256k"],
        container: "mp4",
        codec: "aac",
        lossless: false,
        bit_depth: None,
        tagged: true,
    },
    Format {
        name: "alac.m4a",
        encoder: "alac",
        args: &["-c:a", "alac", "-sample_fmt", "s16p"],
        container: "mp4",
        codec: "alac",
        lossless: true,
        bit_depth: Some(16),
        tagged: true,
    },
    // Raw ADTS carries no tags.
    Format {
        name: "adts.aac",
        encoder: "aac",
        args: &["-c:a", "aac", "-b:a", "256k"],
        container: "aac",
        codec: "aac",
        lossless: false,
        bit_depth: None,
        tagged: false,
    },
    Format {
        name: "vorbis.ogg",
        encoder: "libvorbis",
        args: &["-c:a", "libvorbis", "-q:a", "6"],
        container: "ogg",
        codec: "vorbis",
        lossless: false,
        bit_depth: None,
        tagged: true,
    },
    Format {
        name: "tone.opus",
        encoder: "libopus",
        args: &["-c:a", "libopus", "-b:a", "128k"],
        container: "ogg",
        codec: "opus",
        lossless: false,
        bit_depth: None,
        tagged: true,
    },
    Format {
        name: "tone.wv",
        encoder: "wavpack",
        args: &["-c:a", "wavpack", "-sample_fmt", "s16p"],
        container: "wv",
        codec: "wavpack",
        lossless: true,
        bit_depth: Some(16),
        tagged: true,
    },
    Format {
        name: "tone.aiff",
        encoder: "pcm_s16be",
        args: &["-c:a", "pcm_s16be", "-write_id3v2", "1"],
        container: "aiff",
        codec: "pcm_s16be",
        lossless: true,
        bit_depth: Some(16),
        tagged: true,
    },
    // FFmpeg ignores -write_id3v2 for WAV and writes RIFF INFO tags instead.
    Format {
        name: "tagged.wav",
        encoder: "pcm_s16le",
        args: &["-c:a", "pcm_s16le"],
        container: "wav",
        codec: "pcm_s16le",
        lossless: true,
        bit_depth: Some(16),
        tagged: true,
    },
]; // fmt: skip

type Build = Box<dyn Fn(&Path, &Path) -> std::io::Result<()>>;

/// (name, encoder needed or None, builder(dir, output)). Order matters: later entries may
/// read earlier ones.
fn recipes() -> Vec<(&'static str, Option<&'static str>, Build)> {
    let mut list: Vec<(&'static str, Option<&'static str>, Build)> = vec![
        (
            "tone.flac",
            Some("flac"),
            lavfi(
                HALF_SINE,
                &[
                    &TAGS[..],
                    &[
                        "-c:a",
                        "flac",
                        "-sample_fmt",
                        "s32",
                        "-bits_per_raw_sample",
                        "24",
                    ],
                ]
                .concat(),
            ),
        ),
        (
            "tone.mp3",
            Some("libmp3lame"),
            lavfi(
                SINE,
                &[
                    &["-ac", "2"][..],
                    &TAGS[..],
                    &["-c:a", "libmp3lame", "-b:a", "192k"],
                ]
                .concat(),
            ),
        ),
        (
            "mp3_in_disguise.flac",
            None,
            Box::new(|d, out| fs::copy(d.join("tone.mp3"), out).map(|_| ())),
        ),
        ("with_art.mp3", None, Box::new(with_art)),
        (
            "low.mp3",
            Some("libmp3lame"),
            lavfi(SINE, &["-c:a", "libmp3lame", "-b:a", "96k"]),
        ),
        // 1.5x full scale saturates on conversion to 16-bit.
        (
            "clipped.wav",
            Some("pcm_s16le"),
            lavfi(
                "aevalsrc=1.5*sin(2*PI*1000*t):s=48000:d=1",
                &["-c:a", "pcm_s16le"],
            ),
        ),
        // Inter-sample peak: a sine at fs/4 with a 45-degree phase puts every sample at 0.707
        // of the wave's peak: sample peak 0 dBFS, true peak +3.01 dBTP. The fades matter: a
        // tone that starts at full scale overshoots further (+3.6 dBTP).
        (
            "isp.wav",
            Some("pcm_f32le"),
            lavfi(
                "aevalsrc=sqrt(2)*sin(2*PI*12000*t+PI/4):s=48000:d=1,\
             afade=t=in:d=0.1,afade=t=out:st=0.9:d=0.1",
                &["-c:a", "pcm_f32le"],
            ),
        ),
        (
            "silence.wav",
            Some("pcm_s16le"),
            lavfi(
                "anullsrc=r=44100:cl=stereo",
                &["-t", "1", "-c:a", "pcm_s16le"],
            ),
        ),
    ];
    for f in FORMATS {
        list.push((
            f.name,
            Some(f.encoder),
            lavfi(HALF_SINE, &[&TAGS[..], f.args].concat()),
        ));
    }
    list.extend([
        // Seeded white noise: lossless, a 128 kb/s stereo MP3 of it (LAME picks its low-pass
        // per channel: 128k mono keeps ~20 kHz, stereo cuts at ~16.8 kHz), and that MP3
        // decoded back to FLAC (a lossy transcode).
        (
            "noise.flac",
            Some("flac"),
            lavfi(NOISE, &["-ac", "2", "-c:a", "flac"]),
        ),
        (
            "noise_128k.mp3",
            Some("libmp3lame"),
            lavfi(NOISE, &["-ac", "2", "-c:a", "libmp3lame", "-b:a", "128k"]),
        ),
        (
            "transcoded.flac",
            None,
            Box::new(|d, out| {
                let mp3 = d.join("noise_128k.mp3");
                ffmpeg(&[
                    "-i",
                    mp3.to_str().unwrap(),
                    "-c:a",
                    "flac",
                    out.to_str().unwrap(),
                ])
            }),
        ),
        ("damaged.flac", None, Box::new(damaged)),
        // An interrupted download: the header still declares 2 s, but only ~1 s decodes.
        (
            "truncated.flac",
            None,
            Box::new(|d, out| {
                let data = fs::read(d.join("tone.flac"))?;
                fs::write(out, &data[..65_000])
            }),
        ),
        (
            "garbage.mp3",
            None,
            Box::new(|_, out| fs::write(out, b"not an mp3 file\x00\xff".repeat(64))),
        ),
    ]);
    list
} // fmt: skip

fn ffmpeg(args: &[&str]) -> std::io::Result<()> {
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output()?;
    if status.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(
            String::from_utf8_lossy(&status.stderr).into_owned(),
        ))
    }
}

fn lavfi(source: &'static str, args: &[&'static str]) -> Build {
    let args: Vec<&'static str> = args.to_vec();
    Box::new(move |_d, out| {
        let mut all = vec!["-f", "lavfi", "-i", source];
        all.extend(&args);
        all.push(out.to_str().unwrap());
        ffmpeg(&all)
    })
}

/// MP3 with front-cover artwork: an attached-pic video stream to FFprobe.
fn with_art(d: &Path, out: &Path) -> std::io::Result<()> {
    let cover = d.join("cover.png");
    let cover = cover.to_str().unwrap();
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=red:s=64x48:d=1",
        "-frames:v",
        "1",
        cover,
    ])?;
    let tone = d.join("tone.mp3");
    ffmpeg(&[
        "-i",
        tone.to_str().unwrap(),
        "-i",
        cover,
        "-map",
        "0:a",
        "-map",
        "1:v",
        "-c",
        "copy",
        "-id3v2_version",
        "3",
        "-disposition:v",
        "attached_pic",
        "-metadata:s:v",
        "comment=Cover (front)",
        out.to_str().unwrap(),
    ])
} // fmt: skip

/// Valid headers, damaged frames: probes fine, FFmpeg conceals errors and exits 0.
fn damaged(d: &Path, out: &Path) -> std::io::Result<()> {
    let mut data = fs::read(d.join("tone.flac"))?;
    let third = data.len() / 3;
    for b in &mut data[third..third + 4000] {
        *b = b.wrapping_mul(7).wrapping_add(13);
    }
    fs::write(out, data)
}

fn encoders() -> HashSet<String> {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .output();
    let Ok(out) = out else { return HashSet::new() };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with(" A"))
        .filter_map(|l| l.split_whitespace().nth(1).map(str::to_owned))
        .collect()
}

fn recipe_hash() -> String {
    let mut h = DefaultHasher::new();
    include_str!("mod.rs").hash(&mut h);
    format!("{:016x}", h.finish())
}

pub fn have_ffmpeg() -> bool {
    Command::new("ffprobe").arg("-version").output().is_ok()
        && Command::new("ffmpeg").arg("-version").output().is_ok()
}

fn build_missing(d: &Path) {
    let stamp = d.join(".recipe");
    let current = recipe_hash();
    if d.exists() && fs::read_to_string(&stamp).ok().as_deref() != Some(current.as_str()) {
        fs::remove_dir_all(d).expect("clear stale fixtures");
    }
    fs::create_dir_all(d).expect("create fixtures dir");
    let available = encoders();
    for (name, encoder, build) in recipes() {
        let target = d.join(name);
        if target.exists() || encoder.is_some_and(|e| !available.contains(e)) {
            continue;
        }
        // Keeps the extension FFmpeg picks the muxer from.
        let partial = d.join(format!("partial-{name}"));
        match build(d, &partial) {
            Ok(()) => fs::rename(&partial, &target).expect("publish fixture"),
            Err(_) => {
                let _ = fs::remove_file(&partial); // e.g. built from a sibling that couldn't be
            }
        }
    }
    fs::write(stamp, current).expect("write recipe stamp");
}

/// The generated fixtures directory, or None (skip) when FFmpeg is not available.
pub fn fixtures() -> Option<&'static Path> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        if !have_ffmpeg() {
            return None;
        }
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/generated");
        build_missing(&d);
        Some(d)
    })
    .as_deref()
}

/// A fixture's path; None when it was not built (missing encoder) or FFmpeg is absent.
pub fn fixture(name: &str) -> Option<PathBuf> {
    let path = fixtures()?.join(name);
    path.exists().then_some(path)
}

/// Every recipe name, in build order.
pub fn recipe_names() -> Vec<&'static str> {
    recipes().into_iter().map(|(name, _, _)| name).collect()
}
