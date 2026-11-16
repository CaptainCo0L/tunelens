"""Table-driven rule tests: hand-built evidence in, rule IDs out."""

import pytest

from tunelens.assessment import assess
from tunelens.measurement import SignalMeasurements
from tunelens.model import Artwork, AudioProperties, FileInfo, Inspection, Tags

FULL_TAGS = Tags(
    common={"title": "T", "artist": "A", "album": "B"}, artwork=[Artwork("x", None, 1, 1)]
)


def evidence(*, mismatch=False, tags=FULL_TAGS, **audio):
    defaults = dict(codec="flac", lossless=True, sample_rate_hz=44_100, bit_depth=16)
    return Inspection(
        file=FileInfo("/m/x", "x", 1, extension_mismatch=mismatch),
        audio=AudioProperties(**(defaults | audio)),
        tags=tags,
        problems=[],
    )


def rules(inspection, signal=None):
    return {o.rule for o in assess(inspection, signal)}


@pytest.mark.parametrize(
    ("codec", "bitrate", "low"),
    [
        ("mp3", 191_000, True),
        ("mp3", 192_000, False),
        ("opus", 95_000, True),
        ("opus", 96_000, False),
    ],
)
def test_lossy_bitrate_below_the_codec_threshold_is_observed(codec, bitrate, low):
    found = rules(evidence(codec=codec, lossless=False, bit_depth=None, stream_bitrate_bps=bitrate))
    assert ("lossy.low_bitrate" in found) is low


NO_TAGS = Tags(common={}, artwork=[Artwork("x", None, 1, 1)])
NO_ART = Tags(common=FULL_TAGS.common, artwork=[])
LOSSY = dict(codec="aac", lossless=False, bit_depth=None, stream_bitrate_bps=256_000)


def signal(longest_run):
    return SignalMeasurements(-0.1, -12.0, 11.9, longest_run, longest_run, 48_000, 48_000)


@pytest.mark.parametrize(
    ("rule", "fires", "near_miss"),
    [
        (
            "stream.low_sample_rate",
            (evidence(sample_rate_hz=32_000),),
            (evidence(sample_rate_hz=44_100),),
        ),
        (
            "lossless.high_resolution",
            (evidence(sample_rate_hz=96_000),),
            (evidence(sample_rate_hz=48_000),),
        ),
        ("lossless.high_resolution", (evidence(bit_depth=24),), (evidence(bit_depth=16),)),
        (
            "lossy.high_sample_rate",
            (evidence(**LOSSY, sample_rate_hz=96_000),),
            (evidence(**LOSSY, sample_rate_hz=48_000),),
        ),
        ("file.extension_mismatch", (evidence(mismatch=True),), (evidence(mismatch=None),)),
        ("tags.missing_common", (evidence(tags=NO_TAGS),), (evidence(),)),
        ("tags.no_artwork", (evidence(tags=NO_ART),), (evidence(),)),
        ("signal.full_scale_runs", (evidence(), signal(4)), (evidence(), signal(3))),
    ],
)
def test_rule_fires_on_its_trigger_and_not_on_the_near_miss(rule, fires, near_miss):
    assert rule in rules(*fires)
    assert rule not in rules(*near_miss)


def test_a_clean_file_has_no_observations():
    assert assess(evidence(), signal(0)) == []


def test_severity_is_warning_only_where_the_evidence_is_unambiguous():
    clipped = assess(evidence(mismatch=True, tags=NO_TAGS), signal(10))
    severities = {o.rule: o.severity for o in clipped}
    assert severities == {
        "file.extension_mismatch": "warning",
        "signal.full_scale_runs": "warning",
        "tags.missing_common": "info",
    }


def test_every_observation_states_evidence_and_limitations():
    everything = assess(
        evidence(**LOSSY, sample_rate_hz=96_000, tags=Tags(), mismatch=True), signal(9)
    )
    assert len(everything) >= 4
    for o in everything:
        assert o.observed and o.why_it_matters and o.limitations, o.rule


def test_unknown_artwork_is_not_reported_as_missing():
    unknown = Tags(common=FULL_TAGS.common, artwork=None)
    assert "tags.no_artwork" not in rules(evidence(tags=unknown))


def test_unread_tags_are_not_reported_as_missing():
    unread = Tags(common={}, artwork=[Artwork("x", None, 1, 1)], read=False)
    assert "tags.missing_common" not in rules(evidence(tags=unread))
