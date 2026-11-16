//! The plain-text adapter for `tunelens::present`: reports as lines for a terminal or a
//! pipe. Colour (24-bit ANSI) only when asked for; the words and tones come from `present`.

use std::fmt::Write as _;

use tunelens::present::{self, Row, Scale, Tone, Verdict, format as f};
use tunelens::report::Report;

/// Writes text in a tone, with ANSI colour when enabled.
#[derive(Clone, Copy)]
pub struct Paint {
    pub colour: bool,
}

impl Paint {
    pub fn tone(self, text: &str, tone: Tone, strong: bool) -> String {
        let rgb = match tone {
            Tone::Normal => None,
            Tone::Mute => Some((138, 143, 152)),
            Tone::Signal => Some((79, 179, 169)),
            Tone::Caution => Some((227, 179, 65)),
            Tone::Over => Some((229, 83, 75)),
        };
        if !self.colour || (rgb.is_none() && !strong) {
            return text.to_owned();
        }
        let mut codes = Vec::new();
        if strong {
            codes.push("1".to_owned());
        }
        if let Some((r, g, b)) = rgb {
            codes.push(format!("38;2;{r};{g};{b}"));
        }
        format!("\x1b[{}m{text}\x1b[0m", codes.join(";"))
    }

    fn mute(self, text: &str) -> String {
        self.tone(text, Tone::Mute, false)
    }

    fn heading(self, text: &str) -> String {
        self.tone(text, Tone::Normal, true)
    }

    fn spans(self, spans: &[present::Span]) -> String {
        spans
            .iter()
            .map(|s| self.tone(&s.text, s.tone, s.strong))
            .collect()
    }
}

const LABEL: usize = 14;
const BAR: usize = 36;
const INDENT: &str = "  ";

/// Tick labels placed where their level falls along the bar.
fn ruler(scale: &Scale) -> String {
    let mut cells = vec![' '; BAR + 4];
    for &tick in scale.ticks {
        let text = Scale::tick_label(tick);
        let at = (scale.position(tick) * BAR as f64).round() as usize;
        let start = at.saturating_sub(text.len() / 2).min(BAR + 4 - text.len());
        let free = cells[start.saturating_sub(1)..(start + text.len() + 1).min(cells.len())]
            .iter()
            .all(|&c| c == ' ');
        if free {
            for (i, c) in text.chars().enumerate() {
                cells[start + i] = c;
            }
        }
    }
    cells.into_iter().collect::<String>().trim_end().to_owned()
}

/// A bar filled to the meter's level in eighth-cell steps, each cell in its zone's tone,
/// with the 0 dBFS line marked on the empty track.
fn bar(scale: &Scale, meter: &present::Meter, paint: Paint) -> String {
    const PARTIAL: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
    let filled = meter.db.map_or(0.0, |d| scale.position(d) * BAR as f64);
    let zero = scale.position(0.0) * BAR as f64;
    let mut out = String::new();
    for cell in 0..BAR {
        let zone = present::zone(scale.level((cell as f64 + 0.5) / BAR as f64));
        // In eighths: under one eighth shows as empty track, not as a zero-width glyph.
        let eighths = ((filled - cell as f64).clamp(0.0, 1.0) * 8.0) as usize;
        out += &if eighths >= 8 {
            paint.tone("█", zone, false)
        } else if eighths > 0 {
            paint.tone(PARTIAL[eighths], zone, false)
        } else if (cell as f64 + 0.5 - zero).abs() < 0.5 {
            paint.mute("│")
        } else {
            paint.mute("·")
        };
    }
    out
}

/// One file: what it is, its tags, its levels, its spectrum and what's notable.
pub fn report(r: &Report, paint: Paint) -> String {
    let mut out = String::new();
    let headline = present::headline(r);
    let _ = writeln!(out, "{}", paint.heading(&headline.name));
    match &headline.warning {
        Some(warning) => {
            let _ = writeln!(out, "{}", paint.tone(warning, Tone::Over, false));
        }
        None => {
            let _ = writeln!(out, "{}", headline.facts.join("   "));
        }
    }

    let tags: Vec<(String, String)> = present::tags(r)
        .into_iter()
        .take_while(|row| matches!(row, Row::Field { .. }))
        .filter_map(|row| match row {
            Row::Field { label, value, .. } if value != f::DASH => Some((label, value)),
            _ => None,
        })
        .collect();
    if !tags.is_empty() {
        let _ = writeln!(out, "\n{}", paint.heading("Tags"));
        for (label, value) in tags {
            let _ = writeln!(
                out,
                "{INDENT}{}{value}",
                paint.mute(&format!("{label:<LABEL$}"))
            );
        }
    }

    let _ = writeln!(out, "\n{}", paint.heading("Levels"));
    match present::meter_bridge(r) {
        None => {
            let _ = writeln!(out, "{INDENT}{}", paint.mute(present::NOT_MEASURED));
        }
        Some(bridge) => {
            let _ = writeln!(
                out,
                "{INDENT}{:LABEL$}{}",
                "",
                paint.mute(&ruler(&bridge.scale))
            );
            for meter in &bridge.meters {
                let _ = writeln!(
                    out,
                    "{INDENT}{}{}  {}",
                    paint.mute(&format!("{:<LABEL$}", meter.name)),
                    bar(&bridge.scale, meter, paint),
                    paint.tone(&meter.text, meter.tone, true),
                );
            }
            let notes: Vec<String> = bridge
                .notes
                .iter()
                .map(|n| {
                    let value = paint.tone(&n.value, n.tone, n.tone != Tone::Normal);
                    format!("{} {value}", paint.mute(n.label))
                })
                .collect();
            let _ = writeln!(out, "{INDENT}{}", notes.join("    "));
        }
    }

    if let Some(spectrum) = present::spectrum(r) {
        let _ = writeln!(out, "\n{}", paint.heading("Spectrum"));
        let _ = writeln!(out, "{INDENT}{}", paint.spans(&spectrum.note));
    }

    let _ = writeln!(out, "\n{}", paint.heading("Observations"));
    let views = present::observations(r);
    if views.is_empty() {
        let _ = writeln!(out, "{INDENT}{}", paint.mute(present::NOTHING_TO_REPORT));
    }
    // Rule IDs line up in a column after the longest title.
    let titles = views
        .iter()
        .map(|v| v.title.chars().count())
        .max()
        .unwrap_or(0);
    for view in views {
        let tag = paint.tone(&format!("{:<9}", view.tag), view.tone, view.strong);
        let line = match view.rule {
            Some(rule) => format!("{:<titles$}   {}", view.title, paint.mute(rule)),
            None => view.title.clone(),
        };
        let _ = writeln!(out, "{INDENT}{tag}{line}");
        if let Some(detail) = &view.detail {
            let _ = writeln!(out, "{INDENT}{:9}{}", "", paint.mute(detail));
        }
    }
    out
}

/// A library at a glance, then the files that need attention.
pub fn audit(files: usize, reports: &[(String, &Report)], paint: Paint) -> String {
    let only: Vec<&Report> = reports.iter().map(|(_, r)| *r).collect();
    let audit = present::audit(files, &only);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} files   {} analyzed   {} with warnings   {} couldn't be read fully",
        paint.heading(&f::thousands(audit.files as u64)),
        paint.heading(&f::thousands(audit.analyzed as u64)),
        paint.tone(
            &f::thousands(audit.with_warnings as u64),
            Tone::Caution,
            true
        ),
        paint.tone(&f::thousands(audit.with_problems as u64), Tone::Over, true),
    );
    for (title, counts) in &audit.sections {
        let _ = writeln!(out, "\n{}", paint.heading(title));
        if counts.is_empty() {
            let _ = writeln!(out, "{INDENT}{}", paint.mute("none"));
        }
        for (value, n) in counts {
            let _ = writeln!(out, "{n:>6}  {value}");
        }
    }
    let flagged: Vec<_> = reports
        .iter()
        .filter(|(_, r)| Verdict::of(r) != Verdict::Clean)
        .collect();
    if !flagged.is_empty() {
        let _ = writeln!(out, "\n{}", paint.heading("Needs attention"));
        let width = flagged
            .iter()
            .map(|(name, _)| name.chars().count())
            .max()
            .unwrap_or(0);
        for (name, r) in flagged {
            let verdict = Verdict::of(r);
            let worst = present::observations(r)
                .into_iter()
                .next()
                .map_or(String::new(), |v| v.title);
            let _ = writeln!(
                out,
                "{INDENT}{} {name:<width$}   {worst}",
                paint.tone(verdict.marker(), verdict.tone(), true),
            );
        }
    }
    out
}
