"""inspect(): what is in an audio file, from FFprobe (streams) and Mutagen (tags).

Never raises for a bad file: anything that can't be read becomes a Problem.
Stream properties prefer FFprobe; tags prefer Mutagen (ADR 0002).
"""

from dataclasses import replace
from pathlib import Path

from tunelens.inspection.streams import probe
from tunelens.inspection.tags import read_tags, tag_text
from tunelens.model import AudioProperties, FileInfo, Inspection, Problem, Tags
from tunelens.toolchain import Toolchain

# Which detected containers each extension may honestly hold.
_EXTENSION_CONTAINERS = {
    ".mp3": {"mp3"},
    ".flac": {"flac"},
    ".wav": {"wav"},
    ".aif": {"aiff"},
    ".aiff": {"aiff"},
    ".m4a": {"mp4"},
    ".mp4": {"mp4"},
    ".aac": {"aac"},
    ".ogg": {"ogg"},
    ".oga": {"ogg"},
    ".opus": {"ogg"},
    ".wv": {"wv"},
    ".ape": {"ape"},
}


# FFprobe's normalised tag names → TuneLens common keys.
_FFPROBE_KEYS = {
    "title": "title",
    "artist": "artist",
    "album": "album",
    "album_artist": "albumartist",
    "genre": "genre",
    "date": "date",
    "track": "tracknumber",
    "disc": "discnumber",
    "composer": "composer",
    "publisher": "organization",
    "copyright": "copyright",
}


def inspect(path: Path | str, toolchain: Toolchain) -> Inspection:
    path = Path(path)
    try:
        size = path.stat().st_size
    except OSError as e:
        return Inspection(
            FileInfo(str(path), path.name, None),
            AudioProperties(),
            Tags(artwork=None, read=False),
            [Problem("inspect", "File cannot be read", str(e))],
        )

    probed = probe(path, toolchain, size)
    audio, problems = probed.audio, probed.problems
    common, raw, bitrate_mode, tag_problems = read_tags(path, audio.container)
    problems += tag_problems
    # Tags prefer Mutagen; FFprobe fills only the common keys Mutagen lacks, because it
    # reads tag forms Mutagen doesn't (e.g. RIFF INFO in WAV). Raw keys say where they came from.
    fallback = {
        ours: tag_text(probed.tags[theirs])
        for theirs, ours in _FFPROBE_KEYS.items()
        if probed.tags.get(theirs) and ours not in common
    }
    common = common | fallback
    if raw:
        reverse = {ours: theirs for theirs, ours in _FFPROBE_KEYS.items()}
        raw = raw | {f"ffprobe:{reverse[k]}": [v] for k, v in fallback.items()}
    else:
        raw = {f"ffprobe:{k}": [tag_text(v)] for k, v in probed.tags.items()}
    if bitrate_mode and audio.bitrate_mode is None:
        audio = replace(audio, bitrate_mode=bitrate_mode)

    allowed = _EXTENSION_CONTAINERS.get(path.suffix.lower())
    mismatch = (
        None if allowed is None or audio.container is None else audio.container not in allowed
    )
    return Inspection(
        FileInfo(str(path), path.name, size, mismatch),
        audio,
        Tags(common, raw, probed.artwork, read=not tag_problems or probed.artwork is not None),
        problems,
    )
