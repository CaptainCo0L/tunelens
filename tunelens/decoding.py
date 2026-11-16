"""decode(): the seam between FFmpeg and measurement.

Production adapter: FFmpeg writes raw float32 PCM to a pipe, read in fixed-size chunks.
Test adapter: any SampleStream built in memory (see tests/test_measure.py).
"""

import subprocess
import threading
from collections.abc import Iterator
from dataclasses import dataclass, field
from pathlib import Path

import numpy as np

from tunelens.measurement import SampleStream
from tunelens.toolchain import Toolchain, media_url

CHUNK_FRAMES = 65_536


@dataclass
class Decoded:
    """The stream, plus anything the decoder logged. `messages` is complete only once
    the stream has been read to the end: FFmpeg exits 0 even after concealing damaged
    frames, so its stderr is the only sign of trouble."""

    stream: SampleStream
    messages: list[str] = field(default_factory=list)


class DecodeError(Exception):
    def __init__(self, message: str, detail: str | None = None):
        super().__init__(message)
        self.message = message
        self.detail = detail


class DecodeCancelled(DecodeError):
    def __init__(self):
        super().__init__("Analysis cancelled")


def decode_timeout(duration_seconds: float | None) -> float:
    """Generous: FFmpeg decodes most codecs at well over 50x realtime."""
    return 30 + (duration_seconds or 600) * 0.5


def decode(
    path: Path,
    toolchain: Toolchain,
    *,
    sample_rate: int,
    channels: int,
    timeout: float,
    cancel: threading.Event | None = None,
) -> Decoded:
    """Decode the first audio stream. Chunks raise DecodeError if FFmpeg fails mid-way."""
    if not toolchain.ffmpeg:
        raise DecodeError("ffmpeg not found on PATH")
    args = [
        toolchain.ffmpeg,
        "-nostdin",
        "-hide_banner",
        "-v",
        "error",
        "-i",
        media_url(path),
        "-map",
        "0:a:0",
        # Force the layout we reshape by: a decoder may output a different channel count or
        # rate than FFprobe reported (e.g. HE-AACv2), which would silently mis-frame samples.
        "-ac",
        str(channels),
        "-ar",
        str(sample_rate),
        "-f",
        "f32le",
        "-c:a",
        "pcm_f32le",
        "-",
    ]
    messages: list[str] = []
    chunks = _chunks(args, channels, timeout, cancel, messages)
    return Decoded(SampleStream(sample_rate, channels, chunks), messages)


def _chunks(
    args: list[str],
    channels: int,
    timeout: float,
    cancel: threading.Event | None,
    messages: list[str],
) -> Iterator[np.ndarray]:
    proc = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    stderr: list[bytes] = []
    drain = threading.Thread(target=lambda: stderr.append(proc.stderr.read()), daemon=True)
    drain.start()
    timed_out = threading.Event()

    def kill_on_timeout():
        timed_out.set()
        proc.kill()

    timer = threading.Timer(timeout, kill_on_timeout)
    timer.start()
    frame_bytes = 4 * channels
    try:
        while True:
            if cancel is not None and cancel.is_set():
                raise DecodeCancelled()
            data = proc.stdout.read(CHUNK_FRAMES * frame_bytes)
            if not data:
                break
            usable = len(data) - len(data) % frame_bytes
            yield np.frombuffer(data[:usable], dtype="<f4").reshape(-1, channels)
        proc.wait()
        drain.join(timeout=5)
        if timed_out.is_set():
            raise DecodeError(f"ffmpeg timed out after {timeout:g}s")
        text = b"".join(stderr).decode("utf-8", errors="replace").strip()
        if proc.returncode != 0:
            raise DecodeError(f"ffmpeg exited with code {proc.returncode}", text[-2000:] or None)
        if text:
            messages.append(text[-2000:])
    finally:
        timer.cancel()
        if proc.poll() is None:
            proc.kill()
            proc.wait()
