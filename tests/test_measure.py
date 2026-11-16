import numpy as np
import pytest

from tunelens.measurement import SampleStream, measure


def sine(amplitude, *, rate=48_000, freq=1_000, seconds=1.0, channels=1, chunk=4_096):
    """A whole number of cycles of a sine, delivered in fixed-size chunks."""
    t = np.arange(int(rate * seconds)) / rate
    mono = (amplitude * np.sin(2 * np.pi * freq * t)).astype(np.float32)
    frames = np.repeat(mono[:, None], channels, axis=1)
    return SampleStream(
        sample_rate=rate,
        channels=channels,
        chunks=(frames[i : i + chunk] for i in range(0, len(frames), chunk)),
    )


def test_half_scale_sine_has_sample_peak_of_minus_6_02_dbfs():
    result = measure(sine(0.5))
    assert result.sample_peak_dbfs == pytest.approx(-6.02, abs=0.01)


def test_half_scale_sine_has_unweighted_rms_of_minus_9_03_dbfs():
    result = measure(sine(0.5))
    assert result.rms_dbfs == pytest.approx(-9.03, abs=0.01)


def test_sine_crest_factor_is_3_01_db():
    result = measure(sine(0.5))
    assert result.crest_factor_db == pytest.approx(3.01, abs=0.01)


def test_digital_silence_has_minus_infinite_levels_and_no_crest_factor():
    result = measure(sine(0.0))
    assert result.sample_peak_dbfs == float("-inf")
    assert result.rms_dbfs == float("-inf")
    assert result.crest_factor_db is None


def stream_of(*chunks, rate=48_000):
    arrays = [np.asarray(c, dtype=np.float32) for c in chunks]
    arrays = [a[:, None] if a.ndim == 1 else a for a in arrays]
    return SampleStream(sample_rate=rate, channels=arrays[0].shape[1], chunks=iter(arrays))


def test_full_scale_run_is_counted_across_chunk_boundaries():
    result = measure(stream_of([0.0, 1.0, 1.0], [-1.0, 0.0, 0.5]))
    assert result.full_scale_samples == 3
    assert result.longest_full_scale_run == 3


def test_full_scale_threshold_defaults_to_minus_0_1_dbfs():
    # -0.1 dBFS is a linear magnitude of 0.98855
    result = measure(stream_of([0.99, -0.99, 0.98]))
    assert result.full_scale_samples == 2


def test_full_scale_runs_are_per_channel():
    left_right = [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
    result = measure(stream_of(left_right))
    assert result.full_scale_samples == 4
    assert result.longest_full_scale_run == 2


def test_reports_decoded_frames_and_analysis_rate_for_a_stereo_stream():
    result = measure(sine(0.5, rate=44_100, seconds=2.0, channels=2))
    assert result.decoded_frames == 88_200
    assert result.analysis_sample_rate_hz == 44_100
