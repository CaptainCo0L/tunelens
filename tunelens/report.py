"""build_report(): the one call the UI makes per file.

Runs inspect → decode → measure → assess. A stage that fails becomes a Problem
and the later stages still run on whatever evidence exists.
"""

import threading
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path

from tunelens import __version__
from tunelens.assessment import assess
from tunelens.decoding import DecodeError, decode, decode_timeout
from tunelens.inspection import inspect
from tunelens.measurement import (
    DEFAULT_SETTINGS,
    Loudness,
    MeasurementSettings,
    SignalMeasurements,
    measure,
)
from tunelens.model import AudioProperties, FileInfo, Observation, Problem, Tags
from tunelens.toolchain import Toolchain

SCHEMA_VERSION = "1.1"  # 1.1: added "loudness"


@dataclass(frozen=True)
class Report:
    schema_version: str
    tunelens_version: str
    generated_at: str
    tools: dict[str, str | None]
    file: FileInfo
    audio: AudioProperties
    tags: Tags
    signal: SignalMeasurements | None
    loudness: Loudness | None
    signal_settings: MeasurementSettings
    observations: list[Observation]
    problems: list[Problem]


def build_report(
    path: Path | str,
    toolchain: Toolchain,
    settings: MeasurementSettings = DEFAULT_SETTINGS,
    cancel: threading.Event | None = None,
) -> Report:
    path = Path(path)
    inspection = inspect(path, toolchain)
    problems = list(inspection.problems)
    signal, loudness = _measure(path, toolchain, inspection.audio, settings, cancel, problems)
    return Report(
        schema_version=SCHEMA_VERSION,
        tunelens_version=__version__,
        generated_at=datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
        tools=toolchain.versions,
        file=inspection.file,
        audio=inspection.audio,
        tags=inspection.tags,
        signal=signal,
        loudness=loudness,
        signal_settings=settings,
        observations=assess(inspection, signal, loudness),
        problems=problems,
    )


def _measure(path, toolchain, audio: AudioProperties, settings, cancel, problems):
    if not toolchain.ffmpeg:
        problems.append(Problem("toolchain", "ffmpeg not found on PATH; signal not measured"))
        return None, None
    if not (audio.channels and audio.sample_rate_hz):
        problems.append(Problem("decode", "No decodable audio stream"))
        return None, None
    try:
        decoded = decode(
            path,
            toolchain,
            sample_rate=audio.sample_rate_hz,
            channels=audio.channels,
            timeout=decode_timeout(audio.duration_seconds),
            cancel=cancel,
        )
        signal = measure(decoded.stream, settings)
    except DecodeError as e:
        problems.append(Problem("decode", e.message, e.detail))
        return None, None
    if decoded.messages:
        message = "Decoder reported errors; measurements include concealed audio"
        problems.append(Problem("decode", message, "\n".join(decoded.messages)))
    return signal, decoded.loudness
