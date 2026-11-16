"""Mutagen: common tags, every raw tag frame, and MP3 bitrate mode."""

from pathlib import Path

import mutagen
from mutagen.aac import AAC
from mutagen.aiff import AIFF
from mutagen.apev2 import APETextValue, APEv2
from mutagen.flac import FLAC
from mutagen.id3 import ID3
from mutagen.monkeysaudio import MonkeysAudio
from mutagen.mp3 import MP3, BitrateMode
from mutagen.mp4 import MP4, MP4Tags
from mutagen.oggflac import OggFLAC
from mutagen.oggopus import OggOpus
from mutagen.oggvorbis import OggVorbis
from mutagen.wave import WAVE
from mutagen.wavpack import WavPack

from tunelens.model import Problem

MAX_TAG_CHARS = 10_000  # bound memory on malformed or hostile tags

# Common tag → where each tag family stores it. Vorbis comments and APEv2 use the
# common key itself (case-insensitively). Mutagen's "easy" views are not used: they
# exist for ID3 only in MP3 files, so ID3 inside AIFF and WAV came back empty.
ID3_FRAMES = {
    "title": "TIT2",
    "artist": "TPE1",
    "album": "TALB",
    "albumartist": "TPE2",
    "genre": "TCON",
    "date": "TDRC",
    "tracknumber": "TRCK",
    "discnumber": "TPOS",
    "composer": "TCOM",
    "conductor": "TPE3",
    "organization": "TPUB",
    "copyright": "TCOP",
}
MP4_ATOMS = {
    "title": "©nam",
    "artist": "©ART",
    "album": "©alb",
    "albumartist": "aART",
    "genre": "©gen",
    "date": "©day",
    "tracknumber": "trkn",
    "discnumber": "disk",
    "composer": "©wrt",
    "copyright": "cprt",
}
APEV2_KEYS = {
    "title": "Title",
    "artist": "Artist",
    "album": "Album",
    "albumartist": "Album Artist",
    "genre": "Genre",
    "date": "Year",
    "tracknumber": "Track",
    "discnumber": "Disc",
    "composer": "Composer",
    "conductor": "Conductor",
    "organization": "Publisher",
    "copyright": "Copyright",
}
COMMON_KEYS = tuple(ID3_FRAMES)

# Mutagen.File() scores candidate parsers partly by extension, so an MP3 named .flac
# is handed to the FLAC parser and fails. When FFprobe has detected the container,
# offer Mutagen only the parsers for it.
_PARSERS: dict[str, list] = {
    "mp3": [MP3],
    "flac": [FLAC],
    "mp4": [MP4],
    "ogg": [OggVorbis, OggOpus, OggFLAC],
    "wav": [WAVE],
    "aiff": [AIFF],
    "aac": [AAC],
    "wv": [WavPack],
    "ape": [MonkeysAudio],
}


def tag_text(value) -> str:
    if isinstance(value, bytes):
        return f"<binary, {len(value)} bytes>"
    if isinstance(value, tuple) and len(value) == 2:  # MP4 track/disc: (number, total)
        number, total = value
        return f"{number}/{total}" if total else str(number)
    return str(value)[:MAX_TAG_CHARS]


def _values(value) -> list:
    if hasattr(value, "data"):  # ID3 APIC and other binary frames
        return [value.data]
    if hasattr(value, "text"):  # ID3 text frames
        return list(value.text)
    if isinstance(value, APETextValue):  # APEv2 multi-values are NUL-separated inside
        return list(value)
    if isinstance(value, list):
        return value
    return [value]


def _raw(tags) -> dict[str, list[str]]:
    # .keys() is required: Mutagen's VComment is a list of (key, value) pairs.
    return {str(key): [tag_text(v) for v in _values(tags[key])] for key in tags.keys()}  # noqa: SIM118


def _common(tags) -> dict[str, str]:
    if isinstance(tags, ID3):
        lookup = {key: tags.get(frame) for key, frame in ID3_FRAMES.items()}
    elif isinstance(tags, MP4Tags):
        lookup = {key: tags.get(atom) for key, atom in MP4_ATOMS.items()}
    elif isinstance(tags, APEv2):  # case-insensitive keys, but its own names
        lookup = {key: tags.get(name) for key, name in APEV2_KEYS.items()}
    else:  # Vorbis comments: keyed by the common name, case-insensitive
        lookup = {key: tags.get(key) for key in COMMON_KEYS}
    common = {}
    for key, value in lookup.items():
        texts = [tag_text(v) for v in _values(value)] if value is not None else []
        if any(texts):
            common[key] = "; ".join(t for t in texts if t)
    return common


def _bitrate_mode(info) -> str | None:
    # Mutagen's BitrateMode is its own int-based enum without .name; compare to constants.
    mode = getattr(info, "bitrate_mode", None)
    names = {BitrateMode.CBR: "CBR", BitrateMode.VBR: "VBR", BitrateMode.ABR: "ABR"}
    return names.get(mode)


def read_tags(
    path: Path, container: str | None
) -> tuple[dict[str, str], dict[str, list[str]], str | None, list[Problem]]:
    """Returns (common tags, raw tags, bitrate mode, problems)."""
    try:
        parsed = mutagen.File(path, options=_PARSERS.get(container or ""))
    except Exception as e:  # Mutagen raises many types for malformed files
        problem = Problem("inspect", "Tags could not be parsed", f"{type(e).__name__}: {e}")
        return {}, {}, None, [problem]
    if parsed is None:
        return {}, {}, None, [Problem("inspect", "Tag format not recognised")]
    if not parsed.tags:
        return {}, {}, _bitrate_mode(parsed.info), []
    return _common(parsed.tags), _raw(parsed.tags), _bitrate_mode(parsed.info), []
