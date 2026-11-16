"""Generated audio fixtures. Built with FFmpeg's lavfi sources; no real music is committed."""

import shutil
import subprocess
from pathlib import Path

import pytest

GENERATED = Path(__file__).parent / "fixtures" / "generated"
HAVE_FFMPEG = bool(shutil.which("ffmpeg") and shutil.which("ffprobe"))

SINE = "sine=frequency=1000:sample_rate=48000:duration=2"
HALF_SINE = "aevalsrc=0.5*sin(2*PI*1000*t)|0.5*sin(2*PI*1000*t):s=48000:d=2"
FORMATS = {
    "aac.m4a": ["-c:a", "aac", "-b:a", "256k"],
    "alac.m4a": ["-c:a", "alac", "-sample_fmt", "s16p"],
    "adts.aac": ["-c:a", "aac", "-b:a", "256k"],
    "vorbis.ogg": ["-c:a", "libvorbis", "-q:a", "6"],
    "tone.opus": ["-c:a", "libopus", "-b:a", "128k"],
    "tone.wv": ["-c:a", "wavpack", "-sample_fmt", "s16p"],
    "tone.aiff": ["-c:a", "pcm_s16be", "-write_id3v2", "1"],
    "tagged.wav": ["-c:a", "pcm_s16le", "-write_id3v2", "1"],
}
TAGS = [
    "-metadata",
    "title=Test Tone",
    "-metadata",
    "artist=TuneLens",
    "-metadata",
    "album=Fixtures",
]


def _ffmpeg(*args: str) -> None:
    subprocess.run(
        ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", *args],
        check=True,
        capture_output=True,
    )


def _build(d: Path) -> None:
    # FLAC, 24-bit stereo, tagged. Half-scale sine via aevalsrc.
    half_sine = "aevalsrc=0.5*sin(2*PI*1000*t)|0.5*sin(2*PI*1000*t):s=48000:d=2"
    _ffmpeg(
        "-f",
        "lavfi",
        "-i",
        half_sine,
        *TAGS,
        "-c:a",
        "flac",
        "-sample_fmt",
        "s32",
        "-bits_per_raw_sample",
        "24",
        str(d / "tone.flac"),
    )
    # MP3, 192 kb/s CBR, ID3 tags, no artwork.
    _ffmpeg(
        "-f",
        "lavfi",
        "-i",
        SINE,
        "-ac",
        "2",
        *TAGS,
        "-c:a",
        "libmp3lame",
        "-b:a",
        "192k",
        str(d / "tone.mp3"),
    )
    # Same MP3 bytes under a lying extension.
    shutil.copy(d / "tone.mp3", d / "mp3_in_disguise.flac")
    # MP3 with embedded front-cover artwork (an attached-pic video stream to FFprobe).
    _ffmpeg("-f", "lavfi", "-i", "color=c=red:s=64x48:d=1", "-frames:v", "1", str(d / "cover.png"))
    _ffmpeg(
        "-i",
        str(d / "tone.mp3"),
        "-i",
        str(d / "cover.png"),
        "-map",
        "0:a",
        "-map",
        "1:v",
        "-c",
        "copy",
        "-id3v2_version",
        "3",
        "-disposition:v",
        "attached_pic",
        "-metadata:s:v",
        "comment=Cover (front)",
        str(d / "with_art.mp3"),
    )
    # Low-bitrate MP3, no tags.
    _ffmpeg("-f", "lavfi", "-i", SINE, "-c:a", "libmp3lame", "-b:a", "96k", str(d / "low.mp3"))
    # Hard-clipped 16-bit WAV: 1.5x full-scale sine saturates on conversion.
    _ffmpeg(
        "-f",
        "lavfi",
        "-i",
        "aevalsrc=1.5*sin(2*PI*1000*t):s=48000:d=1",
        "-c:a",
        "pcm_s16le",
        str(d / "clipped.wav"),
    )
    # Pure digital silence.
    _ffmpeg(
        "-f",
        "lavfi",
        "-i",
        "anullsrc=r=44100:cl=stereo",
        "-t",
        "1",
        "-c:a",
        "pcm_s16le",
        str(d / "silence.wav"),
    )
    # One half-scale stereo tone per remaining target format (APE is decode-only in FFmpeg).
    for name, codec_args in FORMATS.items():
        _ffmpeg("-f", "lavfi", "-i", HALF_SINE, *TAGS, *codec_args, str(d / name))
    # Valid headers, damaged frames: probes fine, FFmpeg conceals errors and still exits 0.
    damaged = bytearray((d / "tone.flac").read_bytes())
    third = len(damaged) // 3
    for i in range(third, third + 4000):
        damaged[i] = (damaged[i] * 7 + 13) & 0xFF
    (d / "damaged.flac").write_bytes(damaged)
    # Not audio at all.
    (d / "garbage.mp3").write_bytes(b"this is not an mp3 file\x00\xff" * 64)


@pytest.fixture(scope="session")
def fixtures() -> Path:
    if not HAVE_FFMPEG:
        pytest.skip("ffmpeg/ffprobe not on PATH")
    marker = GENERATED / ".complete"
    if not marker.exists():
        GENERATED.mkdir(parents=True, exist_ok=True)
        _build(GENERATED)
        marker.touch()
    return GENERATED
