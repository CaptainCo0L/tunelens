//! assess(): table-driven rule tests. Hand-built evidence in, rule IDs out.

use std::collections::{BTreeMap, BTreeSet};

use tunelens::assessment::{Observation, assess};
use tunelens::measurement::{Loudness, SignalMeasurements};
use tunelens::model::{Artwork, AudioProperties, FileInfo, Inspection, Tags};

fn full_tags() -> Tags {
    let common = [("title", "T"), ("artist", "A"), ("album", "B")]
        .map(|(k, v)| (k.to_owned(), v.to_owned()));
    let art = Artwork {
        kind: Some("x".into()),
        mime: None,
        width: Some(1),
        height: Some(1),
    };
    Tags {
        common: BTreeMap::from(common),
        raw: BTreeMap::new(),
        artwork: Some(vec![art]),
        read: true,
    }
}

/// A clean 16-bit/44.1 kHz FLAC with full tags and artwork; `edit` adds the trigger.
fn evidence(edit: impl FnOnce(&mut Inspection)) -> Inspection {
    let mut inspection = Inspection {
        file: FileInfo {
            path: "/m/x".into(),
            name: "x".into(),
            size_bytes: Some(1),
            extension_mismatch: Some(false),
        },
        audio: AudioProperties {
            codec: Some("flac".into()),
            lossless: Some(true),
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            ..AudioProperties::default()
        },
        tags: full_tags(),
        problems: Vec::new(),
    };
    edit(&mut inspection);
    inspection
}

fn lossy(i: &mut Inspection) {
    i.audio.codec = Some("aac".into());
    i.audio.lossless = Some(false);
    i.audio.bit_depth = None;
    i.audio.stream_bitrate_bps = Some(256_000);
}

/// A clean 2 s stereo signal at 48 kHz; `edit` adds the trigger.
fn signal(edit: impl FnOnce(&mut SignalMeasurements)) -> SignalMeasurements {
    let mut s = SignalMeasurements {
        sample_peak_dbfs: -6.0,
        rms_dbfs: -9.0,
        crest_factor_db: Some(3.0),
        full_scale_samples: 0,
        longest_full_scale_run: 0,
        decoded_frames: 96_000,
        analysis_sample_rate_hz: 48_000,
        dc_offset: vec![0.0, 0.0],
        channel_balance_db: Some(0.0),
        stereo_correlation: Some(0.3),
        leading_silence_s: 0.0,
        trailing_silence_s: 0.0,
        longest_inner_silence_s: 0.0,
        spectrum_bands: Vec::new(),
        spectral_cutoff_hz: None,
    };
    edit(&mut s);
    s
}

fn loudness(true_peak_dbtp: Option<f64>) -> Loudness {
    Loudness {
        integrated_lufs: Some(-9.0),
        loudness_range_lu: 4.0,
        true_peak_dbtp,
    }
}

fn rules(
    i: &Inspection,
    s: Option<&SignalMeasurements>,
    l: Option<&Loudness>,
) -> BTreeSet<&'static str> {
    assess(i, s, l).into_iter().map(|o| o.rule).collect()
}

fn fires(rule: &str, i: &Inspection, s: Option<&SignalMeasurements>) -> bool {
    rules(i, s, None).contains(rule)
}

#[test]
fn lossy_bitrate_below_the_codec_threshold_is_observed() {
    for (codec, bitrate, low) in [
        ("mp3", 191_000, true),
        ("mp3", 192_000, false),
        ("opus", 95_000, true),
        ("opus", 96_000, false),
    ] {
        let i = evidence(|i| {
            lossy(i);
            i.audio.codec = Some(codec.into());
            i.audio.stream_bitrate_bps = Some(bitrate);
        });
        assert_eq!(
            fires("lossy.low_bitrate", &i, None),
            low,
            "{codec} at {bitrate}"
        );
    }
}

#[test]
fn rules_fire_on_their_trigger_and_not_on_the_near_miss() {
    type Edit = fn(&mut Inspection);
    let cases: [(&str, Edit, Edit); 7] = [
        (
            "stream.low_sample_rate",
            |i| i.audio.sample_rate_hz = Some(32_000),
            |i| i.audio.sample_rate_hz = Some(44_100),
        ),
        (
            "lossless.high_resolution",
            |i| i.audio.sample_rate_hz = Some(96_000),
            |i| i.audio.sample_rate_hz = Some(48_000),
        ),
        (
            "lossless.high_resolution",
            |i| i.audio.bit_depth = Some(24),
            |i| i.audio.bit_depth = Some(16),
        ),
        (
            "lossy.high_sample_rate",
            |i| {
                lossy(i);
                i.audio.sample_rate_hz = Some(96_000)
            },
            |i| {
                lossy(i);
                i.audio.sample_rate_hz = Some(48_000)
            },
        ),
        (
            "file.extension_mismatch",
            |i| i.file.extension_mismatch = Some(true),
            |i| i.file.extension_mismatch = None,
        ),
        ("tags.missing_common", |i| i.tags.common.clear(), |_| {}),
        (
            "tags.no_artwork",
            |i| i.tags.artwork = Some(Vec::new()),
            |_| {},
        ),
    ];
    for (rule, trigger, near_miss) in cases {
        assert!(fires(rule, &evidence(trigger), None), "{rule} should fire");
        assert!(
            !fires(rule, &evidence(near_miss), None),
            "{rule} should not fire on the near miss"
        );
    }
    let runs = |n| signal(|s| s.longest_full_scale_run = n);
    assert!(fires(
        "signal.full_scale_runs",
        &evidence(|_| {}),
        Some(&runs(4))
    ));
    assert!(!fires(
        "signal.full_scale_runs",
        &evidence(|_| {}),
        Some(&runs(3))
    ));
} // fmt: skip

#[test]
fn a_clean_file_has_no_observations() {
    let clean = signal(|s| s.stereo_correlation = Some(0.3));
    assert_eq!(
        assess(&evidence(|_| {}), Some(&clean), None),
        Vec::<Observation>::new()
    );
}

#[test]
fn severity_is_warning_only_where_the_evidence_is_unambiguous() {
    let i = evidence(|i| {
        i.file.extension_mismatch = Some(true);
        i.tags.common.clear();
    });
    let s = signal(|s| s.longest_full_scale_run = 10);
    let severities: BTreeMap<_, _> = assess(&i, Some(&s), None)
        .into_iter()
        .map(|o| (o.rule, o.severity))
        .collect();
    assert_eq!(
        severities,
        BTreeMap::from([
            ("file.extension_mismatch", Some("warning")),
            ("signal.full_scale_runs", Some("warning")),
            ("tags.missing_common", Some("info")),
        ])
    );
}

#[test]
fn every_observation_states_evidence_and_limitations() {
    let i = evidence(|i| {
        lossy(i);
        i.audio.sample_rate_hz = Some(96_000);
        i.tags = Tags {
            common: BTreeMap::new(),
            raw: BTreeMap::new(),
            artwork: Some(Vec::new()),
            read: true,
        };
        i.file.extension_mismatch = Some(true);
    });
    let everything = assess(
        &i,
        Some(&signal(|s| s.longest_full_scale_run = 9)),
        Some(&loudness(Some(1.0))),
    );
    assert!(everything.len() >= 5);
    for o in everything {
        assert!(
            !o.observed.is_empty() && !o.why_it_matters.is_empty() && !o.limitations.is_empty(),
            "{}",
            o.rule
        );
    }
}

#[test]
fn unknown_artwork_and_unread_tags_are_not_reported_as_missing() {
    assert!(!fires(
        "tags.no_artwork",
        &evidence(|i| i.tags.artwork = None),
        None
    ));
    let unread = evidence(|i| {
        i.tags.common.clear();
        i.tags.read = false;
    });
    assert!(!fires("tags.missing_common", &unread, None));
}

#[test]
fn decoded_length_far_from_declared_duration_is_observed() {
    for (decoded, expected) in [
        (0.94, true),
        (1.70, true),
        (1.80, false),
        (2.0, false),
        (2.20, false),
        (2.30, true),
    ] {
        let i = evidence(|i| i.audio.duration_seconds = Some(2.0));
        let s = signal(|s| s.decoded_frames = (decoded * 48_000.0f64).round() as u64);
        assert_eq!(
            fires("file.decoded_length_mismatch", &i, Some(&s)),
            expected,
            "decoded {decoded} s"
        );
    }
}

#[test]
fn true_peak_above_full_scale_is_observed() {
    for (true_peak, expected) in [
        (Some(0.1), true),
        (Some(3.0), true),
        (Some(0.0), false),
        (Some(-1.0), false),
        (None, false), // true peak turned off
    ] {
        let found = rules(&evidence(|_| {}), None, Some(&loudness(true_peak)));
        assert_eq!(
            found.contains("signal.true_peak_over"),
            expected,
            "{true_peak:?} dBTP"
        );
    }
}

#[test]
fn channel_rules_fire_on_their_trigger_and_not_the_near_miss() {
    type Edit = fn(&mut SignalMeasurements);
    let cases: [(&str, Edit, Edit); 4] = [
        (
            "signal.dc_offset",
            |s| s.dc_offset = vec![0.02, 0.0],
            |s| s.dc_offset = vec![0.009, -0.009],
        ),
        (
            "signal.negative_correlation",
            |s| s.stereo_correlation = Some(-0.2),
            |s| s.stereo_correlation = Some(0.0),
        ),
        (
            "signal.mono_as_stereo",
            |s| s.stereo_correlation = Some(0.9995),
            |s| s.stereo_correlation = Some(0.99),
        ),
        (
            "signal.mono_as_stereo",
            |s| s.stereo_correlation = Some(1.0),
            |s| {
                s.stereo_correlation = Some(1.0);
                s.channel_balance_db = Some(3.0)
            },
        ),
    ];
    for (rule, trigger, near_miss) in cases {
        assert!(
            fires(rule, &evidence(|_| {}), Some(&signal(trigger))),
            "{rule} should fire"
        );
        assert!(
            !fires(rule, &evidence(|_| {}), Some(&signal(near_miss))),
            "{rule} near miss"
        );
    }
} // fmt: skip

#[test]
fn channel_rules_are_info_only() {
    let s = signal(|s| {
        s.dc_offset = vec![0.5, 0.0];
        s.stereo_correlation = Some(-0.9);
    });
    let found: BTreeMap<_, _> = assess(&evidence(|_| {}), Some(&s), None)
        .into_iter()
        .filter(|o| o.rule.starts_with("signal."))
        .map(|o| (o.rule, o.severity))
        .collect();
    assert_eq!(
        found,
        BTreeMap::from([
            ("signal.dc_offset", Some("info")),
            ("signal.negative_correlation", Some("info"))
        ])
    );
}

#[test]
fn a_wholly_silent_file_is_a_warning() {
    let silent = |leading| signal(|s| s.leading_silence_s = leading);
    let found = assess(&evidence(|_| {}), Some(&silent(2.0)), None);
    let silent_obs: Vec<_> = found.iter().filter(|o| o.rule == "signal.silent").collect();
    assert_eq!(silent_obs.len(), 1);
    assert_eq!(silent_obs[0].severity, Some("warning"));
    assert!(!fires(
        "signal.silent",
        &evidence(|_| {}),
        Some(&silent(1.9))
    ));
}

#[test]
fn spectral_cutoff_is_observed_only_in_lossless_files() {
    let cut = |hz| signal(|s| s.spectral_cutoff_hz = hz);
    let found = assess(&evidence(|_| {}), Some(&cut(Some(16_000.0))), None);
    let cutoff: Vec<_> = found
        .iter()
        .filter(|o| o.rule == "signal.spectral_cutoff")
        .collect();
    assert_eq!(cutoff.len(), 1);
    assert_eq!(cutoff[0].severity, Some("info"), "never higher (spec 5.5)");
    assert!(!fires(
        "signal.spectral_cutoff",
        &evidence(|_| {}),
        Some(&cut(None))
    ));
    assert!(!fires(
        "signal.spectral_cutoff",
        &evidence(lossy),
        Some(&cut(Some(16_000.0)))
    ));
}
