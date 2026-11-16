"""Every generated target format: stream properties, tags, and decoded level.

Formats and their expected values live in fixture_formats.FORMATS, shared with the
fixture builder so the two can't drift.
"""

import pytest
from fixture_formats import FORMATS

from tunelens.inspection import inspect
from tunelens.report import build_report

pytestmark = pytest.mark.ffmpeg


@pytest.fixture
def built(fixtures):
    def path(name):
        target = fixtures / name
        if not target.exists():
            pytest.skip(f"this FFmpeg build lacks the {FORMATS[name].encoder} encoder")
        return target

    return path


@pytest.mark.parametrize("name", FORMATS)
def test_stream_properties(built, toolchain, name):
    f = FORMATS[name]
    result = inspect(built(name), toolchain)
    a = result.audio
    assert (a.container, a.codec, a.lossless, a.bit_depth) == (
        f.container,
        f.codec,
        f.lossless,
        f.bit_depth,
    )
    assert (a.sample_rate_hz, a.channels) == (48_000, 2)
    assert a.duration_seconds == pytest.approx(2.0, abs=0.05)
    assert result.file.extension_mismatch is False


@pytest.mark.parametrize("name", [n for n, f in FORMATS.items() if f.tagged])
def test_common_tags(built, toolchain, name):
    result = inspect(built(name), toolchain)
    assert result.problems == []
    common = result.tags.common
    assert (common.get("title"), common.get("artist"), common.get("album")) == (
        "Test Tone",
        "TuneLens",
        "Fixtures",
    )


@pytest.mark.parametrize("name", FORMATS)
def test_decoded_half_scale_sine(built, toolchain, name):
    report = build_report(built(name), toolchain)
    assert report.problems == []
    # Lossless must be exact; lossy codecs may move the peak a little.
    tolerance = 0.01 if FORMATS[name].lossless else 0.5
    assert report.signal.sample_peak_dbfs == pytest.approx(-6.02, abs=tolerance)
