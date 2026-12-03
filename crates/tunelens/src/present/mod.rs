//! A report as view data: the words, numbers, groupings and tones every front end shows,
//! with no drawing. Front ends decide layout, glyphs and colours; a wording fix lands here
//! once and reaches all of them.
//!
//! Tone encodes state and level only: `Signal` is within range, `Caution` is near full scale
//! or a warning, `Over` is past full scale or a problem.

pub mod format;

use std::collections::BTreeMap;

use crate::assessment::Observation;
use crate::export::RMS_REFERENCE;
use crate::report::Report;
use format as f;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Mute,
    Signal,
    Caution,
    Over,
}

/// A run of text in one tone. `strong` asks for emphasis (bold).
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub tone: Tone,
    pub strong: bool,
}

impl Span {
    fn new(text: impl Into<String>, tone: Tone, strong: bool) -> Self {
        Self {
            text: text.into(),
            tone,
            strong,
        }
    }
}

// ---------- names ----------

/// What each rule is called in the interface: what a listener would recognise.
pub fn rule_title(rule: &str) -> &'static str {
    match rule {
        "file.decoded_length_mismatch" => "Decodes shorter or longer than its header says",
        "file.extension_mismatch" => "Extension doesn't match the format inside",
        "lossy.low_bitrate" => "Low bitrate for this codec",
        "lossy.high_sample_rate" => "Lossy codec at a high sample rate",
        "lossless.high_resolution" => "High-resolution lossless",
        "stream.low_sample_rate" => "Sample rate below 44.1 kHz",
        "tags.missing_common" => "Title, artist or album missing",
        "tags.no_artwork" => "No embedded artwork",
        "signal.full_scale_runs" => "Clipping",
        "signal.true_peak_over" => "Peaks above full scale between samples",
        "signal.silent" => "Silent",
        "signal.spectral_cutoff" => "Spectrum stops early",
        "signal.dc_offset" => "DC offset",
        "signal.negative_correlation" => "Channels out of phase",
        "signal.mono_as_stereo" => "Mono stored as stereo",
        _ => "Observation",
    }
}

/// A codec as people name it.
pub fn codec_name(codec: &str) -> String {
    match codec {
        "flac" | "mp3" | "aac" | "alac" | "ape" | "mp2" | "ac3" | "dts" => codec.to_uppercase(),
        "vorbis" => "Vorbis".into(),
        "opus" => "Opus".into(),
        "wavpack" => "WavPack".into(),
        c if c.starts_with("pcm_f") => "PCM float".into(),
        c if c.starts_with("pcm_") => "PCM".into(),
        other => other.into(),
    }
}

/// What kind of attention a file needs, for a library row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Clean,
    Warnings,
    Problems,
}

impl Verdict {
    pub fn of(report: &Report) -> Self {
        if !report.problems.is_empty() {
            Self::Problems
        } else if report
            .observations
            .iter()
            .any(|o| o.severity == Some("warning"))
        {
            Self::Warnings
        } else {
            Self::Clean
        }
    }

    pub fn marker(self) -> &'static str {
        match self {
            Self::Clean => "✓",
            Self::Warnings => "▲",
            Self::Problems => "!",
        }
    }

    pub fn tone(self) -> Tone {
        match self {
            Self::Clean => Tone::Signal,
            Self::Warnings => Tone::Caution,
            Self::Problems => Tone::Over,
        }
    }
}

// ---------- headline ----------

pub struct Headline {
    pub name: String,
    /// What decides what kind of file this is: codec, depth or "lossy", rate, channels,
    /// duration, bitrate. Unknown facts are left out.
    pub facts: Vec<String>,
    /// Shown instead of the facts when there are none worth listing (tone `Over`).
    pub warning: Option<String>,
}

pub fn headline(r: &Report) -> Headline {
    let name = f::clean(&r.file.name);
    let a = &r.audio;
    let Some(codec) = a.codec.as_deref() else {
        return Headline {
            name,
            facts: Vec::new(),
            warning: Some("No audio stream TuneLens could read.".into()),
        };
    };
    let mut facts = vec![codec_name(codec)];
    if let Some(depth) = a.bit_depth {
        facts.push(format!("{depth}-bit"));
    } else if a.lossless == Some(false) {
        facts.push("lossy".into());
    }
    facts.push(f::hz(a.sample_rate_hz));
    let channels = a.channels.map(|c| match c {
        1 => "mono".to_owned(),
        2 => "stereo".to_owned(),
        n => format!("{n} channels"),
    });
    if let Some(layout) = a
        .channel_layout
        .clone()
        .filter(|l| !l.is_empty())
        .or(channels)
    {
        facts.push(layout);
    }
    facts.push(f::duration(a.duration_seconds));
    facts.push(f::bitrate(a.stream_bitrate_bps.or(a.container_bitrate_bps)));
    let facts = facts
        .into_iter()
        .filter(|fact| fact != f::DASH)
        .map(|fact| f::clean(&fact))
        .collect();
    Headline {
        name,
        facts,
        warning: None,
    }
}

// ---------- meter bridge ----------

/// The meters' scale: linear in dB from `floor` to `ceiling`.
#[derive(Clone, Copy, Debug)]
pub struct Scale {
    pub floor: f64,
    pub ceiling: f64,
    pub ticks: &'static [f64],
}

impl Scale {
    /// Where `db` falls along the scale, 0 at the floor to 1 at the ceiling (clamped).
    pub fn position(&self, db: f64) -> f64 {
        ((db - self.floor) / (self.ceiling - self.floor)).clamp(0.0, 1.0)
    }

    /// The level at `fraction` of the way along the scale.
    pub fn level(&self, fraction: f64) -> f64 {
        self.floor + fraction * (self.ceiling - self.floor)
    }

    pub fn tick_label(tick: f64) -> String {
        if tick > 0.0 {
            format!("+{tick}")
        } else {
            format!("{tick}")
        }
    }
}

pub const METER_SCALE: Scale = Scale {
    floor: -48.0,
    ceiling: 3.0,
    ticks: &[-48.0, -36.0, -24.0, -18.0, -12.0, -6.0, 0.0, 3.0],
};

/// A level's zone: within range, near full scale (above -6), or over it (above 0).
pub fn zone(db: f64) -> Tone {
    if db > 0.0 {
        Tone::Over
    } else if db > -6.0 {
        Tone::Caution
    } else {
        Tone::Signal
    }
}

pub struct Meter {
    pub name: &'static str,
    /// The level to fill to; None when not measured (or −∞).
    pub db: Option<f64>,
    pub text: String,
    /// The value's tone: its zone, or `Mute` when there's no level.
    pub tone: Tone,
}

#[derive(Debug)]
pub struct Note {
    pub label: &'static str,
    pub value: String,
    pub tone: Tone,
}

pub struct MeterBridge {
    pub scale: Scale,
    pub meters: Vec<Meter>,
    pub notes: Vec<Note>,
}

/// Shown where the meters and spectrum would be when the signal wasn't measured.
pub const NOT_MEASURED: &str = "Not measured: the problems below say why.";

/// True peak's reading when the settings skipped it: short, for the meter's value column.
const TRUE_PEAK_OFF: &str = "off";

fn meter(name: &'static str, db: Option<f64>, text: String) -> Meter {
    let db = db.filter(|d| d.is_finite());
    Meter {
        name,
        db,
        text,
        tone: db.map_or(Tone::Mute, zone),
    }
}

/// Sample peak, true peak, RMS and loudness on one dBFS scale. Showing sample peak and true
/// peak together is the point: a true peak past the 0 line is what the samples miss.
pub fn meter_bridge(r: &Report) -> Option<MeterBridge> {
    let s = r.signal.as_ref()?;
    let loud = r.loudness.as_ref();
    let not_measured = || "not measured".to_owned();
    let meters = vec![
        meter(
            "Sample peak",
            Some(s.sample_peak_dbfs),
            f::db(Some(s.sample_peak_dbfs), "dBFS", 2),
        ),
        meter(
            "True peak",
            loud.and_then(|l| l.true_peak_dbtp),
            loud.map_or_else(not_measured, |l| match l.true_peak_dbtp {
                None => TRUE_PEAK_OFF.into(),
                some => f::db(some, "dBTP", 1),
            }),
        ),
        meter("RMS", Some(s.rms_dbfs), f::db(Some(s.rms_dbfs), "dBFS", 2)),
        meter(
            "Loudness",
            loud.and_then(|l| l.integrated_lufs),
            loud.map_or_else(not_measured, |l| match l.integrated_lufs {
                None => "below gate".into(),
                some => f::db(some, "LUFS", 1),
            }),
        ),
    ];
    let mut notes = vec![Note {
        label: "Crest factor",
        value: f::db(s.crest_factor_db, "dB", 1),
        tone: Tone::Normal,
    }];
    if let Some(l) = loud {
        notes.push(Note {
            label: "Loudness range",
            value: f::db(Some(l.loudness_range_lu), "LU", 1),
            tone: Tone::Normal,
        });
    }
    if s.longest_full_scale_run > 0 {
        let clipped = s.longest_full_scale_run >= 4; // the clipping rule's threshold
        notes.push(Note {
            label: "Full-scale run",
            value: f::thousands(s.longest_full_scale_run),
            tone: if clipped { Tone::Caution } else { Tone::Normal },
        });
    }
    Some(MeterBridge {
        scale: METER_SCALE,
        meters,
        notes,
    })
}

// ---------- spectrum ----------

pub struct Band {
    pub hz: f64,
    /// Level as a fraction of the display range (-90 to 0 dB), 0 to 1.
    pub height: f64,
    /// At or above the band where content stops.
    pub beyond_cutoff: bool,
    /// An axis label for a few landmark bands.
    pub label: Option<&'static str>,
}

pub struct Spectrum {
    pub bands: Vec<Band>,
    /// The first band past the cutoff: where to draw the marker.
    pub cutoff_band: Option<usize>,
    /// The sentence under the spectrum.
    pub note: Vec<Span>,
}

const SPECTRUM_FLOOR: f64 = -90.0;
const SPECTRUM_TOP: f64 = 0.0;

/// Third-octave spectrum, its landmarks, and where content stops (if it stops early).
pub fn spectrum(r: &Report) -> Option<Spectrum> {
    let s = r.signal.as_ref()?;
    if s.spectrum_bands.is_empty() {
        return None;
    }
    let cutoff_band = s
        .spectral_cutoff_hz
        .and_then(|c| s.spectrum_bands.iter().position(|&(hz, _)| hz > c));
    let bands = s
        .spectrum_bands
        .iter()
        .enumerate()
        .map(|(i, &(hz, level))| Band {
            hz,
            height: if level.is_finite() {
                ((level - SPECTRUM_FLOOR) / (SPECTRUM_TOP - SPECTRUM_FLOOR)).clamp(0.0, 1.0)
            } else {
                0.0
            },
            beyond_cutoff: cutoff_band.is_some_and(|c| i >= c),
            label: match hz.round() as u64 {
                31 => Some("31"),
                125 => Some("125"),
                500 => Some("500"),
                2000 => Some("2k"),
                8000 => Some("8k"),
                20159 => Some("20k"),
                _ => None,
            },
        })
        .collect();
    let limit = f::trim_number(f64::from(s.analysis_sample_rate_hz) / 2000.0, 2);
    let note = match s.spectral_cutoff_hz {
        Some(hz) => vec![
            Span::new("Content stops near ", Tone::Mute, false),
            Span::new(format!("{:.1} kHz", hz / 1000.0), Tone::Caution, true),
            Span::new(
                format!(", well below the format's {limit} kHz limit."),
                Tone::Mute,
                false,
            ),
        ],
        None => vec![Span::new(
            format!("Content reaches the format's {limit} kHz limit."),
            Tone::Mute,
            false,
        )],
    };
    Some(Spectrum {
        bands,
        cutoff_band,
        note,
    })
}

// ---------- observations ----------

/// One thing worth knowing about a file: a problem (a stage that couldn't run) or an
/// observation from a rule.
pub struct ObservationView {
    /// "problem", "warning", "info" or "note".
    pub tag: &'static str,
    pub tone: Tone,
    pub strong: bool,
    pub title: String,
    /// The rule ID, for observations.
    pub rule: Option<&'static str>,
    pub why: Option<String>,
    /// "Seen: …", what was measured.
    pub seen: Option<String>,
    pub limitations: Vec<String>,
    /// For problems: the last line of the tool's message.
    pub detail: Option<String>,
}

/// Shown when a file has no observations and no problems.
pub const NOTHING_TO_REPORT: &str = "Nothing to report.";

/// An observed value as plain text: strings unquoted, lists comma-separated.
fn plain_value(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(items) => {
            items.iter().map(plain_value).collect::<Vec<_>>().join(", ")
        }
        serde_json::Value::Null => f::DASH.into(),
        other => other.to_string(),
    }
}

fn observation_view(o: &Observation) -> ObservationView {
    let (tone, strong) = match o.severity {
        Some("warning") => (Tone::Caution, true),
        Some(_) => (Tone::Signal, false),
        None => (Tone::Mute, false),
    };
    let seen: Vec<String> = o
        .observed
        .iter()
        .map(|(k, v)| format!("{} {}", k.replace('_', " "), plain_value(v)))
        .collect();
    ObservationView {
        tag: o.severity.unwrap_or("note"),
        tone,
        strong,
        title: rule_title(o.rule).to_owned(),
        rule: Some(o.rule),
        why: Some(o.why_it_matters.clone()),
        seen: Some(format!("Seen: {}", f::clean(&seen.join("; ")))),
        limitations: o.limitations.clone(),
        detail: None,
    }
}

/// Problems first, then observations, warnings before the rest.
pub fn observations(r: &Report) -> Vec<ObservationView> {
    let problems = r.problems.iter().map(|p| ObservationView {
        tag: "problem",
        tone: Tone::Over,
        strong: true,
        title: f::clean(&p.message),
        rule: None,
        why: None,
        seen: None,
        limitations: Vec::new(),
        detail: p
            .detail
            .as_deref()
            .and_then(|d| d.lines().last())
            .map(f::clean),
    });
    let mut observations: Vec<&Observation> = r.observations.iter().collect();
    observations.sort_by_key(|o| o.severity != Some("warning"));
    problems
        .chain(observations.into_iter().map(observation_view))
        .collect()
}

// ---------- details, tags, raw tags ----------

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Section(String),
    /// `quiet`: a placeholder or reference value, shown muted.
    Field {
        label: String,
        value: String,
        quiet: bool,
    },
}

fn row(label: &str, value: impl Into<String>) -> Row {
    Row::Field {
        label: label.to_owned(),
        value: value.into(),
        quiet: false,
    }
}

fn quiet(label: &str, value: impl Into<String>) -> Row {
    Row::Field {
        label: label.to_owned(),
        value: value.into(),
        quiet: true,
    }
}

fn section(title: &str) -> Row {
    Row::Section(title.to_owned())
}

/// Every property and measurement, grouped.
pub fn details(r: &Report) -> Vec<Row> {
    let (a, file) = (&r.audio, &r.file);
    let mut rows = vec![
        section("File"),
        row("Path", f::clean(&file.path)),
        row("Size", f::human_size(file.size_bytes)),
        row(
            "Extension matches",
            f::yes_no(file.extension_mismatch.map(|m| !m)),
        ),
        section("Stream"),
        row("Container", f::plain(a.container.as_ref())),
        row("Codec", f::plain(a.codec.as_ref())),
        row("Codec profile", f::plain(a.codec_profile.as_ref())),
        row("Lossless codec", f::yes_no(a.lossless)),
        row("Duration", f::duration(a.duration_seconds)),
        row("Stream bitrate", f::bitrate(a.stream_bitrate_bps)),
        row("Container bitrate", f::bitrate(a.container_bitrate_bps)),
        row("Bitrate mode", f::plain(a.bitrate_mode.as_ref())),
        row("Sample rate", f::hz(a.sample_rate_hz)),
        row(
            "Bit depth",
            f::plain(a.bit_depth.map(|d| format!("{d}-bit"))),
        ),
        row("Sample format", f::plain(a.sample_format.as_ref())),
        row("Channels", f::plain(a.channels)),
        row("Channel layout", f::plain(a.channel_layout.as_ref())),
        row("Encoder", f::plain(a.encoder.as_ref())),
        row("Audio streams", a.audio_stream_count.to_string()),
    ];
    let Some(s) = &r.signal else {
        rows.push(section("Signal"));
        rows.push(quiet("", "Not measured: see Observations for why."));
        return rows;
    };
    let samples = (s.decoded_frames * r.audio.channels.unwrap_or(1) as u64).max(1);
    let pct = 100.0 * s.full_scale_samples as f64 / samples as f64;
    rows.extend([
        section("Levels"),
        row("Sample peak", f::db(Some(s.sample_peak_dbfs), "dBFS", 2)),
        row("RMS level", f::db(Some(s.rms_dbfs), "dBFS", 2)),
        quiet("RMS reference", RMS_REFERENCE),
        row("Crest factor", f::db(s.crest_factor_db, "dB", 2)),
        row(
            "Full-scale samples",
            format!("{} ({pct:.4}%)", f::thousands(s.full_scale_samples)),
        ),
        row(
            "Longest full-scale run",
            format!("{} samples", f::thousands(s.longest_full_scale_run)),
        ),
        row(
            "Full-scale threshold",
            f::db(Some(r.signal_settings.full_scale_threshold_dbfs), "dBFS", 2),
        ),
        section("Channels"),
        row(
            "DC offset",
            if s.dc_offset.is_empty() {
                f::DASH.into()
            } else {
                s.dc_offset
                    .iter()
                    .map(|&v| f::signed(v, 5))
                    .collect::<Vec<_>>()
                    .join("   ")
            },
        ),
        row(
            "Balance (left − right)",
            f::db(s.channel_balance_db, "dB", 2),
        ),
        row(
            "Stereo correlation",
            f::plain(
                s.stereo_correlation
                    .map(|c| f::signed(c, 3).trim_start_matches('+').to_owned()),
            ),
        ),
        section("Silence"),
        row("At the start", format!("{:.2} s", s.leading_silence_s)),
        row("At the end", format!("{:.2} s", s.trailing_silence_s)),
        row("Longest gap", format!("{:.2} s", s.longest_inner_silence_s)),
        section("Spectrum"),
        match s.spectral_cutoff_hz {
            None => quiet("Cutoff", "none below Nyquist"),
            Some(hz) => row("Cutoff", format!("{:.1} kHz (estimate)", hz / 1000.0)),
        },
        section("Decoding"),
        row("Decoded frames", f::thousands(s.decoded_frames)),
        row(
            "Analysis sample rate",
            f::hz(Some(s.analysis_sample_rate_hz)),
        ),
    ]); // fmt: skip
    if let Some(l) = &r.loudness {
        rows.extend([
            section("Loudness (EBU R128)"),
            match l.integrated_lufs {
                None => quiet("Integrated", "below the −70 LUFS gate"),
                some => row("Integrated", f::db(some, "LUFS", 1)),
            },
            row("Range", f::db(Some(l.loudness_range_lu), "LU", 1)),
            match l.true_peak_dbtp {
                None => quiet("True peak", "not measured (turned off)"),
                some => row("True peak", f::db(some, "dBTP", 1)),
            },
        ]);
    }
    rows
}

const COMMON_LABELS: [(&str, &str); 12] = [
    ("title", "Title"),
    ("artist", "Artist"),
    ("album", "Album"),
    ("albumartist", "Album artist"),
    ("genre", "Genre"),
    ("date", "Date"),
    ("tracknumber", "Track"),
    ("discnumber", "Disc"),
    ("composer", "Composer"),
    ("conductor", "Conductor"),
    ("organization", "Label"),
    ("copyright", "Copyright"),
]; // fmt: skip

/// The common tags under their usual names, then the artwork.
pub fn tags(r: &Report) -> Vec<Row> {
    let mut rows: Vec<Row> = COMMON_LABELS
        .iter()
        .map(|(key, label)| row(label, f::plain(r.tags.common.get(*key))))
        .collect();
    rows.push(section("Artwork"));
    match &r.tags.artwork {
        None => rows.push(quiet("", "unknown: ffprobe could not read the file")),
        Some(art) if art.is_empty() => rows.push(quiet("", "none embedded")),
        Some(art) => {
            for (n, a) in art.iter().enumerate() {
                let dims = match (a.width, a.height) {
                    (Some(w), Some(h)) => format!("{w} × {h}"),
                    _ => "unknown size".into(),
                };
                let kind = a
                    .kind
                    .as_deref()
                    .unwrap_or("unknown type")
                    .replace('_', " ");
                let mime = a.mime.as_deref().unwrap_or("unknown format");
                rows.push(row(
                    &format!("Picture {}", n + 1),
                    format!("{}   {mime}   {dims}", f::clean(&kind)),
                ));
            }
        }
    }
    rows
}

/// Every tag as stored, one row per value.
pub fn raw_tags(r: &Report) -> Vec<Row> {
    r.tags
        .raw
        .iter()
        .flat_map(|(key, values)| values.iter().map(move |v| row(&f::clean(key), f::clean(v))))
        .collect()
}

// ---------- audit ----------

pub struct Audit {
    pub files: usize,
    pub analyzed: usize,
    pub with_warnings: usize,
    pub with_problems: usize,
    /// (heading, [(value, count)]) most common first.
    pub sections: Vec<(&'static str, Vec<(String, usize)>)>,
}

/// A library at a glance: `files` in it, of which `reports` are analyzed.
pub fn audit(files: usize, reports: &[&Report]) -> Audit {
    let tally = |keys: Vec<String>| {
        let mut counts = BTreeMap::new();
        for key in keys {
            *counts.entry(f::clean(&key)).or_insert(0) += 1;
        }
        let mut sorted: Vec<(String, usize)> = counts.into_iter().collect();
        sorted.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        sorted
    };
    let verdicts: Vec<Verdict> = reports.iter().map(|r| Verdict::of(r)).collect();
    Audit {
        files,
        analyzed: reports.len(),
        with_warnings: verdicts.iter().filter(|&&v| v == Verdict::Warnings).count(),
        with_problems: verdicts.iter().filter(|&&v| v == Verdict::Problems).count(),
        sections: vec![
            (
                "Codecs",
                tally(
                    reports
                        .iter()
                        .map(|r| r.audio.codec.clone().unwrap_or("unknown".into()))
                        .collect(),
                ),
            ),
            (
                "Sample rates",
                tally(
                    reports
                        .iter()
                        .map(|r| f::hz(r.audio.sample_rate_hz))
                        .collect(),
                ),
            ),
            (
                "Observations",
                tally(
                    reports
                        .iter()
                        .flat_map(|r| r.observations.iter().map(|o| rule_title(o.rule).to_owned()))
                        .collect(),
                ),
            ),
        ],
    }
}
