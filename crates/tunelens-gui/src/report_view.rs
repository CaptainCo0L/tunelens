//! The report pane's contents, drawn from `present`'s view data. Stateless: a report and a
//! theme in, elements out. Debug selectors name what each element shows, for the smoke tests.

use gpui::{AnyElement, Div, FontWeight, IntoElement, div, prelude::*, px, relative};

use crate::theme::text;
use tunelens::present::{self, Row, Scale, Tone, format as f};
use tunelens::report::Report;

use crate::meters;
use crate::theme::Theme;

const LABEL: f32 = 112.;
const VALUE: f32 = 112.;
/// Running text wraps here: about 80 characters at body size.
const PROSE: f32 = 600.;
/// Measured values, and the one other place weight means something: strong spans.
const VALUE_WEIGHT: FontWeight = FontWeight::SEMIBOLD;

/// A section heading: a word, then a hairline to the edge.
fn heading(title: &str, theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .mt_6()
        .mb_3()
        .child(div().child(title.to_owned()))
        .child(div().flex_1().h(px(1.)).bg(theme.rule))
}

fn headline(report: &Report, theme: &Theme) -> Div {
    let headline = present::headline(report);
    let name = headline.name.clone();
    let mut block = div().child(
        div()
            .debug_selector(move || format!("headline {name}"))
            .text_size(text::headline())
            .font_weight(FontWeight::BOLD)
            .child(headline.name.clone()),
    );
    block = match headline.warning {
        Some(warning) => block.child(
            div()
                .debug_selector(|| "headline warning".into())
                .text_color(theme.over)
                .child(warning),
        ),
        None => block.child(div().flex().flex_wrap().gap_x_5().mt_1().children(
            headline.facts.into_iter().map(|fact| {
                let selector = format!("fact {fact}");
                div().debug_selector(move || selector).child(fact)
            }),
        )),
    };
    block
}

/// The dBFS scale's tick labels, each centred where its level falls on the bar.
fn ruler(scale: Scale, theme: &Theme) -> Div {
    let ticks = scale.ticks.iter().map(|&tick| {
        div()
            .absolute()
            .left(relative(scale.position(tick) as f32))
            .child(
                div()
                    .relative()
                    .left(px(-12.))
                    .w(px(24.))
                    .flex()
                    .justify_center()
                    .child(Scale::tick_label(tick)),
            )
    });
    div()
        .flex()
        .text_size(text::caption())
        .text_color(theme.mute)
        .child(div().w(px(LABEL)))
        .child(div().relative().flex_1().h(px(16.)).children(ticks))
        .child(div().w(px(VALUE)))
}

fn meter_bridge(report: &Report, theme: &Theme) -> Div {
    let Some(bridge) = present::meter_bridge(report) else {
        return div()
            .debug_selector(|| "not measured".into())
            .text_color(theme.mute)
            .child(present::NOT_MEASURED);
    };
    let rows = bridge.meters.into_iter().map(|m| {
        let selector = format!("meter {} {:?}", m.name, m.tone);
        div()
            .flex()
            .items_center()
            .min_h(px(26.))
            .child(div().w(px(LABEL)).text_color(theme.mute).child(m.name))
            .child(
                div()
                    .flex_1()
                    .child(meters::meter(bridge.scale, m.db, *theme)),
            )
            .child(
                div()
                    .debug_selector(move || selector)
                    .w(px(VALUE))
                    .flex()
                    .justify_end()
                    .font_weight(VALUE_WEIGHT)
                    .text_color(theme.tone(m.tone))
                    .child(m.text),
            )
    });
    let notes = bridge.notes.into_iter().map(|n| {
        let selector = format!("note {} {:?}", n.label, n.tone);
        div()
            .debug_selector(move || selector)
            .flex()
            .gap_1()
            .child(div().text_color(theme.mute).child(n.label))
            .child(
                div()
                    .text_color(theme.tone(n.tone))
                    .when(n.tone != Tone::Normal, |d| d.font_weight(VALUE_WEIGHT))
                    .child(n.value),
            )
    });
    div()
        .flex()
        .flex_col()
        .child(ruler(bridge.scale, theme))
        .children(rows)
        .child(div().flex().flex_wrap().gap_x_6().mt_2().children(notes))
}

fn observation_summary(report: &Report, theme: &Theme) -> Div {
    let views = present::observations(report);
    if views.is_empty() {
        return div()
            .text_color(theme.mute)
            .child(present::NOTHING_TO_REPORT);
    }
    div()
        .flex()
        .flex_col()
        .gap_1()
        .children(views.into_iter().map(|v| {
            div()
                .flex()
                .gap_3()
                .child(
                    div()
                        .w(px(72.))
                        .flex_none()
                        .text_color(theme.tone(v.tone))
                        .when(v.strong, |d| d.font_weight(VALUE_WEIGHT))
                        .child(v.tag),
                )
                .child(v.title)
        }))
}

/// The spectrum, its frequency axis, an amber marker down the band where content stops,
/// and the sentence that says so.
fn spectrum(report: &Report, theme: &Theme) -> Option<Div> {
    let spectrum = present::spectrum(report)?;
    let count = spectrum.bands.len() as f32;
    let at = move |i: usize| relative(i as f32 / count);
    let marker = spectrum.cutoff_band.map(|i| {
        div()
            .debug_selector(|| "cutoff marker".into())
            .absolute()
            .top_0()
            .bottom_0()
            .left(at(i))
            .w(px(2.))
            .bg(theme.caution)
    });
    let axis = spectrum.bands.iter().enumerate().filter_map(|(i, band)| {
        let label = band.label?;
        Some(
            div()
                .debug_selector(move || format!("axis {label}"))
                .absolute()
                .left(at(i))
                .child(label),
        )
    });
    let bands = spectrum
        .bands
        .iter()
        .map(|b| (b.height, b.beyond_cutoff))
        .collect();
    let note = spectrum.note.into_iter().map(|span| {
        div()
            .text_color(theme.tone(span.tone))
            .when(span.strong, |d| d.font_weight(VALUE_WEIGHT))
            .child(span.text)
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .debug_selector(|| "spectrum".into())
                    .relative()
                    .h(px(120.))
                    .child(meters::spectrum(bands, *theme))
                    .children(marker),
            )
            .child(
                div()
                    .relative()
                    .min_h(px(16.))
                    .text_size(text::caption())
                    .text_color(theme.mute)
                    .children(axis),
            )
            .child(
                div()
                    .debug_selector(|| "spectrum note".into())
                    .flex()
                    .flex_wrap()
                    .mt_2()
                    .children(note),
            ),
    )
}

/// What the file is, its levels, and what's notable.
pub fn overview(report: &Report, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .child(headline(report, theme))
        .child(heading("Levels", theme))
        .child(meter_bridge(report, theme))
        .when_some(spectrum(report, theme), |d, spectrum| {
            d.child(heading("Spectrum", theme)).child(spectrum)
        })
        .child(heading("Observations", theme))
        .child(observation_summary(report, theme))
        .into_any_element()
}

/// Two-column rows: quiet labels, values beside them, section headings between groups.
fn rows(rows: Vec<Row>, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .children(rows.into_iter().enumerate().map(|(n, row)| match row {
            Row::Section(title) => {
                let selector = format!("section {title}");
                div()
                    .debug_selector(move || selector)
                    .when(n > 0, |d| d.mt_5())
                    .mb_1()
                    .child(title)
            }
            Row::Field {
                label,
                value,
                quiet,
            } => {
                let selector = format!("row {label}");
                div()
                    .debug_selector(move || selector)
                    .flex()
                    .gap_4()
                    .py(px(3.))
                    .child(
                        div()
                            .w(px(200.))
                            .flex_none()
                            .text_color(theme.mute)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .when(quiet, |d| d.text_color(theme.mute))
                            .child(value),
                    )
            }
        }))
}

/// Every property and measurement, grouped.
pub fn details(report: &Report, theme: &Theme) -> AnyElement {
    rows(present::details(report), theme).into_any_element()
}

/// The common tags under their usual names, then the artwork.
pub fn tags(report: &Report, theme: &Theme) -> AnyElement {
    rows(present::tags(report), theme).into_any_element()
}

/// Every tag item as stored.
pub fn raw_tags(report: &Report, theme: &Theme) -> AnyElement {
    let raw = present::raw_tags(report);
    if raw.is_empty() {
        return div()
            .text_color(theme.mute)
            .child("No tags.")
            .into_any_element();
    }
    rows(raw, theme)
        .debug_selector(|| "raw tags".into())
        .into_any_element()
}

/// Each observation in full: why it matters, what was seen, its limitations. Problems first.
pub fn observations(report: &Report, theme: &Theme) -> AnyElement {
    let views = present::observations(report);
    if views.is_empty() {
        return div()
            .text_color(theme.mute)
            .child("Nothing to report for this file.")
            .into_any_element();
    }
    div()
        .flex()
        .flex_col()
        .gap_5()
        .children(views.into_iter().map(|v| {
            let selector = format!("observation {}", v.rule.unwrap_or(v.tag));
            div()
                .debug_selector(move || selector)
                .flex()
                .gap_3()
                .child(
                    div()
                        .w(px(72.))
                        .flex_none()
                        .text_color(theme.tone(v.tone))
                        .when(v.strong, |d| d.font_weight(VALUE_WEIGHT))
                        .child(v.tag),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .max_w(px(PROSE))
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x_3()
                                .child(div().child(v.title))
                                .children(v.rule.map(|r| div().text_color(theme.mute).child(r))),
                        )
                        .children(v.detail.map(|d| div().text_color(theme.mute).child(d)))
                        .children(v.why.map(|w| div().child(w)))
                        .children(v.seen.map(|s| div().text_color(theme.mute).child(s)))
                        .children(v.limitations.into_iter().map(|l| {
                            div()
                                .text_color(theme.mute)
                                .italic()
                                .child(format!("But: {l}"))
                        })),
                )
        }))
        .into_any_element()
}

/// The library at a glance: counts, then codecs, sample rates and observations by frequency.
pub fn audit(files: usize, reports: &[&Report], theme: &Theme) -> AnyElement {
    let audit = present::audit(files, reports);
    let count = |n: usize, word: &str, color| {
        div()
            .flex()
            .gap_1()
            .child(
                div()
                    .font_weight(VALUE_WEIGHT)
                    .text_color(color)
                    .child(f::thousands(n as u64)),
            )
            .child(div().text_color(theme.mute).child(word.to_owned()))
    };
    let sections = audit.sections.into_iter().map(|(title, counts)| {
        let empty = counts.is_empty();
        div()
            .debug_selector(move || format!("audit {title}"))
            .child(heading(title, theme))
            .when(empty, |d| {
                d.child(div().text_color(theme.mute).child("Nothing analyzed yet."))
            })
            .children(counts.into_iter().map(|(value, n)| {
                div()
                    .flex()
                    .gap_4()
                    .py(px(2.))
                    .child(
                        div()
                            .w(px(56.))
                            .flex()
                            .justify_end()
                            .font_weight(VALUE_WEIGHT)
                            .child(f::thousands(n as u64)),
                    )
                    .child(value)
            }))
    });
    div()
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x_6()
                .child(count(audit.files, "files", theme.text))
                .child(count(audit.analyzed, "analyzed", theme.text))
                .child(count(audit.with_warnings, "with warnings", theme.caution))
                .child(count(
                    audit.with_problems,
                    "couldn't be read fully",
                    theme.over,
                )),
        )
        .children(sections)
        .into_any_element()
}
