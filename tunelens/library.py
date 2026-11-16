"""scan(): find audio files in a library. Reads no audio content."""

import os
from collections.abc import Iterator
from pathlib import Path

AUDIO_EXTENSIONS = frozenset(
    {
        ".mp3",
        ".flac",
        ".wav",
        ".aif",
        ".aiff",
        ".m4a",
        ".mp4",
        ".aac",
        ".ogg",
        ".oga",
        ".opus",
        ".wv",
        ".ape",
    }
)


def scan(root: Path | str) -> Iterator[Path]:
    """Lazily yield audio files under root, sorted per directory. Unreadable
    directories are skipped; symlinked directories are not followed (no loops)."""
    root = Path(root)
    if root.is_file():
        if root.suffix.lower() in AUDIO_EXTENSIONS:
            yield root
        return
    for dirpath, dirnames, filenames in os.walk(root, onerror=lambda _e: None):
        dirnames.sort(key=str.lower)
        for name in sorted(filenames, key=str.lower):
            if Path(name).suffix.lower() in AUDIO_EXTENSIONS:
                yield Path(dirpath) / name
