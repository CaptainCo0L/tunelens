//! The terminal adapter for `tunelens::present`: glyphs, colours and wrapping. What to say,
//! and in which tone, comes from `present`; this module only decides how it looks.
//!
//! Colour encodes state and level only: teal is signal within range, amber is near full
//! scale or a warning, red is over full scale or a problem. Labels are quiet; values carry
//! the weight. The terminal's own background is kept.

use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};

use format as f;
pub use tunelens::present::format;
use tunelens::present::{self, Row, Tone, Verdict};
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

fn color(tone: Tone) -> Color {
    match tone {
        Tone::Normal => Color::Reset,
        Tone::Mute => MUTE,
        Tone::Signal => SIGNAL,
        Tone::Caution => CAUTION,
        Tone::Over => OVER,
    }
}

fn style(tone: Tone, strong: bool) -> Style {
    let style = Style::new().fg(color(tone));
    if strong {
        style.add_modifier(Modifier::BOLD)
    } else {
        style
    }
}

fn spans(text: &[present::Span]) -> Line<'static> {
    Line::from(
        text.iter()
            .map(|s| Span::styled(s.text.clone(), style(s.tone, s.strong)))
            .collect::<Vec<_>>(),
    )
}

/// The library row marker: what kind of attention a file needs.
pub fn worst(report: &Report) -> (&'static str, Color) {
    let verdict = Verdict::of(report);
    (verdict.marker(), color(verdict.tone()))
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

/// File name, then the facts that decide what kind of file this is.
pub fn headline(r: &Report) -> Vec<Line<'static>> {
    let headline = present::headline(r);
    let second = match headline.warning {
        Some(warning) => Line::from(warning).fg(OVER),
        None => Line::from(headline.facts.join("   ")),
    };
    vec![Line::from(headline.name).bold(), second]
}

const METER_LABEL: usize = 13;
const METER_VALUE: usize = 13;

/// The dBFS ruler above the meters: tick labels placed where their level falls.
fn ruler(scale: &present::Scale, width: usize) -> Line<'static> {
    let mut cells = vec![' '; width + 4];
    for &tick in scale.ticks {
        let text = present::Scale::tick_label(tick);
        let at = (scale.position(tick) * width as f64).round() as usize;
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

/// One meter: a bar filled to its level with eighth-cell resolution, each cell coloured by
/// the zone it sits in, so a bar that crosses 0 turns red exactly where it goes over.
fn meter(scale: &present::Scale, m: &present::Meter, width: usize) -> Line<'static> {
    const PARTIAL: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
    let filled = m.db.map_or(0.0, |d| scale.position(d) * width as f64);
    let mut spans = vec![label(&format!("{:<METER_LABEL$}", m.name))];
    let zero = scale.position(0.0) * width as f64;
    for cell in 0..width {
        let zone = present::zone(scale.level((cell as f64 + 0.5) / width as f64));
        let fill = (filled - cell as f64).clamp(0.0, 1.0);
        let (glyph, style) = if fill >= 1.0 {
            ("█", Style::new().fg(color(zone)))
        } else if fill > 0.0 {
            (PARTIAL[(fill * 8.0) as usize], Style::new().fg(color(zone)))
        } else if (cell as f64 + 0.5 - zero).abs() < 0.5 {
            ("│", Style::new().fg(RULE)) // full scale, marked on the empty track
        } else {
            ("·", Style::new().fg(RULE))
        };
        spans.push(Span::styled(glyph, style));
    }
    spans.push(Span::styled(
        format!("{:>METER_VALUE$}", m.text),
        style(m.tone, true),
    ));
    Line::from(spans)
}

/// Sample peak, true peak, RMS and loudness on one dBFS scale, then the notes.
pub fn meter_bridge(r: &Report, width: u16) -> Vec<Line<'static>> {
    let bar = (width as usize)
        .saturating_sub(METER_LABEL + METER_VALUE + 1)
        .max(10);
    let Some(bridge) = present::meter_bridge(r) else {
        return vec![Line::from(present::NOT_MEASURED).fg(MUTE)];
    };
    let mut lines = vec![ruler(&bridge.scale, bar)];
    lines.extend(bridge.meters.iter().map(|m| meter(&bridge.scale, m, bar)));
    let mut notes = Vec::new();
    for (n, note) in bridge.notes.iter().enumerate() {
        let gap = if n > 0 { "    " } else { "" };
        notes.push(label(&format!("{gap}{} ", note.label)));
        notes.push(Span::styled(
            note.value.clone(),
            style(note.tone, note.tone != Tone::Normal),
        ));
    }
    lines.push(Line::default());
    lines.push(Line::from(notes));
    lines
}

/// The spectrum as columns with eighth-cell heights, a frequency axis under it, and, when
/// content stops early, an amber marker down the column where it stops.
pub fn spectrum_lines(r: &Report, width: u16, height: u16) -> Option<Vec<Line<'static>>> {
    const EIGHTHS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
    let spectrum = present::spectrum(r)?;
    let bands = &spectrum.bands;
    if height < 2 {
        return None;
    }
    let cols = ((width as usize) / bands.len()).clamp(1, 3);
    let bar = if cols == 3 { 2 } else { cols }; // a one-column gap only when it fits
    let rows = (height - 1) as usize; // the last line is the axis
    let mut lines = Vec::with_capacity(rows + 1);
    for row in 0..rows {
        let mut spans = Vec::new();
        for (i, band) in bands.iter().enumerate() {
            let eighths = (band.height * rows as f64 * 8.0).round() as usize;
            let from_bottom = rows - 1 - row;
            let cell = eighths.saturating_sub(from_bottom * 8).min(8);
            if spectrum.cutoff_band == Some(i) && cell == 0 {
                // The marker: where content stops.
                spans.push(Span::styled(
                    format!("{:<cols$}", "┊"),
                    Style::new().fg(CAUTION),
                ));
                continue;
            }
            let color = if band.beyond_cutoff { RULE } else { SIGNAL };
            spans.push(Span::styled(
                EIGHTHS[cell].repeat(bar),
                Style::new().fg(color),
            ));
            spans.push(Span::from(" ".repeat(cols - bar)));
        }
        lines.push(Line::from(spans));
    }
    // Axis: each landmark label at the column where its band starts.
    let mut axis = vec![' '; bands.len() * cols + 6];
    for (i, band) in bands.iter().enumerate() {
        for (k, c) in band.label.unwrap_or("").chars().enumerate() {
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
    present::spectrum(r).map_or_else(Line::default, |s| spans(&s.note))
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

fn tag(view: &present::ObservationView) -> Span<'static> {
    Span::styled(
        format!("{:<GUTTER$}", view.tag),
        style(view.tone, view.strong),
    )
}

/// One entry per observation, worst first, for the Overview.
pub fn observation_summary(r: &Report, width: u16) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for view in present::observations(r) {
        out.extend(hanging(Some(tag(&view)), &view.title, Style::new(), width));
    }
    if out.is_empty() {
        out.push(Line::from(label(present::NOTHING_TO_REPORT)));
    }
    out
}

// ---------- details, tags, raw ----------

/// (label, value) rows for the two-column tabs; a row with an empty label is a heading.
pub type Rows = Vec<(String, Line<'static>)>;

fn lines(rows: Vec<Row>) -> Rows {
    rows.into_iter()
        .map(|row| match row {
            Row::Section(title) => (String::new(), Line::from(title).bold()),
            Row::Field {
                label,
                value,
                quiet: true,
            } => (label, Line::from(value).fg(MUTE)),
            Row::Field { label, value, .. } => (label, Line::from(value)),
        })
        .collect()
}

pub fn detail_rows(r: &Report) -> Rows {
    lines(present::details(r))
}

pub fn tag_rows(r: &Report) -> Rows {
    lines(present::tags(r))
}

pub fn raw_rows(r: &Report) -> Rows {
    lines(present::raw_tags(r))
}

// ---------- observations, audit ----------

pub fn observation_lines(r: &Report, width: u16) -> Vec<Line<'static>> {
    let views = present::observations(r);
    let mut out = Vec::new();
    if views.is_empty() {
        out.push(Line::from(label("Nothing to report for this file.")));
    }
    let quiet = Style::new().fg(MUTE);
    let problems = views.iter().take_while(|v| v.rule.is_none()).count();
    if problems > 0 {
        out.push(heading("Couldn't look", width));
    }
    for (n, view) in views.iter().enumerate() {
        let mut title = hanging(Some(tag(view)), &view.title, Style::new().bold(), width);
        match view.rule {
            None => out.extend(title),
            // The rule ID sits beside the title when it fits, otherwise on its own line.
            Some(rule) => {
                let id = Span::styled(rule.to_owned(), Style::new().fg(RULE));
                match title.last_mut() {
                    Some(last) if last.width() + 3 + rule.len() <= width as usize => {
                        last.spans.extend([Span::from("   "), id]);
                        out.extend(title);
                    }
                    _ => {
                        out.extend(title);
                        out.push(Line::from(vec![Span::from(" ".repeat(GUTTER)), id]));
                    }
                }
            }
        }
        if let Some(detail) = &view.detail {
            out.extend(hanging(None, detail, quiet, width));
        }
        if let Some(why) = &view.why {
            out.extend(hanging(None, why, Style::new(), width));
        }
        if let Some(seen) = &view.seen {
            out.extend(hanging(None, seen, quiet, width));
        }
        for limitation in &view.limitations {
            out.extend(hanging(
                None,
                &format!("But: {limitation}"),
                quiet.add_modifier(Modifier::ITALIC),
                width,
            ));
        }
        // Problems sit together; each observation is set apart.
        if view.rule.is_some() || n + 1 == problems {
            out.push(Line::default());
        }
    }
    out
}

pub fn audit_lines(total: usize, reports: &[&Report], width: u16) -> Vec<Line<'static>> {
    let audit = present::audit(total, reports);
    let mut out = vec![
        Line::from(vec![
            Span::from(f::thousands(audit.files as u64)).bold(),
            label(" files   "),
            Span::from(f::thousands(audit.analyzed as u64)).bold(),
            label(" analyzed   "),
            Span::styled(
                f::thousands(audit.with_warnings as u64),
                Style::new().fg(CAUTION).bold(),
            ),
            label(" with warnings   "),
            Span::styled(
                f::thousands(audit.with_problems as u64),
                Style::new().fg(OVER).bold(),
            ),
            label(" couldn't be read fully"),
        ]),
        Line::default(),
    ];
    for (title, counts) in audit.sections {
        out.push(heading(title, width));
        if counts.is_empty() {
            out.push(Line::from(label("Nothing analyzed yet.")));
        }
        for (value, n) in counts {
            out.push(Line::from(vec![
                Span::from(format!("{n:>6}  ")).bold(),
                Span::from(value),
            ]));
        }
        out.push(Line::default());
    }
    out
}
