"""assess(): turn measurements into observations using named, documented rules.

Pure: no I/O. Observations, never a score (ADR 0001).
"""

from collections.abc import Callable, Sequence

from tunelens.measurement import SignalMeasurements
from tunelens.model import Inspection, Observation

Rule = Callable[[Inspection, SignalMeasurements | None], Observation | None]

# Bitrates below these (bits/s) are low for the codec. Rough community norms, not standards.
LOW_BITRATE_BPS = {"mp3": 192_000, "aac": 128_000, "vorbis": 128_000, "opus": 96_000}


def lossy_low_bitrate(i: Inspection, _signal) -> Observation | None:
    a = i.audio
    threshold = LOW_BITRATE_BPS.get(a.codec or "")
    bitrate = a.stream_bitrate_bps or a.container_bitrate_bps
    if a.lossless is not False or threshold is None or bitrate is None or bitrate >= threshold:
        return None
    return Observation(
        rule="lossy.low_bitrate",
        observed={"codec": a.codec, "bitrate_bps": bitrate, "threshold_bps": threshold},
        why_it_matters="Lossy codecs discard more audible detail at lower bitrates.",
        limitations=[
            "Audibility depends on encoder, material and listener.",
            "Modern encoders can be transparent below this threshold.",
        ],
        severity="info",
    )


def stream_low_sample_rate(i: Inspection, _signal) -> Observation | None:
    rate = i.audio.sample_rate_hz
    if rate is None or rate >= 44_100:
        return None
    return Observation(
        rule="stream.low_sample_rate",
        observed={"sample_rate_hz": rate},
        why_it_matters="Below 44.1 kHz the stream cannot carry the full audible range (Nyquist).",
        limitations=[
            "Speech, archival and some lo-fi material are legitimately recorded this way."
        ],
        severity="info",
    )


def lossless_high_resolution(i: Inspection, _signal) -> Observation | None:
    a = i.audio
    if a.lossless is not True:
        return None
    hi_rate = a.sample_rate_hz is not None and a.sample_rate_hz > 48_000
    hi_depth = a.bit_depth is not None and a.bit_depth > 16
    if not (hi_rate or hi_depth):
        return None
    return Observation(
        rule="lossless.high_resolution",
        observed={"sample_rate_hz": a.sample_rate_hz, "bit_depth": a.bit_depth},
        why_it_matters="High-resolution parameters are often marketed as higher quality.",
        limitations=[
            "Encoding parameters do not establish the resolution of the source recording.",
            "The file may be upsampled or padded from a lower-resolution source.",
        ],
        severity="info",
    )


def lossy_high_sample_rate(i: Inspection, _signal) -> Observation | None:
    a = i.audio
    if a.lossless is not False or a.sample_rate_hz is None or a.sample_rate_hz <= 48_000:
        return None
    return Observation(
        rule="lossy.high_sample_rate",
        observed={"codec": a.codec, "sample_rate_hz": a.sample_rate_hz},
        why_it_matters="A lossy encoding at a high sample rate spends bits above hearing.",
        limitations=["Unusual rather than wrong; it does not by itself indicate a problem."],
        severity="info",
    )


def file_extension_mismatch(i: Inspection, _signal) -> Observation | None:
    if i.file.extension_mismatch is not True:
        return None
    return Observation(
        rule="file.extension_mismatch",
        observed={"name": i.file.name, "detected_container": i.audio.container},
        why_it_matters="The extension claims a different format than the file contains.",
        limitations=["Says nothing about the audio quality, only that the label is wrong."],
        severity="warning",
    )


MISSING_TAG_KEYS = ("title", "artist", "album")


def tags_missing_common(i: Inspection, _signal) -> Observation | None:
    if not i.tags.read:
        return None  # unknown, not missing
    missing = [k for k in MISSING_TAG_KEYS if not i.tags.common.get(k)]
    if not missing:
        return None
    return Observation(
        rule="tags.missing_common",
        observed={"missing": missing},
        why_it_matters="Players and libraries sort and display by these tags.",
        limitations=["Some players fall back to folder and file names."],
        severity="info",
    )


def tags_no_artwork(i: Inspection, _signal) -> Observation | None:
    if i.tags.artwork is None or i.tags.artwork:  # None: unknown, not missing
        return None
    return Observation(
        rule="tags.no_artwork",
        observed={"artwork_count": 0},
        why_it_matters="Players show no cover for this file.",
        limitations=["Artwork may live in a folder image (cover.jpg) instead."],
        severity="info",
    )


FULL_SCALE_RUN_SAMPLES = 4


def signal_full_scale_runs(_i: Inspection, signal: SignalMeasurements | None):
    if signal is None or signal.longest_full_scale_run < FULL_SCALE_RUN_SAMPLES:
        return None
    return Observation(
        rule="signal.full_scale_runs",
        observed={
            "longest_full_scale_run": signal.longest_full_scale_run,
            "full_scale_samples": signal.full_scale_samples,
            "threshold_run": FULL_SCALE_RUN_SAMPLES,
        },
        why_it_matters="Consecutive samples pinned at full scale are the signature of clipping.",
        limitations=[
            "Some masters are deliberately limited to full scale.",
            "Sample-domain only: inter-sample overs are not detected (see true peak).",
        ],
        severity="warning",
    )


DEFAULT_RULES: tuple[Rule, ...] = (
    lossy_low_bitrate,
    stream_low_sample_rate,
    lossless_high_resolution,
    lossy_high_sample_rate,
    file_extension_mismatch,
    tags_missing_common,
    tags_no_artwork,
    signal_full_scale_runs,
)


def assess(
    inspection: Inspection,
    signal: SignalMeasurements | None,
    rules: Sequence[Rule] = DEFAULT_RULES,
) -> list[Observation]:
    return [o for rule in rules if (o := rule(inspection, signal)) is not None]
