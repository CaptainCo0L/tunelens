"""The external tools TuneLens found on this machine, and the one way to run them.

Arguments are always passed as a list (never through a shell) and every run has
a timeout after which the process is killed. See ADR 0002.
"""

import re
import shutil
import subprocess
from dataclasses import dataclass
from functools import cached_property
from pathlib import Path


@dataclass(frozen=True)
class ToolResult:
    returncode: int | None  # None when the process was killed on timeout
    stdout: bytes
    stderr: str

    @property
    def ok(self) -> bool:
        return self.returncode == 0

    def stderr_tail(self, lines: int = 8) -> str:
        return "\n".join(self.stderr.strip().splitlines()[-lines:])


def media_url(path: Path | str) -> str:
    """Pass paths to FFmpeg as file: URLs so names starting with '-' or containing ':'
    can't be read as options or protocols."""
    return "file:" + str(Path(path).resolve())


class Toolchain:
    def __init__(self, ffprobe: str | None, ffmpeg: str | None):
        self.ffprobe = ffprobe
        self.ffmpeg = ffmpeg

    @classmethod
    def detect(cls) -> "Toolchain":
        return cls(ffprobe=shutil.which("ffprobe"), ffmpeg=shutil.which("ffmpeg"))

    def run(self, executable: str, args: list[str], timeout: float) -> ToolResult:
        try:
            done = subprocess.run([executable, *args], capture_output=True, timeout=timeout)
        except subprocess.TimeoutExpired as e:
            return ToolResult(None, e.stdout or b"", f"timed out after {timeout:g}s")
        stderr = done.stderr.decode("utf-8", errors="replace")
        return ToolResult(done.returncode, done.stdout, stderr)

    @cached_property
    def versions(self) -> dict[str, str | None]:
        import mutagen

        out: dict[str, str | None] = {"mutagen": mutagen.version_string}
        for name, exe in (("ffprobe", self.ffprobe), ("ffmpeg", self.ffmpeg)):
            out[name] = None
            if exe:
                first = self.run(exe, ["-version"], timeout=10).stdout.decode(errors="replace")
                m = re.search(r"version (\S+)", first)
                out[name] = m.group(1) if m else None
        return out
