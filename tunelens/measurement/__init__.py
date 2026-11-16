"""Signal measurements on decoded audio. Pure: no I/O.

Levels are unweighted and not sine-referenced: a full-scale square wave is
0 dBFS RMS and a full-scale sine is -3.01 dBFS RMS.
"""

from collections.abc import Iterable
from dataclasses import dataclass

import numpy as np


@dataclass(frozen=True)
class SampleStream:
    """Decoded audio: float32 chunks shaped (frames, channels), full scale = 1.0."""

    sample_rate: int
    channels: int
    chunks: Iterable[np.ndarray]


@dataclass(frozen=True)
class MeasurementSettings:
    full_scale_threshold_dbfs: float = -0.1


DEFAULT_SETTINGS = MeasurementSettings()


@dataclass(frozen=True)
class SignalMeasurements:
    sample_peak_dbfs: float
    rms_dbfs: float
    crest_factor_db: float | None  # None when there is no signal
    full_scale_samples: int
    longest_full_scale_run: int
    decoded_frames: int
    analysis_sample_rate_hz: int


def _dbfs(x: float) -> float:
    return float(20 * np.log10(x)) if x > 0 else float("-inf")


def _runs(mask: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Start indices and lengths of the True runs in a 1-D boolean array."""
    edges = np.flatnonzero(np.diff(np.concatenate(([0], mask.astype(np.int8), [0]))))
    starts, ends = edges[::2], edges[1::2]
    return starts, ends - starts


def measure(
    stream: SampleStream, settings: MeasurementSettings = DEFAULT_SETTINGS
) -> SignalMeasurements:
    threshold = 10 ** (settings.full_scale_threshold_dbfs / 20)
    peak = 0.0
    sum_squares = 0.0
    count = 0
    full_scale = 0
    longest_run = 0
    open_run = [0] * stream.channels  # run still open at the end of the previous chunk

    for chunk in stream.chunks:
        magnitude = np.abs(chunk)
        peak = max(peak, float(magnitude.max(initial=0.0)))
        sum_squares += float(np.sum(np.square(chunk, dtype=np.float64)))
        count += chunk.size

        at_full_scale = magnitude >= threshold
        full_scale += int(at_full_scale.sum())
        for ch in range(stream.channels):
            mask = at_full_scale[:, ch]
            starts, lengths = _runs(mask)
            if len(starts) == 0:
                open_run[ch] = 0
                continue
            reaches_end = starts[-1] + lengths[-1] == len(mask)
            if starts[0] == 0:
                lengths[0] += open_run[ch]
            longest_run = max(longest_run, int(lengths.max()))
            open_run[ch] = int(lengths[-1]) if reaches_end else 0

    peak_db = _dbfs(peak)
    rms_db = _dbfs((sum_squares / count) ** 0.5) if count else float("-inf")
    return SignalMeasurements(
        sample_peak_dbfs=peak_db,
        rms_dbfs=rms_db,
        crest_factor_db=None if peak == 0 else peak_db - rms_db,
        full_scale_samples=full_scale,
        longest_full_scale_run=longest_run,
        decoded_frames=count // max(stream.channels, 1),
        analysis_sample_rate_hz=stream.sample_rate,
    )
