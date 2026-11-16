"""Typed records shared across modules. Unknown values are None, never guessed."""

from dataclasses import dataclass, field
from typing import Literal

Stage = Literal["scan", "inspect", "decode", "measure", "assess", "toolchain"]


@dataclass(frozen=True)
class Problem:
    """TuneLens could not obtain some information. About the looking, not the audio."""

    stage: Stage
    message: str
    detail: str | None = None


@dataclass(frozen=True)
class FileInfo:
    path: str
    name: str
    size_bytes: int | None
    extension_mismatch: bool | None = None


@dataclass(frozen=True)
class AudioProperties:
    container: str | None = None
    codec: str | None = None
    codec_profile: str | None = None
    lossless: bool | None = None
    duration_seconds: float | None = None
    stream_bitrate_bps: int | None = None
    container_bitrate_bps: int | None = None
    bitrate_mode: str | None = None
    sample_rate_hz: int | None = None
    bit_depth: int | None = None
    sample_format: str | None = None
    channels: int | None = None
    channel_layout: str | None = None
    encoder: str | None = None
    audio_stream_count: int = 0


@dataclass(frozen=True)
class Artwork:
    type: str | None
    mime: str | None
    width: int | None
    height: int | None


@dataclass(frozen=True)
class Tags:
    common: dict[str, str] = field(default_factory=dict)
    raw: dict[str, list[str]] = field(default_factory=dict)
    artwork: list[Artwork] | None = field(default_factory=list)  # None: couldn't look
    read: bool = True  # False when no tool could read the tags; absence is then unknown


@dataclass(frozen=True)
class Inspection:
    file: FileInfo
    audio: AudioProperties
    tags: Tags
    problems: list[Problem]


Severity = Literal["info", "warning"]


@dataclass(frozen=True)
class Observation:
    """A rule's statement about a file: evidence, why it matters, what it can't establish."""

    rule: str
    observed: dict
    why_it_matters: str
    limitations: list[str]
    severity: Severity | None = None
