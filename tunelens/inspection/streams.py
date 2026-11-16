"""FFprobe: container and stream properties, plus artwork dimensions."""

import json
from dataclasses import dataclass, field
from pathlib import Path

from tunelens.model import Artwork, AudioProperties, Problem
from tunelens.toolchain import Toolchain, media_url

PROBE_TIMEOUT_S = 15

_LOSSLESS = {"flac", "alac", "wavpack", "ape", "tta", "truehd", "mlp"}
_LOSSY = {"mp3", "mp2", "aac", "vorbis", "opus", "ac3", "eac3", "wmav1", "wmav2", "dts"}

# FFprobe's demuxer names, normalised to the container name we report.
_CONTAINERS = {"mov,mp4,m4a,3gp,3g2,mj2": "mp4", "matroska,webm": "matroska"}

_PICTURE_MIME = {"mjpeg": "image/jpeg", "png": "image/png", "bmp": "image/bmp", "gif": "image/gif"}


@dataclass
class Probe:
    audio: AudioProperties = field(default_factory=AudioProperties)
    artwork: list[Artwork] | None = None  # None until FFprobe has actually read the file
    tags: dict[str, str] = field(default_factory=dict)  # container-level, keys lowercased
    problems: list[Problem] = field(default_factory=list)


def _int(v) -> int | None:
    try:
        return int(v)
    except (TypeError, ValueError):
        return None


def _float(v) -> float | None:
    try:
        return float(v)
    except (TypeError, ValueError):
        return None


def _is_lossless(codec: str | None) -> bool | None:
    if codec is None:
        return None
    if codec in _LOSSLESS or codec.startswith("pcm_"):
        return True
    if codec in _LOSSY:
        return False
    return None


def _picture_type(stream: dict) -> str | None:
    comment = (stream.get("tags") or {}).get("comment", "")
    if not comment:
        return None
    return (
        comment.lower().replace("(", "").replace(")", "").replace(" ", "_")
    )  # "Cover (front)" → cover_front


def probe(path: Path, toolchain: Toolchain, size_bytes: int) -> Probe:
    if not toolchain.ffprobe:
        return Probe(problems=[Problem("toolchain", "ffprobe not found on PATH")])

    result = toolchain.run(
        toolchain.ffprobe,
        ["-v", "error", "-show_format", "-show_streams", "-of", "json", media_url(path)],
        timeout=PROBE_TIMEOUT_S,
    )
    if not result.ok:
        problem = Problem("inspect", "ffprobe could not read the file", result.stderr_tail())
        return Probe(problems=[problem])

    try:
        # Lenient decode: some FFprobe builds pass non-UTF-8 tag bytes straight through.
        data = json.loads(result.stdout.decode("utf-8", errors="replace"))
    except ValueError as e:
        return Probe(problems=[Problem("inspect", "ffprobe output was not valid JSON", str(e))])
    fmt = data.get("format", {})
    streams = data.get("streams", [])
    pictures = [s for s in streams if (s.get("disposition") or {}).get("attached_pic") == 1]
    audio_streams = [s for s in streams if s.get("codec_type") == "audio"]
    artwork = [
        Artwork(
            _picture_type(s),
            _PICTURE_MIME.get(s.get("codec_name")),
            _int(s.get("width")),
            _int(s.get("height")),
        )
        for s in pictures
    ]
    if not audio_streams:
        return Probe(artwork=artwork, problems=[Problem("inspect", "No audio stream in the file")])

    a = audio_streams[0]
    codec = a.get("codec_name")
    lossless = _is_lossless(codec)
    duration = _float(a.get("duration")) or _float(fmt.get("duration"))
    bit_depth = None
    if lossless:
        bit_depth = _int(a.get("bits_per_raw_sample")) or _int(a.get("bits_per_sample")) or None
    container = fmt.get("format_name")
    tags = {k.lower(): v for k, v in (fmt.get("tags") or {}).items()}

    audio = AudioProperties(
        container=_CONTAINERS.get(container, container),
        codec=codec,
        codec_profile=a.get("profile"),
        lossless=lossless,
        duration_seconds=duration,
        stream_bitrate_bps=_int(a.get("bit_rate")),
        container_bitrate_bps=round(size_bytes * 8 / duration) if duration else None,
        sample_rate_hz=_int(a.get("sample_rate")),
        bit_depth=bit_depth,
        sample_format=a.get("sample_fmt"),
        channels=_int(a.get("channels")),
        channel_layout=a.get("channel_layout"),
        encoder=tags.get("encoder"),
        audio_stream_count=len(audio_streams),
    )
    return Probe(audio, artwork, tags)
