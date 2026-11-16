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


@pytest.fixture(scope="module")
def toolchain():
    return Toolchain.detect()


def test_flac_report_measures_the_decoded_half_scale_sine(fixtures, toolchain):
    data = exported(build_report(fixtures / "tone.flac", toolchain))
    assert data["signal"]["sample_peak_dbfs"] == pytest.approx(-6.02, abs=0.01)
    assert data["signal"]["rms_dbfs"] == pytest.approx(-9.03, abs=0.01)
    assert data["signal"]["decoded_frames"] == 96_000


def test_report_carries_schema_app_and_tool_versions(fixtures, toolchain):
    data = exported(build_report(fixtures / "tone.flac", toolchain))
    assert data["schema_version"] == "1.0"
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
