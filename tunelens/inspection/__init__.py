"""inspect(): what is in an audio file, from FFprobe (streams) and Mutagen (tags).

Never raises for a bad file: anything that can't be read becomes a Problem.
Stream properties prefer FFprobe; tags prefer Mutagen (ADR 0002).
"""

from dataclasses import replace
from pathlib import Path

from tunelens.inspection.streams import probe
from tunelens.inspection.tags import read_tags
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


def inspect(path: Path | str, toolchain: Toolchain) -> Inspection:
    path = Path(path)
    try:
        size = path.stat().st_size
    except OSError as e:
        return Inspection(
            FileInfo(str(path), path.name, None),
            AudioProperties(),
            Tags(),
            [Problem("inspect", "File cannot be read", str(e))],
        )

    audio, artwork, problems = probe(path, toolchain, size)
    common, raw, bitrate_mode, tag_problems = read_tags(path, audio.container)
    problems += tag_problems
    if bitrate_mode and audio.bitrate_mode is None:
        audio = replace(audio, bitrate_mode=bitrate_mode)

    allowed = _EXTENSION_CONTAINERS.get(path.suffix.lower())
    mismatch = (
        None if allowed is None or audio.container is None else audio.container not in allowed
    )
    return Inspection(
        FileInfo(str(path), path.name, size, mismatch),
        audio,
        Tags(common, raw, artwork),
        problems,
    )
