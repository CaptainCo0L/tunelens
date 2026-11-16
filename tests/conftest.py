"""Generated audio fixtures. Built with FFmpeg's lavfi sources; no real music is committed.

Each file is built only if missing, and the whole set is rebuilt when this recipe
changes. A file whose encoder this FFmpeg build lacks is not built, and tests that
need it skip.
"""

import hashlib
import shutil
import subprocess
from collections.abc import Callable
from pathlib import Path

import pytest
from fixture_formats import FORMATS

from tunelens.toolchain import Toolchain

GENERATED = Path(__file__).parent / "fixtures" / "generated"
HAVE_FFMPEG = bool(shutil.which("ffmpeg") and shutil.which("ffprobe"))

SINE = "sine=frequency=1000:sample_rate=48000:duration=2"
NOISE = "anoisesrc=color=white:amplitude=0.3:seed=42:sample_rate=44100:duration=3"
HALF_SINE = "aevalsrc=0.5*sin(2*PI*1000*t)|0.5*sin(2*PI*1000*t):s=48000:d=2"
TAGS = (
    "-metadata",
    "title=Test Tone",
    "-metadata",
    "artist=TuneLens",
    "-metadata",
    "album=Fixtures",
)


def _ffmpeg(*args: str) -> None:
    subprocess.run(
        ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", *args],
        check=True,
        capture_output=True,
    )


def _lavfi(source: str, *args: str) -> Callable[[Path, Path], None]:
    return lambda _d, out: _ffmpeg("-f", "lavfi", "-i", source, *args, str(out))


def _with_art(d: Path, out: Path) -> None:
    """MP3 with front-cover artwork: an attached-pic video stream to FFprobe."""
    cover = d / "cover.png"
    _ffmpeg("-f", "lavfi", "-i", "color=c=red:s=64x48:d=1", "-frames:v", "1", str(cover))
    _ffmpeg(
        "-i", str(d / "tone.mp3"), "-i", str(cover), "-map", "0:a", "-map", "1:v",
        "-c", "copy", "-id3v2_version", "3", "-disposition:v", "attached_pic",
        "-metadata:s:v", "comment=Cover (front)", str(out),
    )  # fmt: skip


def _damaged(d: Path, out: Path) -> None:
    """Valid headers, damaged frames: probes fine, FFmpeg conceals errors and exits 0."""
    data = bytearray((d / "tone.flac").read_bytes())
    third = len(data) // 3
    for i in range(third, third + 4000):
        data[i] = (data[i] * 7 + 13) & 0xFF
    out.write_bytes(data)


# name: (encoder needed, or None; builder(dir, output path)). Order matters:
# later entries may read earlier ones.
RECIPES: dict[str, tuple[str | None, Callable[[Path, Path], None]]] = {
    "tone.flac": (
        "flac",
        _lavfi(
            HALF_SINE, *TAGS, "-c:a", "flac", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"
        ),
    ),
    "tone.mp3": (
        "libmp3lame",
        _lavfi(SINE, "-ac", "2", *TAGS, "-c:a", "libmp3lame", "-b:a", "192k"),
    ),
    "mp3_in_disguise.flac": (None, lambda d, out: shutil.copy(d / "tone.mp3", out)),
    "with_art.mp3": (None, _with_art),
    "low.mp3": ("libmp3lame", _lavfi(SINE, "-c:a", "libmp3lame", "-b:a", "96k")),
    "clipped.wav": (  # 1.5x full scale saturates on conversion to 16-bit
        "pcm_s16le",
        _lavfi("aevalsrc=1.5*sin(2*PI*1000*t):s=48000:d=1", "-c:a", "pcm_s16le"),
    ),
    # Inter-sample peak: a sine at fs/4 with a 45-degree phase puts every sample at 0.707 of
    # the wave's peak. Sample peak 0 dBFS (float WAV keeps it exact), true peak +3.01 dBTP.
    # The fades matter: a tone that starts at full scale overshoots further (+3.6 dBTP).
    "isp.wav": (
        "pcm_f32le",
        _lavfi(
            "aevalsrc=sqrt(2)*sin(2*PI*12000*t+PI/4):s=48000:d=1,"
            "afade=t=in:d=0.1,afade=t=out:st=0.9:d=0.1",
            "-c:a",
            "pcm_f32le",
        ),
    ),
    "silence.wav": (
        "pcm_s16le",
        _lavfi("anullsrc=r=44100:cl=stereo", "-t", "1", "-c:a", "pcm_s16le"),
    ),
    **{name: (f.encoder, _lavfi(HALF_SINE, *TAGS, *f.args)) for name, f in FORMATS.items()},
    # Seeded white noise (broadband, so a spectral cutoff is meaningful): lossless, a 128 kb/s
    # MP3 of it (LAME low-passes), and that MP3 decoded back to FLAC (a lossy transcode).
    "noise.flac": ("flac", _lavfi(NOISE, "-ac", "2", "-c:a", "flac")),
    # Stereo matters: LAME picks its low-pass per channel, so 128k mono keeps ~20 kHz but
    # 128k stereo cuts at ~16.8 kHz.
    "noise_128k.mp3": (
        "libmp3lame",
        _lavfi(NOISE, "-ac", "2", "-c:a", "libmp3lame", "-b:a", "128k"),
    ),
    "transcoded.flac": (
        None,
        lambda d, out: _ffmpeg("-i", str(d / "noise_128k.mp3"), "-c:a", "flac", str(out)),
    ),
    "damaged.flac": (None, _damaged),
    # An interrupted download: the header still declares 2 s, but only ~1 s decodes.
    "truncated.flac": (
        None,
        lambda d, out: out.write_bytes((d / "tone.flac").read_bytes()[:65_000]),
    ),
    "garbage.mp3": (None, lambda _d, out: out.write_bytes(b"not an mp3 file\x00\xff" * 64)),
}


def _recipe_hash() -> str:
    here = Path(__file__).parent
    sources = (here / "conftest.py", here / "fixture_formats.py")
    return hashlib.sha256(b"".join(p.read_bytes() for p in sources)).hexdigest()[:16]


def _encoders() -> set[str]:
    out = subprocess.run(["ffmpeg", "-hide_banner", "-encoders"], capture_output=True, text=True)
    return {line.split()[1] for line in out.stdout.splitlines() if line[:2] == " A"}


def _build_missing(d: Path) -> None:
    stamp = d / ".recipe"
    if d.exists() and (not stamp.exists() or stamp.read_text() != _recipe_hash()):
        shutil.rmtree(d)
    d.mkdir(parents=True, exist_ok=True)
    encoders = _encoders()
    for name, (encoder, build) in RECIPES.items():
        target = d / name
        if target.exists() or (encoder is not None and encoder not in encoders):
            continue
        partial = d / f"partial-{name}"  # keeps the extension FFmpeg picks the muxer from
        try:
            build(d, partial)
        except (subprocess.CalledProcessError, FileNotFoundError):
            partial.unlink(missing_ok=True)  # e.g. built from a sibling that couldn't be built
            continue
        partial.replace(target)
    stamp.write_text(_recipe_hash())


@pytest.fixture(scope="session")
def fixtures() -> Path:
    if not HAVE_FFMPEG:
        pytest.skip("ffmpeg/ffprobe not on PATH")
    _build_missing(GENERATED)
    return GENERATED


@pytest.fixture(scope="session")
def toolchain() -> Toolchain:
    return Toolchain.detect()
