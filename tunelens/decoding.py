"""decode(): the seam between FFmpeg and measurement.

Production adapter: FFmpeg writes raw float32 PCM to a pipe, read in fixed-size chunks.
In the same pass, a second branch of the decoded audio runs through FFmpeg's ebur128
filter (EBU R128 / ITU-R BS.1770) for loudness and true peak, so each file is decoded once.
Test adapter: any SampleStream built in memory (see tests/test_measure.py).
"""

import re
import subprocess
import threading
from collections.abc import Iterator
from dataclasses import dataclass, field
from pathlib import Path

import numpy as np

from tunelens.measurement import Loudness, SampleStream
from tunelens.toolchain import Toolchain, media_url

CHUNK_FRAMES = 65_536
ABSOLUTE_GATE_LUFS = -70.0  # BS.1770: ebur128 reports this when nothing passes the gate

# With "-loglevel level+info" every line carries its level, e.g. "[flac @ 0x..] [error] ...".
# Only error and fatal lines mean the decoder had trouble; warnings (such as a guessed
# channel layout) and the meter's info-level summary do not.
_DECODER_TROUBLE = re.compile(r"\[(error|fatal)\]")
_SUMMARY = {
    "integrated": re.compile(r"^\s*I:\s+(-?inf|-?\d+(?:\.\d+)?) LUFS", re.MULTILINE),
    "range": re.compile(r"^\s*LRA:\s+(-?inf|-?\d+(?:\.\d+)?) LU\b", re.MULTILINE),
    "true_peak": re.compile(r"^\s*Peak:\s+(-?inf|-?\d+(?:\.\d+)?) dBFS", re.MULTILINE),
}


@dataclass
class Decoded:
    """The stream, plus what the decoder reported. `messages` and `loudness` are complete
    only once the stream has been read to the end. FFmpeg exits 0 even after concealing
    damaged frames, so its error log lines are the only sign of trouble."""

    stream: SampleStream
    messages: list[str] = field(default_factory=list)
    loudness: Loudness | None = None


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
        "-nostats",
        "-loglevel",
        "level+info",
        "-i",
        media_url(path),
        "-filter_complex",
        "[0:a:0]asplit=2[pcm][meter];[meter]ebur128=peak=true:framelog=quiet[metered]",
        # Output 1: PCM for measure(). Force the layout we reshape by: a decoder may output
        # a different channel count or rate than FFprobe reported (e.g. HE-AACv2).
        "-map",
        "[pcm]",
        "-ac",
        str(channels),
        "-ar",
        str(sample_rate),
        "-f",
        "f32le",
        "-c:a",
        "pcm_f32le",
        "pipe:1",
        # Output 2: the metered branch, discarded; ebur128 logs its summary at the end.
        "-map",
        "[metered]",
        "-f",
        "null",
        "-",
    ]
    decoded = Decoded(SampleStream(sample_rate, channels, iter(())))
    decoded.stream = SampleStream(
        sample_rate, channels, _chunks(args, channels, timeout, cancel, decoded)
    )
    return decoded


def _number(text: str) -> float:
    return float(text)  # float() accepts "-inf"


def _loudness(log: str) -> Loudness | None:
    found = {key: pattern.findall(log) for key, pattern in _SUMMARY.items()}
    if not all(found.values()):
        return None
    integrated = _number(found["integrated"][-1])
    return Loudness(
        integrated_lufs=None if integrated <= ABSOLUTE_GATE_LUFS else integrated,
        loudness_range_lu=_number(found["range"][-1]),
        true_peak_dbtp=_number(found["true_peak"][-1]),
    )


def _chunks(
    args: list[str],
    channels: int,
    timeout: float,
    cancel: threading.Event | None,
    decoded: Decoded,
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
        log = b"".join(stderr).decode("utf-8", errors="replace")
        trouble = "\n".join(line for line in log.splitlines() if _DECODER_TROUBLE.search(line))
        if proc.returncode != 0:
            raise DecodeError(f"ffmpeg exited with code {proc.returncode}", trouble[-2000:] or None)
        if trouble:
            decoded.messages.append(trouble[-2000:])
        decoded.loudness = _loudness(log)
    finally:
        timer.cancel()
        if proc.poll() is None:
            proc.kill()
            proc.wait()
