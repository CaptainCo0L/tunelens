//! Average power spectrum of the mono mix, third-octave bands, and a cutoff estimate.
//!
//! Internal to measurement: tested through `measure()`. The maths mirrors the Python
//! version exactly (symmetric Hann window, zero-padded centred smoothing) so that results
//! stay comparable with `tests/golden/`.

use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

pub const FFT_SIZE: usize = 8_192;
const REFERENCE_BAND_HZ: (f64, f64) = (1_000.0, 5_000.0);
/// Cutoff: the highest frequency within this of the reference level.
const CUTOFF_DROP_DB: f64 = 30.0;
const SMOOTHING_HZ: f64 = 100.0;
/// A "cutoff" this close to Nyquist is just the end of the band.
const NYQUIST_MARGIN: f64 = 0.95;

/// Accumulates power per FFT bin over non-overlapping Hann-windowed blocks.
///
/// Power is scaled so that summing every bin gives the mean square of the signal: band levels
/// are then in dBFS RMS, and a sine of amplitude A reads A^2/2.
pub struct Spectrum {
    rate: f64,
    fft: Arc<dyn Fft<f64>>,
    window: Vec<f64>,
    scale: Vec<f64>,
    pending: Vec<f64>,
    power: Vec<f64>,
    blocks: u64,
}

impl Spectrum {
    pub fn new(sample_rate: u32) -> Self {
        let n = FFT_SIZE;
        // Symmetric Hann, as numpy.hanning.
        let window: Vec<f64> = (0..n)
            .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos())
            .collect();
        let window_energy: f64 = window.iter().map(|w| w * w).sum();
        let bins = n / 2 + 1;
        let scale = (0..bins)
            .map(|k| if k == 0 || k == bins - 1 { 1.0 } else { 2.0 } / (n as f64 * window_energy))
            .collect();
        Self {
            rate: f64::from(sample_rate),
            fft: FftPlanner::new().plan_fft_forward(n),
            window,
            scale,
            pending: Vec::with_capacity(n),
            power: vec![0.0; bins],
            blocks: 0,
        }
    }

    pub fn sample(&mut self, mono: f64) {
        self.pending.push(mono);
        if self.pending.len() == FFT_SIZE {
            let mut buf: Vec<Complex<f64>> = self
                .pending
                .iter()
                .zip(&self.window)
                .map(|(x, w)| Complex::new(x * w, 0.0))
                .collect();
            self.fft.process(&mut buf);
            for (p, c) in self.power.iter_mut().zip(&buf) {
                *p += c.norm_sqr();
            }
            self.blocks += 1;
            self.pending.clear();
        }
    }

    fn freq(&self, bin: usize) -> f64 {
        bin as f64 * self.rate / FFT_SIZE as f64
    }

    fn mean_power(&self) -> Vec<f64> {
        let blocks = self.blocks as f64;
        self.power
            .iter()
            .zip(&self.scale)
            .map(|(p, s)| p / blocks * s)
            .collect()
    }

    /// (centre Hz, level dBFS RMS) per third-octave band below Nyquist. Centres are base-2:
    /// 1000 * 2^(n/3) for n = -16 (24.8 Hz) ..= 13 (20.2 kHz).
    pub fn bands(&self) -> Vec<(f64, f64)> {
        if self.blocks == 0 {
            return Vec::new();
        }
        let power = self.mean_power();
        let mut out = Vec::new();
        for n in -16..=13 {
            let centre = 1000.0 * 2f64.powf(f64::from(n) / 3.0);
            let (low, high) = (
                centre * 2f64.powf(-1.0 / 6.0),
                centre * 2f64.powf(1.0 / 6.0),
            );
            if low >= self.rate / 2.0 {
                break;
            }
            let energy: f64 = (0..power.len())
                .filter(|&k| (low..high).contains(&self.freq(k)))
                .map(|k| power[k])
                .sum();
            let level = if energy > 0.0 {
                10.0 * energy.log10()
            } else {
                f64::NEG_INFINITY
            };
            // Ties to even, as Python's round(): 31.25 Hz is labelled 31.2, not 31.3.
            out.push(((centre * 10.0).round_ties_even() / 10.0, level));
        }
        out
    }

    /// Highest frequency within CUTOFF_DROP_DB of the 1-5 kHz median level; None when that
    /// reaches Nyquist. Tonal content over a silent floor gives a very low median, so it
    /// reaches Nyquist and correctly yields None.
    pub fn cutoff_hz(&self) -> Option<f64> {
        if self.blocks == 0 {
            return None;
        }
        let power = self.mean_power();
        let width = ((SMOOTHING_HZ / (self.rate / FFT_SIZE as f64)).round() as usize).max(1);
        // Centred moving average with zero padding, as numpy.convolve(mode="same").
        let (before, after) = (width / 2, (width - 1) / 2);
        let db: Vec<f64> = (0..power.len())
            .map(|i| {
                let lo = i.saturating_sub(before);
                let hi = (i + after).min(power.len() - 1);
                let mean = power[lo..=hi].iter().sum::<f64>() / width as f64;
                10.0 * (mean + 1e-30).log10()
            })
            .collect();
        let mut reference: Vec<f64> = (0..db.len())
            .filter(|&k| (REFERENCE_BAND_HZ.0..=REFERENCE_BAND_HZ.1).contains(&self.freq(k)))
            .map(|k| db[k])
            .collect();
        reference.sort_by(f64::total_cmp);
        let level = median(&reference);
        let last_above = (0..db.len())
            .rev()
            .find(|&k| db[k] > level - CUTOFF_DROP_DB)?;
        let cutoff = self.freq(last_above);
        (cutoff < NYQUIST_MARGIN * self.rate / 2.0).then_some(cutoff)
    }
}

fn median(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    }
}
