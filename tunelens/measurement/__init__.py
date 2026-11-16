"""Signal measurements on decoded audio. Pure: no I/O.

Levels are unweighted and not sine-referenced: a full-scale square wave is
0 dBFS RMS and a full-scale sine is -3.01 dBFS RMS.
"""

from collections.abc import Iterable
from dataclasses import dataclass, field

import numpy as np

from tunelens.measurement.spectrum import Spectrum


@dataclass(frozen=True)
class SampleStream:
    """Decoded audio: float32 chunks shaped (frames, channels), full scale = 1.0."""

    sample_rate: int
    channels: int
    chunks: Iterable[np.ndarray]


@dataclass(frozen=True)
class MeasurementSettings:
    full_scale_threshold_dbfs: float = -0.1
    silence_threshold_dbfs: float = -60.0


DEFAULT_SETTINGS = MeasurementSettings()


@dataclass(frozen=True)
class Loudness:
    """EBU R128 / ITU-R BS.1770, measured by FFmpeg's ebur128 filter."""

    integrated_lufs: float | None  # None: nothing passed the -70 LUFS absolute gate
    loudness_range_lu: float
    true_peak_dbtp: float  # oversampled; >= sample peak, may exceed 0 dBTP


@dataclass(frozen=True)
class SignalMeasurements:
    sample_peak_dbfs: float
    rms_dbfs: float
    crest_factor_db: float | None  # None when there is no signal
    full_scale_samples: int
    longest_full_scale_run: int
    decoded_frames: int
    analysis_sample_rate_hz: int
    dc_offset: list[float] = field(default_factory=list)  # per channel, linear (full scale = 1)
    channel_balance_db: float | None = None  # stereo only: left RMS minus right RMS
    stereo_correlation: float | None = None  # stereo only: Pearson, -1..1; None if a side is flat
    leading_silence_s: float = 0.0  # a wholly silent file is all leading silence
    trailing_silence_s: float = 0.0
    longest_inner_silence_s: float = 0.0
    spectrum_bands: list[tuple[float, float]] = field(default_factory=list)  # (Hz, dBFS RMS)
    spectral_cutoff_hz: float | None = None  # heuristic; see measurement/spectrum.py


def _dbfs(x: float) -> float:
    return float(20 * np.log10(x)) if x > 0 else float("-inf")


def _runs(mask: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Start indices and lengths of the True runs in a 1-D boolean array."""
    edges = np.flatnonzero(np.diff(np.concatenate(([0], mask.astype(np.int8), [0]))))
    starts, ends = edges[::2], edges[1::2]
    return starts, ends - starts


SILENCE_WINDOW_S = 0.01


class _Silence:
    """Silence in fixed windows: a window is silent when every sample in it, on every
    channel, is below the threshold. Partial windows carry over between chunks."""

    def __init__(self, sample_rate: int, threshold: float):
        self.window = max(1, round(sample_rate * SILENCE_WINDOW_S))
        self.threshold = threshold
        self.pending = np.zeros(0, dtype=np.float32)
        self.index = 0  # windows seen
        self.first_loud: int | None = None
        self.last_loud: int | None = None
        self.longest_gap = 0  # in windows, between loud windows

    def feed(self, frame_peaks: np.ndarray, final: bool = False) -> None:
        data = np.concatenate([self.pending, frame_peaks])
        whole = len(data) // self.window * self.window
        loud = data[:whole].reshape(-1, self.window).max(axis=1) >= self.threshold
        if final and whole < len(data):
            loud = np.append(loud, data[whole:].max() >= self.threshold)
            whole = len(data)
        self.pending = data[whole:]
        for offset in np.flatnonzero(loud):
            i = self.index + int(offset)
            if self.first_loud is None:
                self.first_loud = i
            else:
                self.longest_gap = max(self.longest_gap, i - self.last_loud - 1)
            self.last_loud = i
        self.index += len(loud)

    def seconds(self, frames: int, rate: int) -> tuple[float, float, float]:
        """(leading, trailing, longest inner) silence in seconds."""
        if self.first_loud is None:
            return frames / rate, 0.0, 0.0
        leading = self.first_loud * self.window
        trailing = max(0, frames - (self.last_loud + 1) * self.window)
        return leading / rate, trailing / rate, self.longest_gap * self.window / rate


def measure(
    stream: SampleStream, settings: MeasurementSettings = DEFAULT_SETTINGS
) -> SignalMeasurements:
    threshold = 10 ** (settings.full_scale_threshold_dbfs / 20)
    peak = 0.0
    count = 0
    channel_sum = np.zeros(stream.channels)
    channel_squares = np.zeros(stream.channels)
    cross = 0.0  # sum of left * right, stereo only
    silence = _Silence(stream.sample_rate, 10 ** (settings.silence_threshold_dbfs / 20))
    spectrum = Spectrum(stream.sample_rate)
    full_scale = 0
    longest_run = 0
    # Run still open at the end of the previous chunk, per channel and rail (+1, -1).
    open_run = {(ch, rail): 0 for ch in range(stream.channels) for rail in (1, -1)}

    for chunk in stream.chunks:
        magnitude = np.abs(chunk)
        silence.feed(magnitude.max(axis=1))
        peak = max(peak, float(magnitude.max(initial=0.0)))
        wide = chunk.astype(np.float64)
        spectrum.feed(wide.mean(axis=1))
        channel_sum += wide.sum(axis=0)
        channel_squares += np.square(wide).sum(axis=0)
        if stream.channels == 2:
            cross += float(np.dot(wide[:, 0], wide[:, 1]))
        count += chunk.size

        full_scale += int((magnitude >= threshold).sum())
        # A clipping run is pinned at one rail; crossing from +1 to -1 starts a new run.
        for rail, pinned in ((1, chunk >= threshold), (-1, chunk <= -threshold)):
            for ch in range(stream.channels):
                mask = pinned[:, ch]
                starts, lengths = _runs(mask)
                if len(starts) == 0:
                    open_run[ch, rail] = 0
                    continue
                reaches_end = starts[-1] + lengths[-1] == len(mask)
                if starts[0] == 0:
                    lengths[0] += open_run[ch, rail]
                longest_run = max(longest_run, int(lengths.max()))
                open_run[ch, rail] = int(lengths[-1]) if reaches_end else 0

    silence.feed(np.zeros(0, dtype=np.float32), final=True)
    frames = count // max(stream.channels, 1)
    leading, trailing, inner = silence.seconds(frames, stream.sample_rate)
    peak_db = _dbfs(peak)
    rms_db = _dbfs((channel_squares.sum() / count) ** 0.5) if count else float("-inf")
    balance, correlation = _stereo(channel_sum, channel_squares, cross, frames)
    return SignalMeasurements(
        sample_peak_dbfs=peak_db,
        rms_dbfs=rms_db,
        crest_factor_db=None if peak == 0 else peak_db - rms_db,
        full_scale_samples=full_scale,
        longest_full_scale_run=longest_run,
        decoded_frames=frames,
        analysis_sample_rate_hz=stream.sample_rate,
        dc_offset=[float(v) for v in channel_sum / frames] if frames else [],
        channel_balance_db=balance,
        stereo_correlation=correlation,
        leading_silence_s=leading,
        trailing_silence_s=trailing,
        longest_inner_silence_s=inner,
        spectrum_bands=spectrum.bands(),
        spectral_cutoff_hz=spectrum.cutoff_hz(),
    )


def _stereo(
    sums: np.ndarray, squares: np.ndarray, cross: float, frames: int
) -> tuple[float | None, float | None]:
    """(balance dB, correlation) for exactly two channels, else (None, None)."""
    if len(sums) != 2 or frames == 0:
        return None, None
    rms = np.sqrt(squares / frames)
    if rms[0] == 0 and rms[1] == 0:
        balance = None
    elif rms[1] == 0:
        balance = float("inf")
    elif rms[0] == 0:
        balance = float("-inf")
    else:
        balance = float(20 * np.log10(rms[0] / rms[1]))
    means = sums / frames
    variances = squares / frames - means**2
    if min(variances) <= 1e-12:  # a flat side has no defined correlation
        return balance, None
    covariance = cross / frames - means[0] * means[1]
    correlation = float(np.clip(covariance / np.sqrt(variances[0] * variances[1]), -1.0, 1.0))
    return balance, correlation
