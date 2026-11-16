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


def pieces(*parts, rate=48_000, chunk=4_096):
    """Mono stream of (kind, seconds) parts: "tone" = 1 kHz at half scale, "quiet" = zeros."""
    blocks = []
    for kind, seconds in parts:
        t = np.arange(round(rate * seconds)) / rate
        blocks.append(0.5 * np.sin(2 * np.pi * 1_000 * t) if kind == "tone" else 0 * t)
    frames = np.concatenate(blocks).astype(np.float32)[:, None]
    return SampleStream(rate, 1, (frames[i : i + chunk] for i in range(0, len(frames), chunk)))


def test_silence_is_measured_at_the_start_end_and_between():
    result = measure(
        pieces(("quiet", 0.5), ("tone", 1.0), ("quiet", 0.25), ("tone", 1.0), ("quiet", 0.75))
    )
    assert result.leading_silence_s == pytest.approx(0.5, abs=0.01)
    assert result.longest_inner_silence_s == pytest.approx(0.25, abs=0.01)
    assert result.trailing_silence_s == pytest.approx(0.75, abs=0.01)


def test_a_wholly_silent_stream_is_all_leading_silence():
    result = measure(pieces(("quiet", 2.0)))
    assert result.leading_silence_s == pytest.approx(2.0, abs=0.01)
    assert result.trailing_silence_s == 0.0
    assert result.longest_inner_silence_s == 0.0


def test_quiet_but_not_silent_audio_is_not_silence():
    t = np.arange(48_000) / 48_000
    quiet = (0.002 * np.sin(2 * np.pi * 1_000 * t)).astype(np.float32)[:, None]  # -54 dBFS
    result = measure(SampleStream(48_000, 1, iter([quiet])))
    assert result.leading_silence_s == 0.0


def noise(*, cutoff_hz=None, rate=48_000, seconds=3.0, chunk=4_096, seed=7):
    """White noise at -16 dBFS RMS, optionally with an ideal (brick-wall) low-pass."""
    rng = np.random.default_rng(seed)
    x = rng.normal(0, 0.15, int(rate * seconds))
    if cutoff_hz is not None:
        spectrum = np.fft.rfft(x)
        spectrum[np.fft.rfftfreq(len(x), 1 / rate) > cutoff_hz] = 0
        x = np.fft.irfft(spectrum, len(x))
    frames = x.astype(np.float32)[:, None]
    return SampleStream(rate, 1, (frames[i : i + chunk] for i in range(0, len(frames), chunk)))


def band_level(result, centre_hz):
    [(_, level)] = [b for b in result.spectrum_bands if abs(b[0] - centre_hz) < 1]
    return level


def test_sine_energy_lands_in_its_third_octave_band_at_its_rms_level():
    result = measure(sine(0.5, seconds=2.0))
    assert band_level(result, 1000) == pytest.approx(-9.03, abs=0.1)
    assert band_level(result, 4000) < -60


def test_band_levels_add_up_to_the_rms_level():
    result = measure(noise())
    total = 10 * np.log10(sum(10 ** (level / 10) for _, level in result.spectrum_bands))
    assert total == pytest.approx(result.rms_dbfs, abs=0.3)


def test_cutoff_of_low_passed_noise_is_found():
    assert measure(noise(cutoff_hz=16_000)).spectral_cutoff_hz == pytest.approx(16_000, abs=200)


def test_full_band_noise_has_no_cutoff_below_nyquist():
    assert measure(noise()).spectral_cutoff_hz is None


def test_a_pure_tone_is_not_broadband_so_has_no_cutoff_estimate():
    assert measure(sine(0.5, seconds=2.0)).spectral_cutoff_hz is None


def test_too_short_for_one_fft_block_has_no_spectrum():
    result = measure(sine(0.5, seconds=0.1))
    assert result.spectrum_bands == []
    assert result.spectral_cutoff_hz is None
