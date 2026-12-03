//! Signal measurements on decoded audio. Pure: no I/O.
//!
//! Levels are unweighted and not sine-referenced: a full-scale square wave is 0 dBFS RMS and
//! a full-scale sine is -3.01 dBFS RMS. Everything is computed in one pass over the samples.

use serde::Serialize;

mod spectrum;
use spectrum::Spectrum;

/// Decoded audio: chunks of interleaved `f32` frames, full scale = 1.0.
pub struct SampleStream<I> {
    pub sample_rate: u32,
    pub channels: usize,
    pub chunks: I,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MeasurementSettings {
    pub full_scale_threshold_dbfs: f64,
    pub silence_threshold_dbfs: f64,
    /// Measure true peak (4x oversampling in FFmpeg's ebur128). Off, decoding is ~4.5x
    /// faster and `Loudness::true_peak_dbtp` is None.
    pub true_peak: bool,
}

impl Default for MeasurementSettings {
    fn default() -> Self {
        Self {
            full_scale_threshold_dbfs: -0.1,
            silence_threshold_dbfs: -60.0,
            true_peak: true,
        }
    }
}

/// EBU R128 / ITU-R BS.1770, measured by FFmpeg's ebur128 filter (see decoding).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Loudness {
    /// None: nothing passed the -70 LUFS absolute gate.
    pub integrated_lufs: Option<f64>,
    pub loudness_range_lu: f64,
    /// Oversampled; at least the sample peak, and may exceed 0 dBTP. None when the
    /// settings turned true peak off.
    pub true_peak_dbtp: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SignalMeasurements {
    pub sample_peak_dbfs: f64,
    pub rms_dbfs: f64,
    /// None when there is no signal.
    pub crest_factor_db: Option<f64>,
    pub full_scale_samples: u64,
    /// Longest run of consecutive full-scale samples on one channel at the same rail.
    pub longest_full_scale_run: u64,
    pub decoded_frames: u64,
    pub analysis_sample_rate_hz: u32,
    /// Per channel, linear (full scale = 1).
    pub dc_offset: Vec<f64>,
    /// Stereo only: left RMS minus right RMS.
    pub channel_balance_db: Option<f64>,
    /// Stereo only: Pearson correlation, -1..1; None if a side is flat.
    pub stereo_correlation: Option<f64>,
    /// A wholly silent stream is all leading silence.
    pub leading_silence_s: f64,
    pub trailing_silence_s: f64,
    pub longest_inner_silence_s: f64,
    /// (centre Hz, dBFS RMS) per third-octave band; empty if shorter than one FFT block.
    pub spectrum_bands: Vec<(f64, f64)>,
    /// Heuristic estimate; see measurement/spectrum.rs.
    pub spectral_cutoff_hz: Option<f64>,
}

const SILENCE_WINDOW_S: f64 = 0.01;

/// Silence in fixed windows: a window is silent when every sample in it, on every channel,
/// is below the threshold.
struct Silence {
    window: u64,
    threshold: f64,
    in_window: u64,
    window_peak: f64,
    index: u64, // windows completed
    first_loud: Option<u64>,
    last_loud: u64,
    longest_gap: u64, // in windows, between loud windows
}

impl Silence {
    fn new(sample_rate: u32, threshold_dbfs: f64) -> Self {
        Self {
            window: ((f64::from(sample_rate) * SILENCE_WINDOW_S).round() as u64).max(1),
            threshold: 10f64.powf(threshold_dbfs / 20.0),
            in_window: 0,
            window_peak: 0.0,
            index: 0,
            first_loud: None,
            last_loud: 0,
            longest_gap: 0,
        }
    }

    fn frame(&mut self, frame_peak: f64) {
        self.window_peak = self.window_peak.max(frame_peak);
        self.in_window += 1;
        if self.in_window == self.window {
            self.close_window();
        }
    }

    fn close_window(&mut self) {
        if self.window_peak >= self.threshold {
            match self.first_loud {
                None => self.first_loud = Some(self.index),
                Some(_) => self.longest_gap = self.longest_gap.max(self.index - self.last_loud - 1),
            }
            self.last_loud = self.index;
        }
        self.index += 1;
        self.in_window = 0;
        self.window_peak = 0.0;
    }

    /// (leading, trailing, longest inner) silence in seconds.
    fn seconds(mut self, frames: u64, sample_rate: u32) -> (f64, f64, f64) {
        if self.in_window > 0 {
            self.close_window(); // the final, partial window
        }
        let rate = f64::from(sample_rate);
        let Some(first) = self.first_loud else {
            return (frames as f64 / rate, 0.0, 0.0);
        };
        let leading = first * self.window;
        let trailing = frames.saturating_sub((self.last_loud + 1) * self.window);
        let inner = self.longest_gap * self.window;
        (
            leading as f64 / rate,
            trailing as f64 / rate,
            inner as f64 / rate,
        )
    }
}

fn dbfs(x: f64) -> f64 {
    if x > 0.0 {
        20.0 * x.log10()
    } else {
        f64::NEG_INFINITY
    }
}

/// Running totals for one pass over the frames.
struct Accumulator {
    threshold: f64,
    peak: f64,
    frames: u64,
    sums: Vec<f64>,
    squares: Vec<f64>,
    cross: f64, // sum of left * right, stereo only
    full_scale: u64,
    longest_run: u64,
    /// Current run per channel: positive while pinned at +full scale, negative at -full scale.
    runs: Vec<i64>,
    silence: Silence,
    spectrum: Spectrum,
}

impl Accumulator {
    fn new(channels: usize, sample_rate: u32, settings: &MeasurementSettings) -> Self {
        Self {
            threshold: 10f64.powf(settings.full_scale_threshold_dbfs / 20.0),
            peak: 0.0,
            frames: 0,
            sums: vec![0.0; channels],
            squares: vec![0.0; channels],
            cross: 0.0,
            full_scale: 0,
            longest_run: 0,
            runs: vec![0; channels],
            silence: Silence::new(sample_rate, settings.silence_threshold_dbfs),
            spectrum: Spectrum::new(sample_rate),
        }
    }

    fn frame(&mut self, frame: &[f32]) {
        let mut frame_peak = 0.0f64;
        let mut mono = 0.0f64;
        for (ch, &sample) in frame.iter().enumerate() {
            let s = f64::from(sample);
            frame_peak = frame_peak.max(s.abs());
            mono += s;
            self.sums[ch] += s;
            self.squares[ch] += s * s;
            // A clipping run is pinned at one rail; crossing from +1 to -1 starts a new run.
            let run = &mut self.runs[ch];
            *run = match (s >= self.threshold, s <= -self.threshold) {
                (true, _) => (*run).max(0) + 1,
                (_, true) => (*run).min(0) - 1,
                _ => 0,
            };
            if *run != 0 {
                self.full_scale += 1;
                self.longest_run = self.longest_run.max(run.unsigned_abs());
            }
        }
        self.peak = self.peak.max(frame_peak);
        self.silence.frame(frame_peak);
        self.spectrum.sample(mono / frame.len() as f64);
        if let [left, right] = frame {
            self.cross += f64::from(*left) * f64::from(*right);
        }
        self.frames += 1;
    }

    /// (balance dB, correlation) for exactly two channels, else (None, None).
    fn stereo(&self) -> (Option<f64>, Option<f64>) {
        if self.sums.len() != 2 || self.frames == 0 {
            return (None, None);
        }
        let n = self.frames as f64;
        let rms = [(self.squares[0] / n).sqrt(), (self.squares[1] / n).sqrt()];
        let balance = match rms {
            [0.0, 0.0] => None,
            [_, 0.0] => Some(f64::INFINITY),
            [0.0, _] => Some(f64::NEG_INFINITY),
            [l, r] => Some(20.0 * (l / r).log10()),
        };
        let means = [self.sums[0] / n, self.sums[1] / n];
        let variances = [
            self.squares[0] / n - means[0].powi(2),
            self.squares[1] / n - means[1].powi(2),
        ];
        if variances[0] <= 1e-12 || variances[1] <= 1e-12 {
            return (balance, None); // a flat side has no defined correlation
        }
        let covariance = self.cross / n - means[0] * means[1];
        let correlation = (covariance / (variances[0] * variances[1]).sqrt()).clamp(-1.0, 1.0);
        (balance, Some(correlation))
    }
}

pub fn measure<I, C>(stream: SampleStream<I>, settings: &MeasurementSettings) -> SignalMeasurements
where
    I: Iterator<Item = C>,
    C: AsRef<[f32]>,
{
    let channels = stream.channels.max(1);
    let mut acc = Accumulator::new(channels, stream.sample_rate, settings);
    for chunk in stream.chunks {
        for frame in chunk.as_ref().chunks_exact(channels) {
            acc.frame(frame);
        }
    }
    let samples = acc.frames * channels as u64;
    let peak_db = dbfs(acc.peak);
    let rms_db = if samples > 0 {
        dbfs((acc.squares.iter().sum::<f64>() / samples as f64).sqrt())
    } else {
        f64::NEG_INFINITY
    };
    let (balance, correlation) = acc.stereo();
    let dc_offset = acc
        .sums
        .iter()
        .map(|s| {
            if acc.frames > 0 {
                s / acc.frames as f64
            } else {
                0.0
            }
        })
        .collect();
    let (leading, trailing, inner) = acc.silence.seconds(acc.frames, stream.sample_rate);
    SignalMeasurements {
        sample_peak_dbfs: peak_db,
        rms_dbfs: rms_db,
        crest_factor_db: (acc.peak > 0.0).then_some(peak_db - rms_db),
        full_scale_samples: acc.full_scale,
        longest_full_scale_run: acc.longest_run,
        decoded_frames: acc.frames,
        analysis_sample_rate_hz: stream.sample_rate,
        dc_offset,
        channel_balance_db: balance,
        stereo_correlation: correlation,
        leading_silence_s: leading,
        trailing_silence_s: trailing,
        longest_inner_silence_s: inner,
        spectrum_bands: acc.spectrum.bands(),
        spectral_cutoff_hz: acc.spectrum.cutoff_hz(),
    }
}
