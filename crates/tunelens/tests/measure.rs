//! measure(): pure signal measurements, tested with synthetic streams and exact oracles.

use std::f64::consts::PI;

use tunelens::measurement::{SampleStream, measure};

const RATE: u32 = 48_000;
const CHUNK_FRAMES: usize = 4_096;

/// Interleaved frames delivered in fixed-size chunks.
fn stream(frames: Vec<Vec<f32>>, rate: u32) -> SampleStream<std::vec::IntoIter<Vec<f32>>> {
    let channels = frames.first().map_or(1, Vec::len);
    let flat: Vec<f32> = frames.into_iter().flatten().collect();
    let chunks: Vec<Vec<f32>> = flat
        .chunks(CHUNK_FRAMES * channels)
        .map(<[f32]>::to_vec)
        .collect();
    SampleStream {
        sample_rate: rate,
        channels,
        chunks: chunks.into_iter(),
    }
}

/// A whole number of cycles of a 1 kHz sine on every channel.
fn sine(amplitude: f64, seconds: f64, channels: usize) -> Vec<Vec<f32>> {
    (0..(RATE as f64 * seconds) as usize)
        .map(|n| {
            let v = (amplitude * (2.0 * PI * 1_000.0 * n as f64 / RATE as f64).sin()) as f32;
            vec![v; channels]
        })
        .collect()
}

fn approx(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not {expected} ± {tolerance}"
    );
}

#[test]
fn half_scale_sine_has_sample_peak_of_minus_6_02_dbfs() {
    approx(
        measure(stream(sine(0.5, 1.0, 1), RATE), &Default::default()).sample_peak_dbfs,
        -6.02,
        0.01,
    );
}

#[test]
fn half_scale_sine_has_unweighted_rms_of_minus_9_03_dbfs() {
    approx(
        measure(stream(sine(0.5, 1.0, 1), RATE), &Default::default()).rms_dbfs,
        -9.03,
        0.01,
    );
}

#[test]
fn sine_crest_factor_is_3_01_db() {
    let result = measure(stream(sine(0.5, 1.0, 1), RATE), &Default::default());
    approx(result.crest_factor_db.unwrap(), 3.01, 0.01);
}

#[test]
fn digital_silence_has_minus_infinite_levels_and_no_crest_factor() {
    let result = measure(stream(sine(0.0, 1.0, 1), RATE), &Default::default());
    assert_eq!(result.sample_peak_dbfs, f64::NEG_INFINITY);
    assert_eq!(result.rms_dbfs, f64::NEG_INFINITY);
    assert_eq!(result.crest_factor_db, None);
}

#[test]
fn reports_decoded_frames_and_analysis_rate_for_a_stereo_stream() {
    let result = measure(stream(sine(0.5, 2.0, 2), 44_100), &Default::default());
    // sine() is generated at 48 kHz; 2 s of it is 96,000 frames whatever rate we label it.
    assert_eq!(result.decoded_frames, 96_000);
    assert_eq!(result.analysis_sample_rate_hz, 44_100);
}

/// Explicit chunks of interleaved samples.
fn chunks(channels: usize, parts: &[&[f32]]) -> SampleStream<std::vec::IntoIter<Vec<f32>>> {
    let chunks: Vec<Vec<f32>> = parts.iter().map(|c| c.to_vec()).collect();
    SampleStream {
        sample_rate: RATE,
        channels,
        chunks: chunks.into_iter(),
    }
}

#[test]
fn full_scale_run_is_counted_across_chunk_boundaries() {
    let result = measure(
        chunks(1, &[&[0.0, 1.0, 1.0], &[1.0, 0.0, 0.5]]),
        &Default::default(),
    );
    assert_eq!(result.full_scale_samples, 3);
    assert_eq!(result.longest_full_scale_run, 3);
}

#[test]
fn full_scale_threshold_defaults_to_minus_0_1_dbfs() {
    // -0.1 dBFS is a linear magnitude of 0.98855
    let result = measure(chunks(1, &[&[0.99, -0.99, 0.98]]), &Default::default());
    assert_eq!(result.full_scale_samples, 2);
}

#[test]
fn full_scale_runs_are_per_channel() {
    let left_right = [1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
    let result = measure(chunks(2, &[&left_right]), &Default::default());
    assert_eq!(result.full_scale_samples, 4);
    assert_eq!(result.longest_full_scale_run, 2);
}

#[test]
fn a_full_scale_run_stays_on_one_rail() {
    // +1 +1 -1 -1 is a full-scale waveform crossing zero, not a sample pinned at a rail.
    let result = measure(
        chunks(1, &[&[1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0]]),
        &Default::default(),
    );
    assert_eq!(result.full_scale_samples, 7);
    assert_eq!(result.longest_full_scale_run, 2);
}

/// One second of stereo; each side is a function of the 1 kHz phase angle.
fn stereo(left: impl Fn(f64) -> f64, right: impl Fn(f64) -> f64) -> Vec<Vec<f32>> {
    (0..RATE as usize)
        .map(|n| {
            let angle = 2.0 * PI * 1_000.0 * n as f64 / RATE as f64;
            vec![left(angle) as f32, right(angle) as f32]
        })
        .collect()
}

fn measured(frames: Vec<Vec<f32>>) -> tunelens::measurement::SignalMeasurements {
    measure(stream(frames, RATE), &Default::default())
}

#[test]
fn dc_offset_is_the_per_channel_mean() {
    let result = measured(stereo(|a| 0.5 * a.sin() + 0.1, |a| 0.5 * a.sin() - 0.05));
    approx(result.dc_offset[0], 0.1, 1e-4);
    approx(result.dc_offset[1], -0.05, 1e-4);
}

#[test]
fn channel_balance_is_left_rms_minus_right_rms_in_db() {
    let result = measured(stereo(|a| 0.5 * a.sin(), |a| 0.25 * a.sin()));
    approx(result.channel_balance_db.unwrap(), 6.02, 0.01);
}

#[test]
fn stereo_correlation() {
    let cases: [(&dyn Fn(f64) -> f64, f64); 3] = [
        (&|a| 0.5 * a.sin(), 1.0),   // identical: mono in stereo
        (&|a| -0.5 * a.sin(), -1.0), // polarity inverted
        (&|a| 0.5 * a.cos(), 0.0),   // 90 degrees apart
    ];
    for (right, correlation) in cases {
        let result = measured(stereo(|a| 0.5 * a.sin(), right));
        approx(result.stereo_correlation.unwrap(), correlation, 1e-3);
    }
}

#[test]
fn mono_has_no_balance_or_correlation() {
    let result = measured(sine(0.5, 1.0, 1));
    assert_eq!(result.channel_balance_db, None);
    assert_eq!(result.stereo_correlation, None);
    approx(result.dc_offset[0], 0.0, 1e-4);
}

#[test]
fn one_silent_channel_has_no_correlation_and_infinite_balance() {
    let result = measured(stereo(|a| 0.5 * a.sin(), |_| 0.0));
    assert_eq!(result.stereo_correlation, None);
    assert_eq!(result.channel_balance_db, Some(f64::INFINITY));
}

/// Mono pieces: ("tone", seconds) = 1 kHz at half scale, ("quiet", seconds) = zeros.
fn pieces(parts: &[(&str, f64)]) -> Vec<Vec<f32>> {
    parts
        .iter()
        .flat_map(|&(kind, seconds)| {
            let frames = (RATE as f64 * seconds).round() as usize;
            (0..frames).map(move |n| {
                let tone = 0.5 * (2.0 * PI * 1_000.0 * n as f64 / RATE as f64).sin();
                vec![if kind == "tone" { tone as f32 } else { 0.0 }]
            })
        })
        .collect()
}

#[test]
fn silence_is_measured_at_the_start_end_and_between() {
    let result = measured(pieces(&[
        ("quiet", 0.5),
        ("tone", 1.0),
        ("quiet", 0.25),
        ("tone", 1.0),
        ("quiet", 0.75),
    ]));
    approx(result.leading_silence_s, 0.5, 0.01);
    approx(result.longest_inner_silence_s, 0.25, 0.01);
    approx(result.trailing_silence_s, 0.75, 0.01);
}

#[test]
fn a_wholly_silent_stream_is_all_leading_silence() {
    let result = measured(pieces(&[("quiet", 2.0)]));
    approx(result.leading_silence_s, 2.0, 0.01);
    assert_eq!(result.trailing_silence_s, 0.0);
    assert_eq!(result.longest_inner_silence_s, 0.0);
}

#[test]
fn quiet_but_not_silent_audio_is_not_silence() {
    // -54 dBFS: above the -60 dBFS silence threshold.
    let result = measured(sine(0.002, 1.0, 1));
    assert_eq!(result.leading_silence_s, 0.0);
}

/// Seeded white noise at -16 dBFS RMS (xorshift64 + Box-Muller), optionally with an ideal
/// (brick-wall) low-pass applied in the frequency domain.
fn noise(cutoff_hz: Option<f64>, rate: u32, seconds: f64) -> Vec<Vec<f32>> {
    use rustfft::{FftPlanner, num_complex::Complex};
    let n = (f64::from(rate) * seconds) as usize;
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut uniform = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut x: Vec<f64> = (0..n)
        .map(|_| 0.15 * (-2.0 * uniform().max(1e-300).ln()).sqrt() * (2.0 * PI * uniform()).cos())
        .collect();
    if let Some(cutoff) = cutoff_hz {
        let mut buf: Vec<Complex<f64>> = x.iter().map(|&v| Complex::new(v, 0.0)).collect();
        let mut planner = FftPlanner::new();
        planner.plan_fft_forward(n).process(&mut buf);
        for (k, bin) in buf.iter_mut().enumerate() {
            let freq = k.min(n - k) as f64 * f64::from(rate) / n as f64;
            if freq > cutoff {
                *bin = Complex::new(0.0, 0.0);
            }
        }
        planner.plan_fft_inverse(n).process(&mut buf);
        x = buf.iter().map(|c| c.re / n as f64).collect();
    }
    x.into_iter().map(|v| vec![v as f32]).collect()
}

fn band_level(result: &tunelens::measurement::SignalMeasurements, centre_hz: f64) -> f64 {
    let bands: Vec<_> = result
        .spectrum_bands
        .iter()
        .filter(|b| (b.0 - centre_hz).abs() < 1.0)
        .collect();
    assert_eq!(bands.len(), 1, "one band centred on {centre_hz} Hz");
    bands[0].1
}

#[test]
fn sine_energy_lands_in_its_third_octave_band_at_its_rms_level() {
    let result = measured(sine(0.5, 2.0, 1));
    approx(band_level(&result, 1_000.0), -9.03, 0.1);
    assert!(band_level(&result, 4_000.0) < -60.0);
}

#[test]
fn band_levels_add_up_to_the_rms_level() {
    let result = measured(noise(None, RATE, 3.0));
    let total: f64 = result
        .spectrum_bands
        .iter()
        .map(|b| 10f64.powf(b.1 / 10.0))
        .sum();
    approx(10.0 * total.log10(), result.rms_dbfs, 0.3);
}

#[test]
fn cutoff_of_low_passed_noise_is_found() {
    let result = measured(noise(Some(16_000.0), RATE, 3.0));
    approx(
        result.spectral_cutoff_hz.expect("a cutoff"),
        16_000.0,
        200.0,
    );
}

#[test]
fn full_band_noise_has_no_cutoff_below_nyquist() {
    assert_eq!(measured(noise(None, RATE, 3.0)).spectral_cutoff_hz, None);
}

#[test]
fn a_pure_tone_has_no_cutoff_estimate() {
    assert_eq!(measured(sine(0.5, 2.0, 1)).spectral_cutoff_hz, None);
}

#[test]
fn too_short_for_one_fft_block_has_no_spectrum() {
    let result = measured(sine(0.5, 0.1, 1));
    assert!(result.spectrum_bands.is_empty());
    assert_eq!(result.spectral_cutoff_hz, None);
}
