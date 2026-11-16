"""Mutagen: common tags, every raw tag frame, and MP3 bitrate mode."""

from pathlib import Path

import mutagen
from mutagen.aac import AAC
from mutagen.aiff import AIFF
from mutagen.easymp4 import EasyMP4
from mutagen.flac import FLAC
from mutagen.monkeysaudio import MonkeysAudio
from mutagen.mp3 import MP3, BitrateMode, EasyMP3
from mutagen.mp4 import MP4
from mutagen.oggflac import OggFLAC
from mutagen.oggopus import OggOpus
from mutagen.oggvorbis import OggVorbis
from mutagen.wave import WAVE
from mutagen.wavpack import WavPack

from tunelens.model import Problem

# Normalised ("easy") keys that TuneLens shows as common tags.
COMMON_KEYS = (
    "title",
    "artist",
    "album",
    "albumartist",
    "genre",
    "date",
    "tracknumber",
    "discnumber",
    "composer",
    "conductor",
    "organization",
    "copyright",
)
MAX_TAG_CHARS = 10_000  # bound memory on malformed or hostile tags


def _text(value) -> str:
    if isinstance(value, bytes):
        return f"<binary, {len(value)} bytes>"
    return str(value)[:MAX_TAG_CHARS]


def _raw(tags) -> dict[str, list[str]]:
    out: dict[str, list[str]] = {}
    # .keys() is required: Mutagen's VComment is a list of (key, value) pairs.
    for key in tags.keys():  # noqa: SIM118
        value = tags[key]
        if hasattr(value, "data"):  # ID3 APIC and other binary frames
            values = [value.data]
        elif hasattr(value, "text"):  # ID3 text frames
            values = list(value.text)
        elif isinstance(value, list):
            values = value
        else:
            values = [value]
        out[str(key)] = [_text(v) for v in values]
    return out


# Mutagen.File() scores candidate parsers partly by extension, so an MP3 named .flac
# is handed to the FLAC parser and fails. When FFprobe has detected the container,
# offer Mutagen only the parsers for it: (full parsers, easy parsers).
_PARSERS: dict[str, tuple[list, list]] = {
    "mp3": ([MP3], [EasyMP3]),
    "flac": ([FLAC], [FLAC]),
    "mp4": ([MP4], [EasyMP4]),
    "ogg": ([OggVorbis, OggOpus, OggFLAC], [OggVorbis, OggOpus, OggFLAC]),
    "wav": ([WAVE], [WAVE]),
    "aiff": ([AIFF], [AIFF]),
    "aac": ([AAC], [AAC]),
    "wv": ([WavPack], [WavPack]),
    "ape": ([MonkeysAudio], [MonkeysAudio]),
}


def _bitrate_mode(info) -> str | None:
    # Mutagen's BitrateMode is its own int-based enum without .name; compare to constants.
    mode = getattr(info, "bitrate_mode", None)
    names = {BitrateMode.CBR: "CBR", BitrateMode.VBR: "VBR", BitrateMode.ABR: "ABR"}
    return names.get(mode)


def read_tags(
    path: Path, container: str | None
) -> tuple[dict[str, str], dict[str, list[str]], str | None, list[Problem]]:
    """Returns (common tags, raw tags, bitrate mode, problems)."""
    full_parsers, easy_parsers = _PARSERS.get(container or "", (None, None))
    try:
        full = mutagen.File(path, options=full_parsers)
        easy = mutagen.File(path, options=easy_parsers, easy=easy_parsers is None)
    except Exception as e:  # Mutagen raises many types for malformed files
        return (
            {},
            {},
            None,
            [Problem("inspect", "Tags could not be parsed", f"{type(e).__name__}: {e}")],
        )
    if full is None:
        return {}, {}, None, [Problem("inspect", "Tag format not recognised")]

    raw = _raw(full.tags) if full.tags else {}
    common: dict[str, str] = {}
    if easy is not None and easy.tags:
        for key in COMMON_KEYS:
            values = easy.tags.get(key)
            if values:
                common[key] = "; ".join(_text(v) for v in values)
    return common, raw, _bitrate_mode(full.info), []
