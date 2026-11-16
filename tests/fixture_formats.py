"""One table per generated target format: how it's encoded and what it must contain.

Expected values are what the encoder is asked to produce, not what TuneLens reports.
"""

from dataclasses import dataclass


@dataclass(frozen=True)
class Format:
    encoder: str
    args: tuple[str, ...]
    container: str
    codec: str
    lossless: bool
    bit_depth: int | None
    tagged: bool = True


FORMATS = {
    "aac.m4a": Format("aac", ("-c:a", "aac", "-b:a", "256k"), "mp4", "aac", False, None),
    "alac.m4a": Format("alac", ("-c:a", "alac", "-sample_fmt", "s16p"), "mp4", "alac", True, 16),
    # Raw ADTS carries no tags.
    "adts.aac": Format("aac", ("-c:a", "aac", "-b:a", "256k"), "aac", "aac", False, None, False),
    "vorbis.ogg": Format(
        "libvorbis", ("-c:a", "libvorbis", "-q:a", "6"), "ogg", "vorbis", False, None
    ),
    "tone.opus": Format("libopus", ("-c:a", "libopus", "-b:a", "128k"), "ogg", "opus", False, None),
    "tone.wv": Format(
        "wavpack", ("-c:a", "wavpack", "-sample_fmt", "s16p"), "wv", "wavpack", True, 16
    ),
    "tone.aiff": Format(
        "pcm_s16be", ("-c:a", "pcm_s16be", "-write_id3v2", "1"), "aiff", "pcm_s16be", True, 16
    ),
    # FFmpeg ignores -write_id3v2 for WAV and writes RIFF INFO, which Mutagen can't read.
    "tagged.wav": Format("pcm_s16le", ("-c:a", "pcm_s16le"), "wav", "pcm_s16le", True, 16),
}
