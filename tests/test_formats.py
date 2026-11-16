"""Every generated target format: stream properties, tags, and decoded level.

Expected values are what the encoder was asked to produce, not what TuneLens reports.
"""

import pytest

from tunelens.inspection import inspect
from tunelens.report import build_report
from tunelens.toolchain import Toolchain

pytestmark = pytest.mark.ffmpeg

# name: (container, codec, lossless, bit_depth, tagged)
FORMATS = {
    "aac.m4a": ("mp4", "aac", False, None, True),
    "alac.m4a": ("mp4", "alac", True, 16, True),
    "adts.aac": ("aac", "aac", False, None, False),  # raw ADTS carries no tags
    "vorbis.ogg": ("ogg", "vorbis", False, None, True),
    "tone.opus": ("ogg", "opus", False, None, True),
    "tone.wv": ("wv", "wavpack", True, 16, True),
    "tone.aiff": ("aiff", "pcm_s16be", True, 16, True),
    "tagged.wav": ("wav", "pcm_s16le", True, 16, True),
}


@pytest.fixture(scope="module")
def toolchain():
    return Toolchain.detect()


@pytest.mark.parametrize("name", FORMATS)
def test_stream_properties(fixtures, toolchain, name):
    container, codec, lossless, bit_depth, _ = FORMATS[name]
    result = inspect(fixtures / name, toolchain)
    a = result.audio
    assert (a.container, a.codec, a.lossless, a.bit_depth) == (
        container,
        codec,
        lossless,
        bit_depth,
    )
    assert (a.sample_rate_hz, a.channels) == (48_000, 2)
    assert a.duration_seconds == pytest.approx(2.0, abs=0.05)
    assert result.file.extension_mismatch is False


@pytest.mark.parametrize("name", [n for n, f in FORMATS.items() if f[4]])
def test_common_tags(fixtures, toolchain, name):
    result = inspect(fixtures / name, toolchain)
    assert result.problems == []
    common = result.tags.common
    assert (common.get("title"), common.get("artist"), common.get("album")) == (
        "Test Tone",
        "TuneLens",
        "Fixtures",
    )


@pytest.mark.parametrize("name", FORMATS)
def test_decoded_half_scale_sine(fixtures, toolchain, name):
    lossless = FORMATS[name][2]
    report = build_report(fixtures / name, toolchain)
    assert report.problems == []
    # Lossless must be exact; lossy codecs may move the peak a little.
    assert report.signal.sample_peak_dbfs == pytest.approx(-6.02, abs=0.01 if lossless else 0.5)
