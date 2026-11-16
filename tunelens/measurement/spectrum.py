"""Average power spectrum of the mono mix, third-octave bands, and a cutoff estimate.

Internal to measurement: tested through measure().
"""

import numpy as np

FFT_SIZE = 8_192
# Third-octave band centres, base-2: 1000 * 2^(n/3) for n = -16 (24.8 Hz) .. 13 (20.2 kHz).
BAND_CENTRES = [1000 * 2 ** (n / 3) for n in range(-16, 14)]

REFERENCE_BAND_HZ = (1_000, 5_000)
CUTOFF_DROP_DB = 30  # cutoff: highest frequency within this of the reference level
SMOOTHING_HZ = 100
NYQUIST_MARGIN = 0.95  # a "cutoff" this close to Nyquist is just the end of the band


class Spectrum:
    """Accumulates power per FFT bin over non-overlapping Hann-windowed blocks.

    Power is scaled so that summing every bin gives the mean square of the signal:
    band levels are then in dBFS RMS, and a sine of amplitude A reads A^2/2.
    """

    def __init__(self, sample_rate: int):
        self.rate = sample_rate
        self.window = np.hanning(FFT_SIZE)
        self.pending = np.zeros(0)
        self.power = np.zeros(FFT_SIZE // 2 + 1)
        self.blocks = 0
        one_sided = np.full(FFT_SIZE // 2 + 1, 2.0)
        one_sided[[0, -1]] = 1.0
        self.scale = one_sided / (FFT_SIZE * np.sum(self.window**2))
        self.freqs = np.fft.rfftfreq(FFT_SIZE, 1 / sample_rate)

    def feed(self, mono: np.ndarray) -> None:
        data = np.concatenate([self.pending, mono])
        whole = len(data) // FFT_SIZE * FFT_SIZE
        if whole:
            blocks = data[:whole].reshape(-1, FFT_SIZE) * self.window
            self.power += np.sum(np.abs(np.fft.rfft(blocks, axis=1)) ** 2, axis=0)
            self.blocks += len(blocks)
        self.pending = data[whole:]

    def _mean_power(self) -> np.ndarray:
        return self.power / self.blocks * self.scale

    def bands(self) -> list[tuple[float, float]]:
        """(centre Hz, level dBFS RMS) per third-octave band below Nyquist."""
        if not self.blocks:
            return []
        power = self._mean_power()
        out = []
        for centre in BAND_CENTRES:
            low, high = centre * 2 ** (-1 / 6), centre * 2 ** (1 / 6)
            if low >= self.rate / 2:
                break
            energy = float(power[(self.freqs >= low) & (self.freqs < high)].sum())
            level = 10 * np.log10(energy) if energy > 0 else float("-inf")
            out.append((round(centre, 1), float(level)))
        return out

    def cutoff_hz(self) -> float | None:
        """Highest frequency within CUTOFF_DROP_DB of the 1-5 kHz median level; None when
        that reaches Nyquist. Tonal content over a silent floor gives a very low median,
        so it reaches Nyquist and correctly yields None."""
        if not self.blocks:
            return None
        bin_hz = self.rate / FFT_SIZE
        width = max(1, round(SMOOTHING_HZ / bin_hz))
        smoothed = np.convolve(self._mean_power(), np.ones(width) / width, mode="same")
        db = 10 * np.log10(smoothed + 1e-30)
        reference = db[(self.freqs >= REFERENCE_BAND_HZ[0]) & (self.freqs <= REFERENCE_BAND_HZ[1])]
        level = float(np.median(reference))
        above = np.flatnonzero(db > level - CUTOFF_DROP_DB)
        cutoff = float(self.freqs[above[-1]])
        return None if cutoff >= NYQUIST_MARGIN * self.rate / 2 else cutoff
