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
    result = measure(stream_of([0.0, 1.0, 1.0], [1.0, 0.0, 0.5]))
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


def stereo(left, right, *, rate=48_000, freq=1_000, seconds=1.0, chunk=4_096):
    """Each side is a function of the phase angle (radians) over whole cycles."""
    t = np.arange(int(rate * seconds)) / rate
    angle = 2 * np.pi * freq * t
    frames = np.stack([left(angle), right(angle)], axis=1).astype(np.float32)
    return SampleStream(
        sample_rate=rate,
        channels=2,
        chunks=(frames[i : i + chunk] for i in range(0, len(frames), chunk)),
    )


def test_dc_offset_is_the_per_channel_mean():
    result = measure(stereo(lambda a: 0.5 * np.sin(a) + 0.1, lambda a: 0.5 * np.sin(a) - 0.05))
    assert result.dc_offset == pytest.approx([0.1, -0.05], abs=1e-4)


def test_channel_balance_is_left_rms_minus_right_rms_in_db():
    result = measure(stereo(lambda a: 0.5 * np.sin(a), lambda a: 0.25 * np.sin(a)))
    assert result.channel_balance_db == pytest.approx(6.02, abs=0.01)


@pytest.mark.parametrize(
    ("right", "correlation"),
    [
        (lambda a: 0.5 * np.sin(a), 1.0),  # identical: mono in stereo
        (lambda a: -0.5 * np.sin(a), -1.0),  # polarity inverted
        (lambda a: 0.5 * np.cos(a), 0.0),  # 90 degrees apart
    ],
)
def test_stereo_correlation(right, correlation):
    result = measure(stereo(lambda a: 0.5 * np.sin(a), right))
    assert result.stereo_correlation == pytest.approx(correlation, abs=1e-3)


def test_mono_has_no_balance_or_correlation():
    result = measure(sine(0.5))
    assert result.channel_balance_db is None
    assert result.stereo_correlation is None
    assert result.dc_offset == pytest.approx([0.0], abs=1e-4)


def test_one_silent_channel_has_no_correlation_and_infinite_balance():
    result = measure(stereo(lambda a: 0.5 * np.sin(a), lambda a: 0 * a))
    assert result.stereo_correlation is None
    assert result.channel_balance_db == float("inf")


def test_a_full_scale_run_stays_on_one_rail():
    # +1 +1 -1 -1 is a full-scale waveform crossing zero, not a sample pinned at a rail.
    result = measure(stream_of([1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0]))
    assert result.full_scale_samples == 7
    assert result.longest_full_scale_run == 2
