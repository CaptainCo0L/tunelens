import subprocess

import pytest

from tunelens.inspection import inspect
from tunelens.toolchain import Toolchain

pytestmark = pytest.mark.ffmpeg


def test_flac_stream_properties_come_from_the_file(fixtures, toolchain):
    audio = inspect(fixtures / "tone.flac", toolchain).audio
    assert audio.container == "flac"
    assert audio.codec == "flac"
    assert audio.lossless is True
    assert audio.sample_rate_hz == 48_000
    assert audio.bit_depth == 24
    assert audio.channels == 2
    assert audio.channel_layout == "stereo"
    assert audio.duration_seconds == pytest.approx(2.0, abs=0.01)


def test_mp3_has_no_bit_depth_because_lossy_codecs_have_none(fixtures, toolchain):
    audio = inspect(fixtures / "tone.mp3", toolchain).audio
    assert audio.lossless is False
    assert audio.bit_depth is None
    assert audio.sample_format == "fltp"


def test_mp3_reports_stream_bitrate_and_cbr_mode(fixtures, toolchain):
    audio = inspect(fixtures / "tone.mp3", toolchain).audio
    assert audio.stream_bitrate_bps == 192_000
    assert audio.bitrate_mode == "CBR"


def test_flac_has_container_bitrate_from_size_and_duration(fixtures, toolchain):
    result = inspect(fixtures / "tone.flac", toolchain)
    assert result.audio.stream_bitrate_bps is None
    expected = result.file.size_bytes * 8 / 2.0
    assert result.audio.container_bitrate_bps == pytest.approx(expected, rel=0.01)


def test_common_tags_are_normalised_across_formats(fixtures, toolchain):
    for name in ("tone.flac", "tone.mp3"):
        common = inspect(fixtures / name, toolchain).tags.common
        assert common["title"] == "Test Tone", name
        assert common["artist"] == "TuneLens", name
        assert common["album"] == "Fixtures", name


def test_raw_tags_keep_the_format_specific_frame_names(fixtures, toolchain):
    raw = inspect(fixtures / "tone.mp3", toolchain).tags.raw
    assert raw["TIT2"] == ["Test Tone"]


def test_mp3_renamed_to_flac_is_detected_as_mp3_with_extension_mismatch(fixtures, toolchain):
    result = inspect(fixtures / "mp3_in_disguise.flac", toolchain)
    assert result.audio.container == "mp3"
    assert result.file.extension_mismatch is True


def test_matching_extension_is_not_a_mismatch(fixtures, toolchain):
    assert inspect(fixtures / "tone.flac", toolchain).file.extension_mismatch is False


def test_attached_cover_art_is_artwork_not_an_audio_stream(fixtures, toolchain):
    result = inspect(fixtures / "with_art.mp3", toolchain)
    assert result.audio.audio_stream_count == 1
    assert result.audio.codec == "mp3"
    [art] = result.tags.artwork
    assert (art.mime, art.width, art.height) == ("image/png", 64, 48)


def test_binary_tag_frames_are_summarised_not_dumped(fixtures, toolchain):
    raw = inspect(fixtures / "with_art.mp3", toolchain).tags.raw
    [apic] = [v for k, v in raw.items() if k.startswith("APIC")]
    assert apic[0].startswith("<binary, ")


def test_non_audio_file_becomes_a_problem_not_an_exception(fixtures, toolchain):
    result = inspect(fixtures / "garbage.mp3", toolchain)
    assert result.audio.codec is None
    [probe_problem] = [p for p in result.problems if p.message.startswith("ffprobe")]
    assert probe_problem.message == "ffprobe could not read the file"
    assert probe_problem.detail  # FFprobe's own stderr explains why


def test_missing_file_becomes_a_problem(tmp_path, toolchain):
    result = inspect(tmp_path / "nope.flac", toolchain)
    assert result.file.size_bytes is None
    assert [p.message for p in result.problems] == ["File cannot be read"]


def test_missing_ffprobe_still_returns_tags_and_a_toolchain_problem(fixtures):
    result = inspect(fixtures / "tone.flac", Toolchain(ffprobe=None, ffmpeg=None))
    assert result.tags.common["title"] == "Test Tone"
    assert [p.stage for p in result.problems] == ["toolchain"]


def test_tags_are_read_by_detected_container_not_by_extension(fixtures, toolchain):
    result = inspect(fixtures / "mp3_in_disguise.flac", toolchain)
    assert result.tags.common["title"] == "Test Tone"
    assert result.problems == []


def _copy(fixtures, tmp_path, name):
    target = tmp_path / name
    target.write_bytes((fixtures / name).read_bytes())
    return target


def test_multi_value_ape_tags_are_joined_not_nul_separated(fixtures, tmp_path, toolchain):
    from mutagen.apev2 import APEv2

    path = _copy(fixtures, tmp_path, "tone.wv")
    tags = APEv2(path)
    tags["Artist"] = ["A", "B"]
    tags.save(path)
    result = inspect(path, toolchain)
    assert result.tags.common["artist"] == "A; B"
    assert result.tags.raw["Artist"] == ["A", "B"]


def test_numeric_id3_genre_is_translated_to_its_name(fixtures, tmp_path, toolchain):
    from mutagen.id3 import ID3, TCON

    path = _copy(fixtures, tmp_path, "tone.mp3")
    tags = ID3(path)
    tags.add(TCON(encoding=3, text=["(17)"]))
    tags.save(path)
    assert inspect(path, toolchain).tags.common["genre"] == "Rock"


def test_ffprobe_tag_fallback_is_length_bounded(fixtures, tmp_path, toolchain):
    from tunelens.inspection.tags import MAX_TAG_CHARS

    path = tmp_path / "long.wav"
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-y",
            "-i",
            str(fixtures / "silence.wav"),
            "-c",
            "copy",
            "-metadata",
            "title=" + "x" * (MAX_TAG_CHARS + 5000),
            str(path),
        ],
        check=True,
    )
    result = inspect(path, toolchain)
    assert len(result.tags.common["title"]) == MAX_TAG_CHARS
    assert all(len(v) <= MAX_TAG_CHARS for vs in result.tags.raw.values() for v in vs)


def test_ffprobe_fills_common_tags_mutagen_did_not_provide(fixtures, tmp_path, toolchain):
    from mutagen.id3 import TSSE
    from mutagen.wave import WAVE

    path = _copy(fixtures, tmp_path, "tagged.wav")  # RIFF INFO: title, artist, album
    wav = WAVE(path)
    wav.add_tags()
    wav.tags.add(TSSE(encoding=3, text=["some encoder"]))  # ID3 with no common frames
    wav.save()
    result = inspect(path, toolchain)
    assert result.tags.common["title"] == "Test Tone"
    assert result.tags.raw["TSSE"] == ["some encoder"]


def _latin1_info_wav(path):
    """A 16-bit mono WAV whose RIFF INFO title is Latin-1 ("Café"), as old taggers wrote."""
    import struct

    pcm = b"\x00\x00" * 4800
    fmt = struct.pack("<HHIIHH", 1, 1, 48_000, 96_000, 2, 16)
    title = "Café".encode("latin-1") + b"\x00"
    info = b"INFO" + b"INAM" + struct.pack("<I", len(title)) + title + b"\x00" * (len(title) % 2)
    chunks = (
        b"fmt " + struct.pack("<I", len(fmt)) + fmt
        + b"LIST" + struct.pack("<I", len(info)) + info
        + b"data" + struct.pack("<I", len(pcm)) + pcm
    )  # fmt: skip
    path.write_bytes(b"RIFF" + struct.pack("<I", 4 + len(chunks)) + b"WAVE" + chunks)
    return path


def test_non_utf8_tags_from_ffprobe_do_not_raise(tmp_path, toolchain):
    result = inspect(_latin1_info_wav(tmp_path / "latin1.wav"), toolchain)
    assert result.audio.codec == "pcm_s16le"
    assert result.tags.common["title"].startswith("Caf")


def test_missing_ffprobe_means_artwork_unknown_not_absent(fixtures):
    result = inspect(fixtures / "with_art.mp3", Toolchain(ffprobe=None, ffmpeg=None))
    assert result.tags.artwork is None


def test_apev2_tags_use_their_own_key_names(fixtures, tmp_path, toolchain):
    from mutagen.apev2 import APEv2

    path = _copy(fixtures, tmp_path, "tone.wv")
    tags = APEv2(path)
    tags.update({"Year": "2001", "Track": "3/12", "Disc": "1", "Album Artist": "Various"})
    tags.save(path)
    common = inspect(path, toolchain).tags.common
    assert (common["date"], common["tracknumber"], common["discnumber"], common["albumartist"]) == (
        "2001",
        "3/12",
        "1",
        "Various",
    )
