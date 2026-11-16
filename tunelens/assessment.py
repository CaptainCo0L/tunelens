"""assess(): turn measurements into observations using named, documented rules.

Pure: no I/O. Observations, never a score (ADR 0001).
"""

from collections.abc import Callable, Sequence

from tunelens.measurement import Loudness, SignalMeasurements
from tunelens.model import Inspection, Observation

Rule = Callable[[Inspection, SignalMeasurements | None, Loudness | None], Observation | None]

# Bitrates below these (bits/s) are low for the codec. Rough community norms, not standards.
LOW_BITRATE_BPS = {"mp3": 192_000, "aac": 128_000, "vorbis": 128_000, "opus": 96_000}


def lossy_low_bitrate(i: Inspection, _signal, _loudness=None) -> Observation | None:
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


def stream_low_sample_rate(i: Inspection, _signal, _loudness=None) -> Observation | None:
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


def lossless_high_resolution(i: Inspection, _signal, _loudness=None) -> Observation | None:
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


def lossy_high_sample_rate(i: Inspection, _signal, _loudness=None) -> Observation | None:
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


def file_extension_mismatch(i: Inspection, _signal, _loudness=None) -> Observation | None:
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


def tags_missing_common(i: Inspection, _signal, _loudness=None) -> Observation | None:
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


def tags_no_artwork(i: Inspection, _signal, _loudness=None) -> Observation | None:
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


def signal_full_scale_runs(_i: Inspection, signal: SignalMeasurements | None, _loudness=None):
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


LENGTH_TOLERANCE_S = 0.25  # well above MP3/AAC encoder delay and padding (~0.03 s)


def file_decoded_length_mismatch(i: Inspection, signal: SignalMeasurements | None, _loudness=None):
    declared = i.audio.duration_seconds
    if signal is None or not declared or not signal.analysis_sample_rate_hz:
        return None
    decoded = signal.decoded_frames / signal.analysis_sample_rate_hz
    if abs(decoded - declared) <= max(LENGTH_TOLERANCE_S, 0.01 * declared):
        return None
    return Observation(
        rule="file.decoded_length_mismatch",
        observed={
            "declared_seconds": round(declared, 3),
            "decoded_seconds": round(decoded, 3),
        },
        why_it_matters=(
            "The file decodes to a different length than its header declares: "
            "typically an interrupted download or copy, or a damaged file."
        ),
        limitations=[
            "Some VBR files without a length header declare an estimated duration.",
        ],
        severity="warning",
    )


def signal_true_peak_over(_i, _signal, loudness: Loudness | None) -> Observation | None:
    if loudness is None or loudness.true_peak_dbtp <= 0.0:
        return None
    return Observation(
        rule="signal.true_peak_over",
        observed={"true_peak_dbtp": loudness.true_peak_dbtp},
        why_it_matters=(
            "The reconstructed waveform exceeds full scale between samples, so it can clip "
            "in a DAC or when re-encoded to a lossy format."
        ),
        limitations=[
            "Whether it is audible depends on the playback chain.",
            "Measured to 0.1 dB by FFmpeg's ebur128 (4x oversampling).",
        ],
        severity="warning",
    )


def signal_silent(_i, signal: SignalMeasurements | None, _loudness=None):
    if signal is None or not signal.decoded_frames or not signal.analysis_sample_rate_hz:
        return None
    duration = signal.decoded_frames / signal.analysis_sample_rate_hz
    if signal.leading_silence_s < duration:
        return None
    return Observation(
        rule="signal.silent",
        observed={"silent_seconds": round(duration, 3)},
        why_it_matters="The whole file is below the silence threshold: no audible content.",
        limitations=["Threshold -60 dBFS: extremely quiet recordings would also be flagged."],
        severity="warning",
    )


def signal_spectral_cutoff(i: Inspection, signal: SignalMeasurements | None, _loudness=None):
    # Lossy encoders low-pass by design, so a cutoff is only notable in a lossless file.
    if i.audio.lossless is not True or signal is None or signal.spectral_cutoff_hz is None:
        return None
    return Observation(
        rule="signal.spectral_cutoff",
        observed={
            "cutoff_hz": round(signal.spectral_cutoff_hz),
            "nyquist_hz": signal.analysis_sample_rate_hz // 2,
        },
        why_it_matters=(
            "Content stops well below the format's limit, as it would if this lossless file "
            "had been made from a lossy source."
        ),
        limitations=[
            "Mastering, recording equipment, the source material and processing all cause "
            "cutoffs too.",
            "A lossy-to-lossless transcode cannot be proven from the final file alone.",
            "Estimated from the whole-file average spectrum; unreliable for quiet or sparse music.",
        ],
        severity="info",  # never higher: see spec 5.5 and ADR 0001
    )


DC_OFFSET_LIMIT = 0.01  # -40 dBFS
MONO_CORRELATION = 0.999
MONO_BALANCE_DB = 0.1


def signal_dc_offset(_i, signal: SignalMeasurements | None, _loudness=None):
    if signal is None or not signal.dc_offset:
        return None
    worst = max(signal.dc_offset, key=abs)
    if abs(worst) <= DC_OFFSET_LIMIT:
        return None
    return Observation(
        rule="signal.dc_offset",
        observed={"dc_offset": [round(v, 5) for v in signal.dc_offset]},
        why_it_matters="A DC offset wastes headroom and can cause clicks at edits and track joins.",
        limitations=["A whole-file average; a short offset in one passage is diluted."],
        severity="info",
    )


def signal_negative_correlation(_i, signal: SignalMeasurements | None, _loudness=None):
    if signal is None or signal.stereo_correlation is None or signal.stereo_correlation >= 0:
        return None
    return Observation(
        rule="signal.negative_correlation",
        observed={"stereo_correlation": round(signal.stereo_correlation, 3)},
        why_it_matters=(
            "Left and right are mostly out of phase: one channel may have inverted polarity, "
            "and the mono sum will lose content."
        ),
        limitations=["Some wide stereo effects are negative on purpose; whole-file average only."],
        severity="info",
    )


def signal_mono_as_stereo(_i, signal: SignalMeasurements | None, _loudness=None):
    if signal is None or signal.stereo_correlation is None or signal.channel_balance_db is None:
        return None
    if signal.stereo_correlation < MONO_CORRELATION:
        return None
    if abs(signal.channel_balance_db) > MONO_BALANCE_DB:
        return None
    return Observation(
        rule="signal.mono_as_stereo",
        observed={
            "stereo_correlation": round(signal.stereo_correlation, 5),
            "channel_balance_db": round(signal.channel_balance_db, 3),
        },
        why_it_matters="Both channels carry the same audio: a mono recording stored as stereo.",
        limitations=["Not a defect for mono-era recordings; it only costs storage."],
        severity="info",
    )


DEFAULT_RULES: tuple[Rule, ...] = (
    file_decoded_length_mismatch,
    lossy_low_bitrate,
    stream_low_sample_rate,
    lossless_high_resolution,
    lossy_high_sample_rate,
    file_extension_mismatch,
    tags_missing_common,
    tags_no_artwork,
    signal_full_scale_runs,
    signal_true_peak_over,
    signal_silent,
    signal_spectral_cutoff,
    signal_dc_offset,
    signal_negative_correlation,
    signal_mono_as_stereo,
)


def assess(
    inspection: Inspection,
    signal: SignalMeasurements | None,
    loudness: Loudness | None = None,
    rules: Sequence[Rule] = DEFAULT_RULES,
) -> list[Observation]:
    return [o for rule in rules if (o := rule(inspection, signal, loudness)) is not None]
