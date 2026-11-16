"""UI smoke tests: drive the real app headless with real fixture files."""

import json
import subprocess

import pytest
from conftest import RECIPES
from textual.widgets import DataTable

from tunelens.app import TuneLensApp
from tunelens.toolchain import Toolchain

pytestmark = pytest.mark.ffmpeg


def cell_texts(table: DataTable) -> list[str]:
    return [str(cell) for row in table.rows for cell in table.get_row(row)]


async def settle(app, pilot) -> None:
    """Wait until every worker (including cancelled ones) has stopped."""
    for _ in range(500):
        await pilot.pause(0.02)
        if all(w.is_finished for w in app.workers):
            break
    await pilot.pause()


async def test_analyzing_a_library_marks_every_file_and_flags_the_broken_ones(fixtures):
    app = TuneLensApp(fixtures, Toolchain.detect())
    async with app.run_test() as pilot:
        await app.workers.wait_for_complete()
        await pilot.press("r")
        await pilot.pause()
        await app.workers.wait_for_complete()
        await pilot.pause()
        built = [n for n in RECIPES if (fixtures / n).exists()]  # every recipe is audio
        assert len(app.files) == len(built)
        assert set(app.reports) == set(app.files)
        assert app.state[fixtures / "garbage.mp3"] == "problem"
        assert app.state[fixtures / "tone.flac"] == "analyzed"


async def test_selecting_a_file_shows_its_report(fixtures):
    app = TuneLensApp(fixtures / "tone.flac", Toolchain.detect())
    async with app.run_test() as pilot:
        await app.workers.wait_for_complete()
        await pilot.pause()
        await app.workers.wait_for_complete()
        await pilot.pause()
        overview = cell_texts(app.query_one("#overview", DataTable))
        assert "flac" in overview and "48 kHz" in overview and "24-bit" in overview
        signal = cell_texts(app.query_one("#signal", DataTable))
        assert "-6.02 dBFS" in signal
        assert "-6.0 LUFS" in signal and "-6.0 dBTP" in signal
        assert "1.000" in signal  # stereo correlation of identical channels
        assert "none below Nyquist" in signal  # a pure tone has no cutoff estimate
        [bar] = [c for c in signal if "-9.0 dB" in c and "█" in c]  # 1 kHz band at -9.03


async def test_tag_text_that_looks_like_markup_is_shown_literally(fixtures, tmp_path):
    hostile = tmp_path / "hostile.flac"
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-y",
            "-i",
            str(fixtures / "tone.flac"),
            "-c",
            "copy",
            "-metadata",
            "title=[red]oops[/",
            "-metadata",
            "artist=[link=x]a",
            str(hostile),
        ],
        check=True,
    )
    app = TuneLensApp(hostile, Toolchain.detect())
    async with app.run_test() as pilot:
        await app.workers.wait_for_complete()
        await pilot.pause()
        await app.workers.wait_for_complete()
        await pilot.pause()
        tags = cell_texts(app.query_one("#tags", DataTable))
        assert "[red]oops[/" in tags
        assert "[link=x]a" in tags


async def test_export_writes_strict_json_for_analyzed_files(fixtures, tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    app = TuneLensApp(fixtures / "tone.mp3", Toolchain.detect())
    async with app.run_test() as pilot:
        await app.workers.wait_for_complete()
        await pilot.pause()
        await app.workers.wait_for_complete()
        await pilot.press("e")
        await pilot.pause()
    [exported] = tmp_path.glob("tunelens-report-*.json")
    [report] = json.loads(exported.read_text(encoding="utf-8"))
    assert report["audio"]["codec"] == "mp3"


async def test_opening_a_second_library_drops_the_first_scans_results(fixtures, tmp_path):
    big = tmp_path / "big"
    big.mkdir()
    for n in range(5_000):  # enough that the first scan is still delivering batches
        (big / f"{n:05}.mp3").touch()
    second = tmp_path / "second"
    second.mkdir()
    (second / "only.flac").write_bytes((fixtures / "tone.flac").read_bytes())
    app = TuneLensApp(None, Toolchain.detect())
    async with app.run_test() as pilot:
        app.load(big)
        while not app.files:  # the first scan is running and has delivered a batch
            await pilot.pause(0.005)
        app.load(second)
        await settle(app, pilot)  # the first scan is cancelled, so wait_for_complete() raises
        assert [p.name for p in app.files] == ["only.flac"]
        assert app.query_one("#library", DataTable).row_count == 1


async def test_pressing_analyze_again_mid_batch_does_not_analyze_files_twice(fixtures, monkeypatch):
    import collections

    import tunelens.app

    calls = collections.Counter()
    real = tunelens.app.build_report

    def counting(path, *args, **kwargs):  # wraps, doesn't replace: real analysis still runs
        calls[path] += 1
        return real(path, *args, **kwargs)

    monkeypatch.setattr(tunelens.app, "build_report", counting)
    app = TuneLensApp(fixtures, Toolchain.detect())
    async with app.run_test() as pilot:
        await app.workers.wait_for_complete()
        await pilot.pause()
        calls.clear()  # ignore the analysis of the initially highlighted row
        await pilot.press("r")
        await pilot.pause(0.15)  # first batch is now running
        await pilot.press("r")
        await app.workers.wait_for_complete()
        await pilot.pause()
        assert [p.name for p, n in calls.items() if n > 1] == []
