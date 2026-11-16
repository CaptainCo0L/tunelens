"""UI smoke tests: drive the real app headless with real fixture files."""

import json
import subprocess

import pytest
from textual.widgets import DataTable

from tunelens.app import TuneLensApp
from tunelens.toolchain import Toolchain

pytestmark = pytest.mark.ffmpeg


def cell_texts(table: DataTable) -> list[str]:
    return [str(cell) for row in table.rows for cell in table.get_row(row)]


async def test_analyzing_a_library_marks_every_file_and_flags_the_broken_ones(fixtures):
    app = TuneLensApp(fixtures, Toolchain.detect())
    async with app.run_test() as pilot:
        await app.workers.wait_for_complete()
        await pilot.press("r")
        await pilot.pause()
        await app.workers.wait_for_complete()
        await pilot.pause()
        assert len(app.files) == 17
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
