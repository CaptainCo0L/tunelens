"""Fill the detail tabs from a Report. Renders only; computes nothing."""

from collections import Counter

from rich.text import Text
from textual.widgets import DataTable, Static

from tunelens.export import RMS_REFERENCE
from tunelens.report import Report
from tunelens.ui import format as f

COMMON_LABELS = {
    "title": "Title",
    "artist": "Artist",
    "album": "Album",
    "albumartist": "Album artist",
    "genre": "Genre",
    "date": "Date",
    "tracknumber": "Track",
    "discnumber": "Disc",
    "composer": "Composer",
    "conductor": "Conductor",
    "organization": "Label",
    "copyright": "Copyright",
}
SEVERITY_STYLE = {"warning": "bold yellow", "info": "cyan", None: "dim"}


def fill(table: DataTable, rows: list[tuple[str, Text]]) -> None:
    table.clear()
    for label, value in rows:
        table.add_row(Text(label, style="bold"), value)


def overview_rows(r: Report) -> list[tuple[str, Text]]:
    a, file = r.audio, r.file
    mismatch = None if file.extension_mismatch is None else not file.extension_mismatch
    return [
        ("File", f.plain(file.name)),
        ("Path", f.plain(file.path)),
        ("Size", f.human_size(file.size_bytes)),
        ("Container", f.plain(a.container)),
        ("Extension matches", f.yes_no(mismatch)),
        ("Codec", f.plain(a.codec)),
        ("Codec profile", f.plain(a.codec_profile)),
        ("Lossless codec", f.yes_no(a.lossless)),
        ("Duration", f.duration(a.duration_seconds)),
        ("Stream bitrate", f.bitrate(a.stream_bitrate_bps)),
        ("Container bitrate", f.bitrate(a.container_bitrate_bps)),
        ("Bitrate mode", f.plain(a.bitrate_mode)),
        ("Sample rate", f.hz(a.sample_rate_hz)),
        ("Bit depth", f.plain(f"{a.bit_depth}-bit" if a.bit_depth else None)),
        ("Sample format", f.plain(a.sample_format)),
        ("Channels", f.plain(a.channels)),
        ("Channel layout", f.plain(a.channel_layout)),
        ("Encoder", f.plain(a.encoder)),
        ("Audio streams", f.plain(a.audio_stream_count)),
    ]


def tag_rows(r: Report) -> list[tuple[str, Text]]:
    rows = [(label, f.plain(r.tags.common.get(key))) for key, label in COMMON_LABELS.items()]
    if r.tags.artwork is None:
        rows.append(("Artwork", Text("unknown (ffprobe could not read the file)", style="dim")))
        return rows
    if not r.tags.artwork:
        rows.append(("Artwork", Text("none embedded", style="dim")))
    for n, art in enumerate(r.tags.artwork, 1):
        dims = f"{art.width}×{art.height}" if art.width and art.height else "unknown size"
        rows.append(
            (f"Artwork {n}", Text(f"{art.type or 'unknown type'} · {art.mime or '?'} · {dims}"))
        )
    return rows


def signal_rows(r: Report) -> list[tuple[str, Text]]:
    s = r.signal
    if s is None:
        return [("Signal", Text("not measured — see Observations for the problem", style="dim"))]
    pct = 100 * s.full_scale_samples / max(s.decoded_frames * (r.audio.channels or 1), 1)
    return [
        ("Sample peak", f.db(s.sample_peak_dbfs)),
        ("RMS level", f.db(s.rms_dbfs)),
        ("Crest factor", f.db(s.crest_factor_db, "dB")),
        ("Full-scale samples", Text(f"{s.full_scale_samples:,}  ({pct:.4f}%)")),
        ("Longest full-scale run", Text(f"{s.longest_full_scale_run:,} samples")),
        ("Full-scale threshold", f.db(r.signal_settings.full_scale_threshold_dbfs)),
        ("Decoded frames", Text(f"{s.decoded_frames:,}")),
        ("Analysis sample rate", f.hz(s.analysis_sample_rate_hz)),
        ("RMS reference", Text(RMS_REFERENCE, style="dim")),
        ("DC offset", Text(" / ".join(f"{v:+.5f}" for v in s.dc_offset) or "—")),
        ("Channel balance (L−R)", f.db(s.channel_balance_db, "dB")),
        (
            "Stereo correlation",
            f.plain(None if s.stereo_correlation is None else f"{s.stereo_correlation:.3f}"),
        ),
        ("Leading silence", Text(f"{s.leading_silence_s:.2f} s")),
        ("Trailing silence", Text(f"{s.trailing_silence_s:.2f} s")),
        ("Longest inner silence", Text(f"{s.longest_inner_silence_s:.2f} s")),
        (
            "Spectral cutoff",
            Text("none below Nyquist", style="dim")
            if s.spectral_cutoff_hz is None
            else Text(f"{s.spectral_cutoff_hz / 1000:.1f} kHz (estimate)"),
        ),
        *loudness_rows(r),
        *spectrum_rows(r),
    ]


SPECTRUM_FLOOR_DB = -90.0
SPECTRUM_WIDTH = 40


def _band_label(hz: float) -> str:
    return f"{hz / 1000:.3g} kHz" if hz >= 1000 else f"{hz:.3g} Hz"


def spectrum_rows(r: Report) -> list[tuple[str, Text]]:
    """Third-octave band levels as bars, floor -90 dBFS."""
    bands = r.signal.spectrum_bands if r.signal else []
    if not bands:
        return [("Spectrum", Text("too short to measure", style="dim"))]
    rows = []
    for n, (hz, level) in enumerate(bands):
        fill = 0.0 if level == float("-inf") else max(0.0, 1 - level / SPECTRUM_FLOOR_DB)
        bar = "█" * round(fill * SPECTRUM_WIDTH)
        value = Text(bar, style="cyan")
        value.append(f" {level:.1f} dB" if level != float("-inf") else " −∞", style="dim")
        rows.append((("Spectrum  " if n == 0 else "") + _band_label(hz), value))
    return rows


def loudness_rows(r: Report) -> list[tuple[str, Text]]:
    loud = r.loudness
    if loud is None:
        return [("Loudness", Text("not measured", style="dim"))]
    integrated = (
        Text("below the −70 LUFS gate", style="dim")
        if loud.integrated_lufs is None
        else f.db(loud.integrated_lufs, "LUFS", 1)
    )
    return [
        ("Integrated loudness", integrated),
        ("Loudness range", f.db(loud.loudness_range_lu, "LU", 1)),
        ("True peak", f.db(loud.true_peak_dbtp, "dBTP", 1)),
        ("Loudness standard", Text("EBU R128 / ITU-R BS.1770 (FFmpeg ebur128)", style="dim")),
    ]


def raw_rows(r: Report) -> list[tuple[str, Text]]:
    return [(key, Text(value)) for key, values in r.tags.raw.items() for value in values]


def observations_text(r: Report) -> Text:
    out = Text()
    if not r.observations:
        out.append("No observations.\n", style="dim")
    for o in r.observations:
        out.append(
            f" {(o.severity or 'note').upper()} ", style=f"reverse {SEVERITY_STYLE[o.severity]}"
        )
        out.append(f" {o.rule}\n", style="bold")
        out.append(f"  {o.why_it_matters}\n")
        observed = ", ".join(f"{k}={v}" for k, v in o.observed.items())
        out.append(f"  Observed: {observed}\n", style="dim")
        for lim in o.limitations:
            out.append(f"  Limitation: {lim}\n", style="italic dim")
        out.append("\n")
    if r.problems:
        out.append("Problems\n", style="bold red")
        for p in r.problems:
            out.append(f"  [{p.stage}] ", style="red")
            out.append(f"{p.message}\n")
            if p.detail:
                out.append(f"    {p.detail.splitlines()[-1]}\n", style="dim")
    return out


def audit_text(total: int, reports: list[Report]) -> Text:
    out = Text()
    out.append(f"Files: {total:,}   Analyzed: {len(reports):,}   ", style="bold")
    with_problems = sum(1 for r in reports if r.problems)
    out.append(
        f"With problems: {with_problems:,}\n\n", style="bold red" if with_problems else "bold"
    )

    def section(title: str, counter: Counter) -> None:
        out.append(f"{title}\n", style="bold underline")
        if not counter:
            out.append("  —\n", style="dim")
        for value, n in counter.most_common():
            out.append(f"  {n:>6,}  ")
            out.append(f"{value}\n")
        out.append("\n")

    section("Codecs", Counter(r.audio.codec or "unknown" for r in reports))
    section(
        "Sample rates",
        Counter(
            f"{r.audio.sample_rate_hz / 1000:g} kHz" if r.audio.sample_rate_hz else "unknown"
            for r in reports
        ),
    )
    section("Observations by rule", Counter(o.rule for r in reports for o in r.observations))
    return out


def show(report: Report, panes: dict[str, DataTable | Static]) -> None:
    fill(panes["overview"], overview_rows(report))
    fill(panes["tags"], tag_rows(report))
    fill(panes["signal"], signal_rows(report))
    fill(panes["raw"], raw_rows(report))
    panes["observations"].update(observations_text(report))
