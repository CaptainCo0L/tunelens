//! present: a Report as view data that any front end can draw. Plain data assertions only.

mod common;

use tunelens::present::{self, Row, Tone, format as f};
use tunelens::report::{Report, build_report};
use tunelens::toolchain::Toolchain;

fn report(name: &str) -> Option<Report> {
    let path = common::fixture(name)?;
    Some(build_report(
        &path,
        &Toolchain::detect(),
        &Default::default(),
        None,
    ))
}

#[test]
fn numbers_never_show_a_negative_zero() {
    assert_eq!(f::fixed(-0.000_001, 2), "0.00");
    assert_eq!(f::fixed(-0.5, 2), "-0.50");
    assert_eq!(f::signed(-0.000_001, 3), "0.000");
    assert_eq!(f::signed(0.25, 2), "+0.25");
    assert_eq!(f::db(Some(f64::NEG_INFINITY), "dBFS", 2), "−∞ dBFS");
    assert_eq!(f::db(None, "dB", 1), "—");
}

#[test]
fn control_characters_are_replaced_not_dropped() {
    assert_eq!(f::clean("Bad\x1b[31mRed\x07"), "Bad\u{FFFD}[31mRed\u{FFFD}");
}

#[test]
fn meter_zones_change_at_minus_six_and_zero() {
    let zone = present::zone;
    assert_eq!(zone(-30.0), Tone::Signal);
    assert_eq!(zone(-6.0), Tone::Signal);
    assert_eq!(zone(-5.99), Tone::Caution);
    assert_eq!(zone(0.0), Tone::Caution);
    assert_eq!(zone(0.01), Tone::Over);
}

#[test]
fn the_meter_bridge_shows_peaks_rms_and_loudness_in_their_zones() {
    let Some(r) = report("clipped.wav") else {
        return;
    };
    let bridge = present::meter_bridge(&r).expect("measured");
    let names: Vec<_> = bridge.meters.iter().map(|m| m.name).collect();
    assert_eq!(names, ["Sample peak", "True peak", "RMS", "Loudness"]);
    let peak = &bridge.meters[0];
    assert_eq!(
        (peak.text.as_str(), peak.tone),
        ("0.00 dBFS", Tone::Caution)
    );
    assert!(
        bridge
            .notes
            .iter()
            .any(|n| n.label == "Full-scale run" && n.tone == Tone::Caution),
        "{:?}",
        bridge.notes
    );
    assert_eq!(bridge.scale.position(-48.0), 0.0);
    assert_eq!(bridge.scale.position(3.0), 1.0);
}

#[test]
fn an_unreadable_file_has_no_meters_and_says_why_in_the_headline() {
    let Some(r) = report("garbage.mp3") else {
        return;
    };
    let headline = present::headline(&r);
    assert_eq!(headline.name, "garbage.mp3");
    assert!(headline.facts.is_empty());
    assert_eq!(
        headline.warning.as_deref(),
        Some("No audio stream TuneLens could read.")
    );
    assert!(present::meter_bridge(&r).is_none());
    assert!(present::spectrum(&r).is_none());
}

#[test]
fn the_headline_names_the_codec_as_people_do() {
    let Some(r) = report("tone.flac") else { return };
    let headline = present::headline(&r);
    assert_eq!(headline.facts[..3], ["FLAC", "24-bit", "48 kHz"]);
    assert!(headline.warning.is_none());
}

#[test]
fn the_spectrum_marks_where_content_stops() {
    let Some(r) = report("transcoded.flac") else {
        return;
    };
    let spectrum = present::spectrum(&r).expect("measured");
    let cutoff = spectrum.cutoff_band.expect("a cutoff");
    assert!(spectrum.bands[cutoff..].iter().all(|b| b.beyond_cutoff));
    assert!(spectrum.bands[..cutoff].iter().all(|b| !b.beyond_cutoff));
    assert_eq!(spectrum.bands[cutoff].label, Some("20k"));
    let note: String = spectrum.note.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(
        note,
        "Content stops near 16.8 kHz, well below the format's 22.05 kHz limit."
    );
    assert!(
        spectrum
            .note
            .iter()
            .any(|s| s.text == "16.8 kHz" && s.tone == Tone::Caution)
    );
}

#[test]
fn a_full_band_spectrum_has_no_cutoff() {
    let Some(r) = report("tone.flac") else { return };
    let spectrum = present::spectrum(&r).expect("measured");
    assert_eq!(spectrum.cutoff_band, None);
    assert!(
        spectrum
            .bands
            .iter()
            .all(|b| (0.0..=1.0).contains(&b.height))
    );
    let note: String = spectrum.note.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(note, "Content reaches the format's 24 kHz limit.");
}

#[test]
fn observations_come_worst_first_after_what_could_not_be_read() {
    let Some(clipped) = report("clipped.wav") else {
        return;
    };
    let views = present::observations(&clipped);
    assert_eq!(views[0].title, "Clipping");
    assert_eq!((views[0].tag, views[0].tone), ("warning", Tone::Caution));
    assert_eq!(views[0].rule, Some("signal.full_scale_runs"));
    assert!(views[1..].iter().all(|v| v.tag == "info"));

    let Some(garbage) = report("garbage.mp3") else {
        return;
    };
    let views = present::observations(&garbage);
    assert_eq!((views[0].tag, views[0].tone), ("problem", Tone::Over));
    assert_eq!(views[0].title, "ffprobe could not read the file");
    assert_eq!(views[0].rule, None);
}

#[test]
fn every_observation_on_every_fixture_has_its_own_title() {
    let Some(dir) = common::fixtures() else {
        return;
    };
    let mut seen = 0;
    for path in tunelens::library::scan(dir) {
        let r = build_report(&path, &Toolchain::detect(), &Default::default(), None);
        for o in &r.observations {
            assert_ne!(present::rule_title(o.rule), "Observation", "{}", o.rule);
            seen += 1;
        }
    }
    assert!(seen > 0);
}

#[test]
fn details_group_properties_under_section_headings() {
    let Some(r) = report("tone.flac") else { return };
    let rows = present::details(&r);
    assert_eq!(rows[0], Row::Section("File".into()));
    let field = |label: &str| {
        rows.iter().find_map(|row| match row {
            Row::Field {
                label: l, value, ..
            } if l == label => Some(value.clone()),
            _ => None,
        })
    };
    assert_eq!(field("Extension matches").as_deref(), Some("yes"));
    assert_eq!(field("Cutoff").as_deref(), Some("none below Nyquist"));
    assert_eq!(field("RMS level").as_deref(), Some("-9.03 dBFS"));
}

#[test]
fn the_audit_counts_files_by_what_they_need() {
    let (Some(tone), Some(clipped), Some(garbage)) = (
        report("tone.flac"),
        report("clipped.wav"),
        report("garbage.mp3"),
    ) else {
        return;
    };
    let audit = present::audit(5, &[&tone, &clipped, &garbage]);
    assert_eq!(
        (
            audit.files,
            audit.analyzed,
            audit.with_warnings,
            audit.with_problems
        ),
        (5, 3, 1, 1)
    );
    let codecs = &audit.sections[0];
    assert_eq!(codecs.0, "Codecs");
    assert!(codecs.1.contains(&("unknown".to_owned(), 1)));
}
