"""End to end: real file → build_report() → to_json() → strict JSON."""

import hashlib
import json
import threading

import pytest

from tunelens.export import to_json
from tunelens.report import build_report
from tunelens.toolchain import Toolchain

pytestmark = pytest.mark.ffmpeg


def _reject_constant(name):
    raise ValueError(f"not valid JSON: {name}")


def exported(report) -> dict:
    """Parse the export the way a strict JSON consumer would (no NaN/Infinity)."""
    return json.loads(to_json(report), parse_constant=_reject_constant)


def test_flac_report_measures_the_decoded_half_scale_sine(fixtures, toolchain):
    data = exported(build_report(fixtures / "tone.flac", toolchain))
    assert data["signal"]["sample_peak_dbfs"] == pytest.approx(-6.02, abs=0.01)
    assert data["signal"]["rms_dbfs"] == pytest.approx(-9.03, abs=0.01)
    assert data["signal"]["decoded_frames"] == 96_000


def test_report_carries_schema_app_and_tool_versions(fixtures, toolchain):
    data = exported(build_report(fixtures / "tone.flac", toolchain))
    assert data["schema_version"] == "1.1"
    assert data["tunelens_version"] == "0.1.0"
    assert data["generated_at"].endswith("Z")
    assert data["tools"]["ffmpeg"] and data["tools"]["ffprobe"] and data["tools"]["mutagen"]
    assert data["signal"]["settings"]["full_scale_threshold_dbfs"] == -0.1


def test_clipped_wav_gets_a_full_scale_runs_warning(fixtures, toolchain):
    data = exported(build_report(fixtures / "clipped.wav", toolchain))
    [obs] = [o for o in data["observations"] if o["rule"] == "signal.full_scale_runs"]
    assert obs["severity"] == "warning"


def test_digital_silence_exports_as_valid_json(fixtures, toolchain):
    data = exported(build_report(fixtures / "silence.wav", toolchain))
    assert data["signal"]["sample_peak_dbfs"] == "-inf"
    assert data["signal"]["crest_factor_db"] is None


def test_unreadable_file_gives_a_report_of_problems_not_an_exception(fixtures, toolchain):
    data = exported(build_report(fixtures / "garbage.mp3", toolchain))
    assert data["signal"] is None
    assert {p["stage"] for p in data["problems"]} >= {"inspect", "decode"}


def test_missing_ffmpeg_skips_signal_but_keeps_inspection(fixtures, toolchain):
    no_ffmpeg = Toolchain(ffprobe=toolchain.ffprobe, ffmpeg=None)
    data = exported(build_report(fixtures / "tone.flac", no_ffmpeg))
    assert data["audio"]["codec"] == "flac"
    assert data["signal"] is None
    assert [p["stage"] for p in data["problems"]] == ["toolchain"]


def test_cancelled_analysis_records_a_decode_problem(fixtures, toolchain):
    cancel = threading.Event()
    cancel.set()
    data = exported(build_report(fixtures / "tone.flac", toolchain, cancel=cancel))
    assert data["signal"] is None
    assert [p["message"] for p in data["problems"]] == ["Analysis cancelled"]


def test_source_file_is_byte_identical_after_analysis(fixtures, toolchain):
    path = fixtures / "with_art.mp3"
    before = hashlib.sha256(path.read_bytes()).hexdigest()
    build_report(path, toolchain)
    assert hashlib.sha256(path.read_bytes()).hexdigest() == before


def test_damaged_frames_keep_measurements_but_record_the_decoder_errors(fixtures, toolchain):
    data = exported(build_report(fixtures / "damaged.flac", toolchain))
    assert data["signal"] is not None
    [problem] = [p for p in data["problems"] if p["stage"] == "decode"]
    assert problem["message"] == "Decoder reported errors; measurements include concealed audio"
    assert "Invalid data" in problem["detail"]


def test_truncated_file_is_flagged_by_its_decoded_length(fixtures, toolchain):
    data = exported(build_report(fixtures / "truncated.flac", toolchain))
    [obs] = [o for o in data["observations"] if o["rule"] == "file.decoded_length_mismatch"]
    assert obs["severity"] == "warning"
    assert obs["observed"]["declared_seconds"] == 2.0
    assert obs["observed"]["decoded_seconds"] == pytest.approx(0.94, abs=0.1)


def test_half_scale_stereo_sine_measures_minus_6_lufs_and_minus_6_dbtp(fixtures, toolchain):
    # BS.1770: a stereo 1 kHz sine's integrated loudness equals its peak level in dBFS.
    loudness = exported(build_report(fixtures / "tone.flac", toolchain))["loudness"]
    assert loudness["integrated_lufs"] == pytest.approx(-6.0, abs=0.1)
    assert loudness["true_peak_dbtp"] == pytest.approx(-6.0, abs=0.1)
    assert loudness["loudness_range_lu"] == pytest.approx(0.0, abs=0.1)


def test_true_peak_finds_the_inter_sample_peak_the_samples_miss(fixtures, toolchain):
    data = exported(build_report(fixtures / "isp.wav", toolchain))
    assert data["signal"]["sample_peak_dbfs"] == pytest.approx(0.0, abs=0.01)
    # ebur128 prints its summary to 0.1 dB.
    assert data["loudness"]["true_peak_dbtp"] == pytest.approx(3.01, abs=0.15)


def test_silence_has_no_measurable_loudness(fixtures, toolchain):
    data = exported(build_report(fixtures / "silence.wav", toolchain))
    assert data["loudness"]["integrated_lufs"] is None  # below the -70 LUFS absolute gate
    assert data["loudness"]["true_peak_dbtp"] == "-inf"
    assert data["problems"] == []  # FFmpeg's channel-layout warning is not a problem


def test_inter_sample_overs_are_reported_as_a_warning(fixtures, toolchain):
    data = exported(build_report(fixtures / "isp.wav", toolchain))
    [obs] = [o for o in data["observations"] if o["rule"] == "signal.true_peak_over"]
    assert obs["severity"] == "warning"


def test_digital_silence_file_is_observed_as_silent(fixtures, toolchain):
    data = exported(build_report(fixtures / "silence.wav", toolchain))
    assert "signal.silent" in {o["rule"] for o in data["observations"]}
    assert "signal.silent" not in {
        o["rule"] for o in exported(build_report(fixtures / "tone.flac", toolchain))["observations"]
    }


@pytest.mark.parametrize(
    ("name", "cut", "observed"),
    [
        ("noise.flac", False, False),  # lossless, full band
        ("noise_128k.mp3", True, False),  # cut, but a lossy encoder is expected to low-pass
        ("transcoded.flac", True, True),  # a lossless file that carries a lossy cutoff
    ],
)
def test_spectral_cutoff_on_real_encodes(fixtures, toolchain, name, cut, observed):
    data = exported(build_report(fixtures / name, toolchain))
    cutoff = data["signal"]["spectral_cutoff_hz"]
    if cut:
        assert 14_000 < cutoff < 20_000
    else:
        assert cutoff is None
    assert ("signal.spectral_cutoff" in {o["rule"] for o in data["observations"]}) is observed
