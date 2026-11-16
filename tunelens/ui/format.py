"""Display formatting. Everything returned is a rich Text, never a markup string,
because tag values and filenames are untrusted (a title like "[red]x[/" must render as-is)."""

import math

from rich.text import Text

DASH = Text("—", style="dim")


def plain(value) -> Text:
    return DASH if value is None or value == "" else Text(str(value))


def short_size(n: int | None) -> Text:
    if n is None:
        return DASH
    value = float(n)
    for unit in ("B", "KB", "MB", "GB"):
        if value < 1024 or unit == "GB":
            return Text(f"{n} B" if unit == "B" else f"{value:.1f} {unit}")
        value /= 1024
    return DASH


def human_size(n: int | None) -> Text:
    if n is None:
        return DASH
    value = float(n)
    for unit in ("B", "KB", "MB", "GB", "TB"):
        if value < 1024 or unit == "TB":
            shown = f"{n:,} B" if unit == "B" else f"{value:.1f} {unit} ({n:,} B)"
            return Text(shown)
        value /= 1024
    return DASH


def duration(seconds: float | None) -> Text:
    if seconds is None:
        return DASH
    m, s = divmod(seconds, 60)
    h, m = divmod(int(m), 60)
    return Text(f"{h}:{m:02d}:{s:05.2f}" if h else f"{m:02d}:{s:05.2f}")


def bitrate(bps: int | None) -> Text:
    return DASH if bps is None else Text(f"{bps / 1000:.0f} kb/s")


def hz(rate: int | None) -> Text:
    if rate is None:
        return DASH
    return Text(f"{rate / 1000:g} kHz")


def db(value: float | None, unit: str = "dBFS", decimals: int = 2) -> Text:
    if value is None:
        return DASH
    if math.isinf(value):
        return Text(f"−∞ {unit}")
    return Text(f"{value:.{decimals}f} {unit}")


def yes_no(value: bool | None) -> Text:
    return DASH if value is None else Text("yes" if value else "no")
