//! Report panes as rows of text. Renders only; computes nothing.

pub mod format;

use std::collections::BTreeMap;

use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};

use crate::export::RMS_REFERENCE;
use crate::report::Report;
use format as f;

pub const TAB_TITLES: [&str; 6] = [
    "Overview",
    "Tags",
    "Signal",
    "Observations",
    "Raw Tags",
    "Audit",
];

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

const SPECTRUM_FLOOR_DB: f64 = -90.0;
const SPECTRUM_WIDTH: f64 = 40.0;

/// (label, value) rows for the two-column tabs.
pub type Rows = Vec<(String, Line<'static>)>;

fn row(label: &str, value: impl Into<String>) -> (String, Line<'static>) {
    (label.to_owned(), Line::from(value.into()))
}

fn dim(label: &str, value: impl Into<String>) -> (String, Line<'static>) {
    (
        label.to_owned(),
        Line::from(value.into()).style(Style::new().fg(Color::DarkGray)),
    )
}

pub fn overview_rows(r: &Report) -> Rows {
    let (a, file) = (&r.audio, &r.file);
    vec![
        row("File", f::clean(&file.name)),
        row("Path", f::clean(&file.path)),
        row("Size", f::human_size(file.size_bytes)),
        row("Container", f::plain(a.container.as_ref())),
        row(
            "Extension matches",
            f::yes_no(file.extension_mismatch.map(|m| !m)),
        ),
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
    ]
}

pub fn tag_rows(r: &Report) -> Rows {
    let mut rows: Rows = COMMON_LABELS
        .iter()
        .map(|(key, label)| row(label, f::plain(r.tags.common.get(*key))))
        .collect();
    match &r.tags.artwork {
        None => rows.push(dim("Artwork", "unknown (ffprobe could not read the file)")),
        Some(art) if art.is_empty() => rows.push(dim("Artwork", "none embedded")),
        Some(art) => {
            for (n, a) in art.iter().enumerate() {
                let dims = match (a.width, a.height) {
                    (Some(w), Some(h)) => format!("{w}×{h}"),
                    _ => "unknown size".into(),
                };
                let kind = a.kind.as_deref().unwrap_or("unknown type");
                let mime = a.mime.as_deref().unwrap_or("?");
                rows.push(row(
                    &format!("Artwork {}", n + 1),
                    format!("{} · {mime} · {dims}", f::clean(kind)),
                ));
            }
        }
    }
    rows
}

pub fn signal_rows(r: &Report) -> Rows {
    let Some(s) = &r.signal else {
        return vec![dim(
            "Signal",
            "not measured — see Observations for the problem",
        )];
    };
    let samples = (s.decoded_frames * r.audio.channels.unwrap_or(1) as u64).max(1);
    let pct = 100.0 * s.full_scale_samples as f64 / samples as f64;
    let dc: Vec<String> = s.dc_offset.iter().map(|v| format!("{v:+.5}")).collect();
    let mut rows = vec![
        row("Sample peak", f::db(Some(s.sample_peak_dbfs), "dBFS", 2)),
        row("RMS level", f::db(Some(s.rms_dbfs), "dBFS", 2)),
        row("Crest factor", f::db(s.crest_factor_db, "dB", 2)),
        row(
            "Full-scale samples",
            format!("{}  ({pct:.4}%)", f::thousands(s.full_scale_samples)),
        ),
        row(
            "Longest full-scale run",
            format!("{} samples", f::thousands(s.longest_full_scale_run)),
        ),
        row(
            "Full-scale threshold",
            f::db(Some(r.signal_settings.full_scale_threshold_dbfs), "dBFS", 2),
        ),
        row("Decoded frames", f::thousands(s.decoded_frames)),
        row(
            "Analysis sample rate",
            f::hz(Some(s.analysis_sample_rate_hz)),
        ),
        dim("RMS reference", RMS_REFERENCE),
        row(
            "DC offset",
            if dc.is_empty() {
                f::DASH.into()
            } else {
                dc.join(" / ")
            },
        ),
        row(
            "Channel balance (L−R)",
            f::db(s.channel_balance_db, "dB", 2),
        ),
        row(
            "Stereo correlation",
            f::plain(s.stereo_correlation.map(|c| format!("{c:.3}"))),
        ),
        row("Leading silence", format!("{:.2} s", s.leading_silence_s)),
        row("Trailing silence", format!("{:.2} s", s.trailing_silence_s)),
        row(
            "Longest inner silence",
            format!("{:.2} s", s.longest_inner_silence_s),
        ),
        match s.spectral_cutoff_hz {
            None => dim("Spectral cutoff", "none below Nyquist"),
            Some(hz) => row(
                "Spectral cutoff",
                format!("{:.1} kHz (estimate)", hz / 1000.0),
            ),
        },
    ];
    match &r.loudness {
        None => rows.push(dim("Loudness", "not measured")),
        Some(l) => {
            rows.push(match l.integrated_lufs {
                None => dim("Integrated loudness", "below the −70 LUFS gate"),
                some => row("Integrated loudness", f::db(some, "LUFS", 1)),
            });
            rows.push(row(
                "Loudness range",
                f::db(Some(l.loudness_range_lu), "LU", 1),
            ));
            rows.push(row("True peak", f::db(Some(l.true_peak_dbtp), "dBTP", 1)));
            rows.push(dim(
                "Loudness standard",
                "EBU R128 / ITU-R BS.1770 (FFmpeg ebur128)",
            ));
        }
    }
    if s.spectrum_bands.is_empty() {
        rows.push(dim("Spectrum", "too short to measure"));
    }
    for (n, &(hz, level)) in s.spectrum_bands.iter().enumerate() {
        let band = if hz >= 1000.0 {
            format!("{} kHz", f::trim_number(hz / 1000.0, 2))
        } else {
            format!("{} Hz", f::trim_number(hz, 1))
        };
        let fill = if level.is_finite() {
            (1.0 - level / SPECTRUM_FLOOR_DB).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let bar = "█".repeat((fill * SPECTRUM_WIDTH).round() as usize);
        let value = if level.is_finite() {
            format!(" {level:.1} dB")
        } else {
            " −∞".into()
        };
        let label = if n == 0 {
            format!("Spectrum  {band}")
        } else {
            band
        };
        rows.push((
            label,
            Line::from(vec![Span::from(bar).cyan(), Span::from(value).dark_gray()]),
        ));
    }
    rows
}

pub fn raw_rows(r: &Report) -> Rows {
    r.tags
        .raw
        .iter()
        .flat_map(|(key, values)| values.iter().map(move |v| row(&f::clean(key), f::clean(v))))
        .collect()
}

pub fn observation_lines(r: &Report) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    if r.observations.is_empty() {
        out.push(Line::from("No observations.").dark_gray());
    }
    for o in &r.observations {
        let (badge, color) = match o.severity {
            Some("warning") => (" WARNING ", Color::Yellow),
            Some(_) => (" INFO ", Color::Cyan),
            None => (" NOTE ", Color::DarkGray),
        };
        out.push(Line::from(vec![
            Span::styled(
                badge,
                Style::new()
                    .fg(Color::Black)
                    .bg(color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::from(format!(" {}", o.rule)).bold(),
        ]));
        out.push(Line::from(format!("  {}", o.why_it_matters)));
        let observed: Vec<String> = o.observed.iter().map(|(k, v)| format!("{k}={v}")).collect();
        out.push(Line::from(format!("  Observed: {}", f::clean(&observed.join(", ")))).dark_gray());
        for limitation in &o.limitations {
            out.push(
                Line::from(format!("  Limitation: {limitation}"))
                    .dark_gray()
                    .italic(),
            );
        }
        out.push(Line::default());
    }
    if !r.problems.is_empty() {
        out.push(Line::from("Problems").red().bold());
        for p in &r.problems {
            out.push(Line::from(vec![
                Span::from(format!("  [{}] ", p.stage)).red(),
                Span::from(f::clean(&p.message)),
            ]));
            if let Some(last) = p.detail.as_deref().and_then(|d| d.lines().last()) {
                out.push(Line::from(format!("    {}", f::clean(last))).dark_gray());
            }
        }
    }
    out
}

pub fn audit_lines(total: usize, reports: &[&Report]) -> Vec<Line<'static>> {
    let with_problems = reports.iter().filter(|r| !r.problems.is_empty()).count();
    let mut out = vec![
        Line::from(format!(
            "Files: {}   Analyzed: {}   With problems: {}",
            f::thousands(total as u64),
            f::thousands(reports.len() as u64),
            f::thousands(with_problems as u64)
        ))
        .bold(),
        Line::default(),
    ];
    let mut section = |title: &str, counts: BTreeMap<String, usize>| {
        out.push(Line::from(title.to_owned()).bold().underlined());
        let mut sorted: Vec<_> = counts.into_iter().collect();
        sorted.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        if sorted.is_empty() {
            out.push(Line::from(format!("  {}", f::DASH)).dark_gray());
        }
        for (value, n) in sorted {
            out.push(Line::from(format!("  {n:>6}  {}", f::clean(&value))));
        }
        out.push(Line::default());
    };
    let count = |keys: Vec<String>| {
        let mut map = BTreeMap::new();
        for key in keys {
            *map.entry(key).or_insert(0) += 1;
        }
        map
    };
    section(
        "Codecs",
        count(
            reports
                .iter()
                .map(|r| r.audio.codec.clone().unwrap_or("unknown".into()))
                .collect(),
        ),
    );
    section(
        "Sample rates",
        count(
            reports
                .iter()
                .map(|r| f::hz(r.audio.sample_rate_hz))
                .collect(),
        ),
    );
    section(
        "Observations by rule",
        count(
            reports
                .iter()
                .flat_map(|r| r.observations.iter().map(|o| o.rule.to_owned()))
                .collect(),
        ),
    );
    out
}
