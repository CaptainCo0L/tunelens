//! Presentation: theme, report panes, the meter bridge and the spectrum. Renders only;
//! computes nothing about the audio.
//!
//! Colour encodes state and level only: teal is signal within range, amber is near full
//! scale or a warning, red is over full scale or a problem. Labels are quiet; values carry
//! the weight. The terminal's own background is kept.

pub mod format;

use std::collections::BTreeMap;

use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};

use format as f;
use tunelens::assessment::Observation;
use tunelens::export::RMS_REFERENCE;
use tunelens::report::Report;

pub mod theme {
    use ratatui::style::Color;

    pub const MUTE: Color = Color::Rgb(138, 143, 152);
    pub const RULE: Color = Color::Rgb(58, 63, 71);
    pub const SIGNAL: Color = Color::Rgb(79, 179, 169);
    pub const CAUTION: Color = Color::Rgb(227, 179, 65);
    pub const OVER: Color = Color::Rgb(229, 83, 75);
    pub const SELECT: Color = Color::Rgb(45, 79, 103);
}
use theme::{CAUTION, MUTE, OVER, RULE, SIGNAL};

pub const TAB_TITLES: [&str; 6] = [
    "Overview",
    "Details",
    "Tags",
    "Observations",
    "Raw tags",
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

pub fn severity_style(severity: Option<&str>) -> Style {
    match severity {
        Some("warning") => Style::new().fg(CAUTION).add_modifier(Modifier::BOLD),
        Some(_) => Style::new().fg(SIGNAL),
        None => Style::new().fg(MUTE),
    }
}

/// The library row marker: what kind of attention a file needs.
pub fn worst(report: &Report) -> (&'static str, Color) {
    if !report.problems.is_empty() {
        ("!", OVER)
    } else if report
        .observations
        .iter()
        .any(|o| o.severity == Some("warning"))
    {
        ("▲", CAUTION)
    } else {
        ("✓", SIGNAL)
    }
}

fn label(text: &str) -> Span<'static> {
    Span::styled(text.to_owned(), Style::new().fg(MUTE))
}

/// A section heading inside a pane: a word and a hairline to the edge.
pub fn heading(text: &str, width: u16) -> Line<'static> {
    let rule = "─".repeat((width as usize).saturating_sub(text.chars().count() + 1));
    Line::from(vec![
        Span::from(text.to_owned()).bold(),
        Span::styled(format!(" {rule}"), Style::new().fg(RULE)),
    ])
}

// ---------- overview ----------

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

/// File name, then the facts that decide what kind of file this is, in aligned columns.
pub fn headline(r: &Report) -> Vec<Line<'static>> {
    let a = &r.audio;
    let mut facts: Vec<String> = Vec::new();
    facts.push(
        a.codec
            .as_deref()
            .map_or("unknown codec".into(), codec_name),
    );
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
    if a.codec.is_none() {
        // Nothing to list: say so rather than show a row of placeholders.
        return vec![
            Line::from(f::clean(&r.file.name)).bold(),
            Line::from("No audio stream TuneLens could read.").fg(OVER),
        ];
    }
    let mut detail = Vec::new();
    for (n, fact) in facts.into_iter().filter(|fact| fact != f::DASH).enumerate() {
        if n > 0 {
            detail.push(Span::from("   "));
        }
        detail.push(Span::from(f::clean(&fact)));
    }
    vec![
        Line::from(f::clean(&r.file.name)).bold(),
        Line::from(detail),
    ]
}

/// Meter scale: linear in dB from FLOOR to CEILING; zones change at -6 and 0.
const METER_FLOOR: f64 = -48.0;
const METER_CEILING: f64 = 3.0;
const TICKS: [f64; 8] = [-48.0, -36.0, -24.0, -18.0, -12.0, -6.0, 0.0, 3.0];
const METER_LABEL: usize = 13;
const METER_VALUE: usize = 13;

fn zone(db: f64) -> Color {
    if db > 0.0 {
        OVER
    } else if db > -6.0 {
        CAUTION
    } else {
        SIGNAL
    }
}

fn column(db: f64, width: usize) -> f64 {
    ((db - METER_FLOOR) / (METER_CEILING - METER_FLOOR)).clamp(0.0, 1.0) * width as f64
}

/// The dBFS ruler above the meters: tick labels placed where their level falls.
fn ruler(width: usize) -> Line<'static> {
    let mut cells = vec![' '; width + 4];
    for tick in TICKS {
        let text = if tick > 0.0 {
            format!("+{tick}")
        } else {
            format!("{tick}")
        };
        let at = column(tick, width).round() as usize;
        let start = at
            .saturating_sub(text.len() / 2)
            .min(width + 4 - text.len());
        if cells[start.saturating_sub(1)..(start + text.len() + 1).min(cells.len())]
            .iter()
            .all(|&c| c == ' ')
        {
            for (i, c) in text.chars().enumerate() {
                cells[start + i] = c;
            }
        }
    }
    let ruler: String = cells.into_iter().collect();
    Line::from(vec![
        Span::from(" ".repeat(METER_LABEL)),
        Span::styled(ruler, Style::new().fg(MUTE)),
    ])
}

/// One meter: a bar filled to `db` with eighth-cell resolution, each cell coloured by the
/// zone it sits in, so a bar that crosses 0 turns red exactly where it goes over.
fn meter(name: &str, db: Option<f64>, value: String, width: usize) -> Line<'static> {
    const PARTIAL: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
    let filled = db
        .filter(|d| d.is_finite())
        .map_or(0.0, |d| column(d, width));
    let mut spans = vec![label(&format!("{name:<METER_LABEL$}"))];
    for cell in 0..width {
        let level =
            METER_FLOOR + (cell as f64 + 0.5) / width as f64 * (METER_CEILING - METER_FLOOR);
        let fill = (filled - cell as f64).clamp(0.0, 1.0);
        let (glyph, style) = if fill >= 1.0 {
            ("█", Style::new().fg(zone(level)))
        } else if fill > 0.0 {
            (PARTIAL[(fill * 8.0) as usize], Style::new().fg(zone(level)))
        } else if (level - 0.0).abs() < (METER_CEILING - METER_FLOOR) / width as f64 / 2.0 {
            ("│", Style::new().fg(RULE)) // full scale, marked on the empty track
        } else {
            ("·", Style::new().fg(RULE))
        };
        spans.push(Span::styled(glyph, style));
    }
    let color = db.filter(|d| d.is_finite()).map_or(MUTE, zone);
    spans.push(Span::styled(
        format!("{value:>METER_VALUE$}"),
        Style::new().fg(color).add_modifier(Modifier::BOLD),
    ));
    Line::from(spans)
}

/// Sample peak, true peak, RMS and loudness on one dBFS scale. Showing sample peak and true
/// peak together is the point: a true peak past the 0 line is what the samples miss.
pub fn meter_bridge(r: &Report, width: u16) -> Vec<Line<'static>> {
    let bar = (width as usize)
        .saturating_sub(METER_LABEL + METER_VALUE + 1)
        .max(10);
    let Some(s) = &r.signal else {
        return vec![Line::from("Not measured: the problems below say why.").fg(MUTE)];
    };
    let loud = r.loudness.as_ref();
    let mut lines = vec![
        ruler(bar),
        meter(
            "Sample peak",
            Some(s.sample_peak_dbfs),
            f::db(Some(s.sample_peak_dbfs), "dBFS", 2),
            bar,
        ),
        meter(
            "True peak",
            loud.map(|l| l.true_peak_dbtp),
            loud.map_or("not measured".into(), |l| {
                f::db(Some(l.true_peak_dbtp), "dBTP", 1)
            }),
            bar,
        ),
        meter(
            "RMS",
            Some(s.rms_dbfs),
            f::db(Some(s.rms_dbfs), "dBFS", 2),
            bar,
        ),
        meter(
            "Loudness",
            loud.and_then(|l| l.integrated_lufs),
            loud.map_or("not measured".into(), |l| match l.integrated_lufs {
                None => "below gate".into(),
                some => f::db(some, "LUFS", 1),
            }),
            bar,
        ),
    ];
    let mut notes = vec![
        label("Crest factor "),
        Span::from(f::db(s.crest_factor_db, "dB", 1)),
    ];
    if let Some(l) = loud {
        notes.extend([
            label("    Loudness range "),
            Span::from(f::db(Some(l.loudness_range_lu), "LU", 1)),
        ]);
    }
    if s.longest_full_scale_run > 0 {
        let clipped = s.longest_full_scale_run >= 4; // the clipping rule's threshold
        notes.extend([
            label("    Full-scale run "),
            Span::styled(
                f::thousands(s.longest_full_scale_run),
                if clipped {
                    Style::new().fg(CAUTION).bold()
                } else {
                    Style::new()
                },
            ),
        ]);
    }
    lines.push(Line::default());
    lines.push(Line::from(notes));
    lines
}

/// Third-octave spectrum drawn as columns with eighth-cell heights, a frequency axis under
/// it, and, when content stops early, an amber marker down the column where it stops, so a
/// lossy-looking wall reads as an event rather than as empty space.
pub fn spectrum_lines(r: &Report, width: u16, height: u16) -> Option<Vec<Line<'static>>> {
    const EIGHTHS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
    const FLOOR: f64 = -90.0;
    const TOP: f64 = 0.0;
    let s = r.signal.as_ref()?;
    let bands = &s.spectrum_bands;
    if bands.is_empty() || height < 2 {
        return None;
    }
    let cols = ((width as usize) / bands.len()).clamp(1, 3);
    let bar = if cols == 3 { 2 } else { cols }; // a one-column gap only when it fits
    let rows = (height - 1) as usize; // the last line is the axis
    let cutoff_band = s
        .spectral_cutoff_hz
        .and_then(|c| bands.iter().position(|&(hz, _)| hz > c));
    let mut lines = Vec::with_capacity(rows + 1);
    for row in 0..rows {
        let mut spans = Vec::new();
        for (i, &(_, level)) in bands.iter().enumerate() {
            let fraction = if level.is_finite() {
                ((level - FLOOR) / (TOP - FLOOR)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let eighths = (fraction * rows as f64 * 8.0).round() as usize;
            let from_bottom = rows - 1 - row;
            let cell = eighths.saturating_sub(from_bottom * 8).min(8);
            let beyond = cutoff_band.is_some_and(|c| i >= c);
            if cutoff_band == Some(i) && cell == 0 {
                // The marker: where content stops.
                spans.push(Span::styled(
                    format!("{:<cols$}", "┊"),
                    Style::new().fg(CAUTION),
                ));
                continue;
            }
            let color = if beyond { RULE } else { SIGNAL };
            spans.push(Span::styled(
                EIGHTHS[cell].repeat(bar),
                Style::new().fg(color),
            ));
            spans.push(Span::from(" ".repeat(cols - bar)));
        }
        lines.push(Line::from(spans));
    }
    // Axis: label a few bands at the column where they start.
    let mut axis = vec![' '; bands.len() * cols + 6];
    for (i, &(hz, _)) in bands.iter().enumerate() {
        let text = match hz.round() as u64 {
            31 => "31",
            125 => "125",
            500 => "500",
            2000 => "2k",
            8000 => "8k",
            20159 => "20k",
            _ => continue,
        };
        for (k, c) in text.chars().enumerate() {
            if let Some(slot) = axis.get_mut(i * cols + k) {
                *slot = c;
            }
        }
    }
    let axis: String = axis.into_iter().collect();
    lines.push(Line::from(vec![
        Span::styled(axis.trim_end().to_owned(), Style::new().fg(MUTE)),
        label("  Hz"),
    ]));
    Some(lines)
}

/// The sentence under the spectrum.
pub fn spectrum_note(r: &Report) -> Line<'static> {
    let Some(s) = &r.signal else {
        return Line::default();
    };
    let limit = f::trim_number(f64::from(s.analysis_sample_rate_hz) / 2000.0, 2);
    match s.spectral_cutoff_hz {
        Some(hz) => Line::from(vec![
            label("Content stops near "),
            Span::styled(
                format!("{:.1} kHz", hz / 1000.0),
                Style::new().fg(CAUTION).bold(),
            ),
            label(&format!(", well below the format's {limit} kHz limit.")),
        ]),
        None => Line::from(label(&format!(
            "Content reaches the format's {limit} kHz limit."
        ))),
    }
}

const GUTTER: usize = 9; // the severity column

/// Word-wrap `text` to `width`, starting at the gutter; continuation lines keep the indent.
/// `first` (if any) occupies the gutter of the first line.
fn hanging(
    first: Option<Span<'static>>,
    text: &str,
    style: Style,
    width: u16,
) -> Vec<Line<'static>> {
    let room = (width as usize).saturating_sub(GUTTER).max(20);
    let mut rows: Vec<String> = vec![String::new()];
    for word in text.split_whitespace() {
        let current = rows.last_mut().expect("at least one row");
        if !current.is_empty() && current.chars().count() + 1 + word.chars().count() > room {
            rows.push(word.to_owned());
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        }
    }
    let mut first = first;
    rows.into_iter()
        .map(|row| {
            let gutter = first
                .take()
                .unwrap_or_else(|| Span::from(" ".repeat(GUTTER)));
            Line::from(vec![gutter, Span::styled(row, style)])
        })
        .collect()
}

fn severity_tag(severity: Option<&str>) -> Span<'static> {
    Span::styled(
        format!("{:<GUTTER$}", severity.unwrap_or("note")),
        severity_style(severity),
    )
}

fn problem_tag() -> Span<'static> {
    Span::styled(
        format!("{:<GUTTER$}", "problem"),
        Style::new().fg(OVER).bold(),
    )
}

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

fn worst_first(r: &Report) -> Vec<&Observation> {
    let mut observations: Vec<&Observation> = r.observations.iter().collect();
    observations.sort_by_key(|o| o.severity != Some("warning"));
    observations
}

/// One entry per observation, worst first, for the Overview.
pub fn observation_summary(r: &Report, width: u16) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for p in &r.problems {
        out.extend(hanging(
            Some(problem_tag()),
            &f::clean(&p.message),
            Style::new(),
            width,
        ));
    }
    for o in worst_first(r) {
        out.extend(hanging(
            Some(severity_tag(o.severity)),
            rule_title(o.rule),
            Style::new(),
            width,
        ));
    }
    if out.is_empty() {
        out.push(Line::from(label("Nothing to report.")));
    }
    out
}

// ---------- details, tags, raw ----------

/// (label, value) rows for the two-column tabs; a row with an empty label is a heading.
pub type Rows = Vec<(String, Line<'static>)>;

fn row(label: &str, value: impl Into<String>) -> (String, Line<'static>) {
    (label.to_owned(), Line::from(value.into()))
}

fn quiet(label: &str, value: impl Into<String>) -> (String, Line<'static>) {
    (label.to_owned(), Line::from(value.into()).fg(MUTE))
}

fn section(title: &str) -> (String, Line<'static>) {
    (String::new(), Line::from(title.to_owned()).bold())
}

pub fn detail_rows(r: &Report) -> Rows {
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
            row("True peak", f::db(Some(l.true_peak_dbtp), "dBTP", 1)),
        ]);
    }
    rows
}

pub fn tag_rows(r: &Report) -> Rows {
    let mut rows: Rows = COMMON_LABELS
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

pub fn raw_rows(r: &Report) -> Rows {
    r.tags
        .raw
        .iter()
        .flat_map(|(key, values)| values.iter().map(move |v| row(&f::clean(key), f::clean(v))))
        .collect()
}

// ---------- observations, audit ----------

pub fn observation_lines(r: &Report, width: u16) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    if r.observations.is_empty() && r.problems.is_empty() {
        out.push(Line::from(label("Nothing to report for this file.")));
    }
    let quiet = Style::new().fg(MUTE);
    if !r.problems.is_empty() {
        out.push(heading("Couldn't look", width));
        for p in &r.problems {
            out.extend(hanging(
                Some(problem_tag()),
                &f::clean(&p.message),
                Style::new().bold(),
                width,
            ));
            if let Some(last) = p.detail.as_deref().and_then(|d| d.lines().last()) {
                out.extend(hanging(None, &f::clean(last), quiet, width));
            }
        }
        out.push(Line::default());
    }
    for o in worst_first(r) {
        let mut title = hanging(
            Some(severity_tag(o.severity)),
            rule_title(o.rule),
            Style::new().bold(),
            width,
        );
        // The rule ID sits beside the title when it fits, otherwise on its own line.
        let id = Span::styled(o.rule.to_owned(), Style::new().fg(RULE));
        match title.last_mut() {
            Some(last) if last.width() + 3 + o.rule.len() <= width as usize => {
                last.spans.extend([Span::from("   "), id]);
                out.extend(title);
            }
            _ => {
                out.extend(title);
                out.push(Line::from(vec![Span::from(" ".repeat(GUTTER)), id]));
            }
        }
        out.extend(hanging(None, &o.why_it_matters, Style::new(), width));
        let observed: Vec<String> = o
            .observed
            .iter()
            .map(|(k, v)| format!("{} {}", k.replace('_', " "), plain_value(v)))
            .collect();
        out.extend(hanging(
            None,
            &format!("Seen: {}", f::clean(&observed.join("; "))),
            quiet,
            width,
        ));
        for limitation in &o.limitations {
            out.extend(hanging(
                None,
                &format!("But: {limitation}"),
                quiet.add_modifier(Modifier::ITALIC),
                width,
            ));
        }
        out.push(Line::default());
    }
    out
}

pub fn audit_lines(total: usize, reports: &[&Report], width: u16) -> Vec<Line<'static>> {
    let with_problems = reports.iter().filter(|r| !r.problems.is_empty()).count();
    let with_warnings = reports.iter().filter(|r| worst(r).0 == "▲").count();
    let mut out = vec![
        Line::from(vec![
            Span::from(f::thousands(total as u64)).bold(),
            label(" files   "),
            Span::from(f::thousands(reports.len() as u64)).bold(),
            label(" analyzed   "),
            Span::styled(
                f::thousands(with_warnings as u64),
                Style::new().fg(CAUTION).bold(),
            ),
            label(" with warnings   "),
            Span::styled(
                f::thousands(with_problems as u64),
                Style::new().fg(OVER).bold(),
            ),
            label(" couldn't be read fully"),
        ]),
        Line::default(),
    ];
    let mut section = |title: &str, counts: BTreeMap<String, usize>| {
        out.push(heading(title, width));
        let mut sorted: Vec<_> = counts.into_iter().collect();
        sorted.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        if sorted.is_empty() {
            out.push(Line::from(label("Nothing analyzed yet.")));
        }
        for (value, n) in sorted {
            out.push(Line::from(vec![
                Span::from(format!("{n:>6}  ")).bold(),
                Span::from(f::clean(&value)),
            ]));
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
        "Observations",
        count(
            reports
                .iter()
                .flat_map(|r| r.observations.iter().map(|o| rule_title(o.rule).to_owned()))
                .collect(),
        ),
    );
    out
}
