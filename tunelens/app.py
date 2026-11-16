"""The Textual app: library table on the left, report tabs on the right.

The UI only calls scan(), build_report() and to_json(). All work runs in thread
workers so the interface never blocks.
"""

import threading
from datetime import datetime
from pathlib import Path

from rich.text import Text
from textual import on, work
from textual.app import App, ComposeResult
from textual.binding import Binding
from textual.containers import Horizontal, Vertical
from textual.screen import ModalScreen
from textual.widgets import DataTable, Footer, Header, Input, Label, Static, TabbedContent, TabPane
from textual.worker import get_current_worker

from tunelens.export import to_json
from tunelens.library import scan
from tunelens.report import Report, build_report
from tunelens.toolchain import Toolchain
from tunelens.ui import format as f
from tunelens.ui import panes

STATUS_ICON = {
    "pending": Text("·", style="dim"),
    "analyzing": Text("…", style="cyan"),
    "analyzed": Text("✓", style="green"),
    "problem": Text("!", style="bold red"),
}
TABS = ("overview", "tags", "signal", "observations", "raw", "audit")


class PathPrompt(ModalScreen[Path | None]):
    DEFAULT_CSS = """
    PathPrompt { align: center middle; }
    PathPrompt > Vertical {
        width: 80%; height: auto; padding: 1 2;
        border: round $accent; background: $surface;
    }
    """
    BINDINGS = [Binding("escape", "dismiss(None)", "Cancel")]

    def __init__(self, title: str):
        super().__init__()
        self.title_text = title

    def compose(self) -> ComposeResult:
        with Vertical():
            yield Label(self.title_text)
            yield Input(placeholder="Path to a file or folder", id="path")

    @on(Input.Submitted)
    def submitted(self, event: Input.Submitted) -> None:
        value = event.value.strip().strip('"')
        self.dismiss(Path(value).expanduser() if value else None)


class TuneLensApp(App):
    TITLE = "TuneLens"
    SUB_TITLE = "Music Library Inspector"
    CSS = """
    #pathbar { height: 1; padding: 0 1; background: $panel; }
    #left { width: 42%; min-width: 30; border-right: solid $panel-lighten-2; }
    #filter { display: none; }
    #filter.visible { display: block; }
    #library { height: 1fr; }
    TabbedContent { width: 1fr; }
    .detail { height: 1fr; }
    #observations, #audit { padding: 1 2; }
    #status { height: 1; padding: 0 1; background: $panel; color: $text-muted; }
    """
    BINDINGS = [
        Binding("o", "open_file", "Open"),
        Binding("d", "open_library", "Library"),
        Binding("r", "analyze_all", "Analyze"),
        Binding("e", "export", "Export"),
        Binding("slash", "filter", "Filter"),
        Binding("escape", "cancel", "Cancel", show=False),
        Binding("question_mark", "help", "Help"),
        Binding("q", "quit", "Quit"),
        *[
            Binding(str(n), f"tab('{tab}')", tab.title(), show=False)
            for n, tab in enumerate(TABS, 1)
        ],
    ]

    def __init__(self, path: Path | None = None, toolchain: Toolchain | None = None):
        super().__init__()
        self.start_path = path
        self.toolchain = toolchain or Toolchain.detect()
        self.files: list[Path] = []
        self.reports: dict[Path, Report] = {}
        self.state: dict[Path, str] = {}
        self.selected: Path | None = None
        self.sizes: dict[Path, int | None] = {}
        self.cancel = threading.Event()  # current batch
        self.single_cancel = threading.Event()  # current single-file analysis
        self.batch_running = False
        # Bumped on every load(); results from workers of an older library are dropped.
        self.generation = 0

    # ---------- layout ----------

    def compose(self) -> ComposeResult:
        yield Header()
        yield Static("Library: —   (O open file · D open library)", id="pathbar")
        with Horizontal():
            with Vertical(id="left"):
                yield Input(placeholder="Filter by name…", id="filter", disabled=True)
                yield DataTable(id="library", cursor_type="row", zebra_stripes=True)
            with TabbedContent(id="tabs"):
                for tab_id, title in zip(
                    TABS,
                    ("Overview", "Tags", "Signal", "Observations", "Raw Tags", "Audit"),
                    strict=True,
                ):
                    with TabPane(f"[{TABS.index(tab_id) + 1}] {title}", id=f"tab-{tab_id}"):
                        if tab_id in ("observations", "audit"):
                            yield Static(id=tab_id, classes="detail")
                        else:
                            yield DataTable(
                                id=tab_id,
                                classes="detail",
                                show_header=False,
                                cursor_type="none",
                                zebra_stripes=True,
                            )
        yield Static("Ready", id="status")
        yield Footer()

    def on_mount(self) -> None:
        library = self.query_one("#library", DataTable)
        library.add_column(" ", key="state", width=1)
        library.add_column("Name", key="name")
        library.add_column("Size", key="size")
        for tab_id in ("overview", "tags", "signal", "raw"):
            table = self.query_one(f"#{tab_id}", DataTable)
            table.add_column("Property", width=24)
            table.add_column("Value")
        if not self.toolchain.ffprobe or not self.toolchain.ffmpeg:
            missing = [n for n in ("ffprobe", "ffmpeg") if not getattr(self.toolchain, n)]
            self.notify(
                f"{', '.join(missing)} not found on PATH: some features are unavailable.",
                severity="warning",
                timeout=8,
            )
        library.focus()
        if self.start_path:
            self.load(self.start_path)

    @property
    def panes(self) -> dict:
        return {t: self.query_one(f"#{t}") for t in TABS}

    def set_status(self, message: str) -> None:
        self.query_one("#status", Static).update(Text(message))

    # ---------- library ----------

    def load(self, path: Path) -> None:
        self.action_cancel()
        self.single_cancel.set()
        self.generation += 1
        self.files, self.reports, self.state, self.sizes = [], {}, {}, {}
        self.selected = None
        self.query_one("#library", DataTable).clear()
        self.query_one("#pathbar", Static).update(Text(f"Library: {path}"))
        self.scan_library(path, self.generation)

    def if_current(self, generation: int, fn, *args) -> None:
        """Run a worker's UI update only if its library is still the one loaded."""
        if generation == self.generation:
            fn(*args)

    @work(thread=True, group="scan", exclusive=True)
    def scan_library(self, root: Path, generation: int) -> None:
        worker = get_current_worker()
        batch: list[tuple[Path, int | None]] = []
        for path in scan(root):
            if worker.is_cancelled:
                return
            try:
                size = path.stat().st_size  # here, off the UI thread
            except OSError:
                size = None
            batch.append((path, size))
            if len(batch) >= 200:
                self.call_from_thread(self.if_current, generation, self.add_files, batch)
                batch = []
        self.call_from_thread(self.if_current, generation, self.add_files, batch)
        self.call_from_thread(self.if_current, generation, self.scan_finished)

    def add_files(self, entries: list[tuple[Path, int | None]]) -> None:
        table = self.query_one("#library", DataTable)
        needle = self.filter_text()
        for path, size in entries:
            self.files.append(path)
            self.state[path] = "pending"
            self.sizes[path] = size
            if needle in path.name.lower():
                self.add_row(table, path)
        self.set_status(f"Scanning… {len(self.files):,} files")

    def scan_finished(self) -> None:
        if not self.files:
            self.set_status("No supported audio files found")
            return
        self.set_status(f"{len(self.files):,} files · R to analyze all")
        self.update_audit()

    def filter_text(self) -> str:
        return self.query_one("#filter", Input).value.strip().lower()

    def add_row(self, table: DataTable, path: Path) -> None:
        size = f.short_size(self.sizes.get(path))
        table.add_row(STATUS_ICON[self.state[path]], Text(path.name), size, key=str(path))

    def refresh_rows(self) -> None:
        table = self.query_one("#library", DataTable)
        keep = self.selected
        table.clear()
        needle = self.filter_text()
        for path in self.files:
            if needle in path.name.lower():
                self.add_row(table, path)
        if keep is not None and str(keep) in table.rows:
            table.move_cursor(row=table.get_row_index(str(keep)))

    def set_state(self, path: Path, state: str) -> None:
        self.state[path] = state
        table = self.query_one("#library", DataTable)
        if str(path) in table.rows:
            table.update_cell(str(path), "state", STATUS_ICON[state])

    @on(DataTable.RowHighlighted, "#library")
    def row_highlighted(self, event: DataTable.RowHighlighted) -> None:
        if event.row_key.value is None:
            return
        self.selected = Path(event.row_key.value)
        report = self.reports.get(self.selected)
        if report:
            panes.show(report, self.panes)
        elif self.state.get(self.selected) != "analyzing":
            self.single_cancel.set()  # stop the previous row's analysis
            self.single_cancel = threading.Event()
            self.analyze_one(self.selected, self.generation, self.single_cancel)

    # ---------- analysis ----------

    @work(thread=True, group="single", exclusive=True)
    def analyze_one(self, path: Path, generation: int, cancel: threading.Event) -> None:
        self.call_from_thread(self.if_current, generation, self.set_state, path, "analyzing")
        report = build_report(path, self.toolchain, cancel=cancel)
        if cancel.is_set():
            self.call_from_thread(self.if_current, generation, self.set_state, path, "pending")
        else:
            self.call_from_thread(self.if_current, generation, self.got_report, path, report)

    @work(thread=True, group="batch", exclusive=True)
    def analyze_batch(self, paths: list[Path], generation: int, cancel: threading.Event) -> None:
        def ui(fn, *args):
            self.call_from_thread(self.if_current, generation, fn, *args)

        try:
            for n, path in enumerate(paths, 1):
                if cancel.is_set():
                    break
                ui(self.set_status, f"Analyzing {n:,}/{len(paths):,} · {path.name}   Esc: cancel")
                ui(self.set_state, path, "analyzing")
                report = build_report(path, self.toolchain, cancel=cancel)
                if cancel.is_set():
                    ui(self.set_state, path, "pending")
                    break
                ui(self.got_report, path, report)
            done = sum(1 for p in paths if p in self.reports)
            verb = "Cancelled" if cancel.is_set() else "Finished"
            ui(self.set_status, f"{verb}: {done:,}/{len(paths):,} analyzed")
        finally:
            self.call_from_thread(setattr, self, "batch_running", False)

    def got_report(self, path: Path, report: Report) -> None:
        self.reports[path] = report
        self.set_state(path, "problem" if report.problems else "analyzed")
        if path == self.selected:
            panes.show(report, self.panes)
        self.update_audit()

    def update_audit(self) -> None:
        self.query_one("#audit", Static).update(
            panes.audit_text(len(self.files), list(self.reports.values()))
        )

    # ---------- actions ----------

    def action_open_file(self) -> None:
        self.push_screen(PathPrompt("Open an audio file"), self.prompt_done)

    def action_open_library(self) -> None:
        self.push_screen(PathPrompt("Open a library folder"), self.prompt_done)

    def prompt_done(self, path: Path | None) -> None:
        if path is None:
            return
        if not path.exists():
            self.notify(f"Not found: {path}", severity="error")
            return
        self.load(path)

    def action_analyze_all(self) -> None:
        if self.batch_running:
            self.notify("Already analyzing: Esc to cancel.")
            return
        todo = [p for p in self.files if p not in self.reports]
        if not todo:
            self.notify("Everything in this library is already analyzed.")
            return
        self.batch_running = True
        self.cancel = threading.Event()
        self.analyze_batch(todo, self.generation, self.cancel)

    def action_cancel(self) -> None:
        self.cancel.set()
        filt = self.query_one("#filter", Input)
        if filt.has_class("visible") and filt.has_focus:
            filt.remove_class("visible")
            filt.value = ""
            filt.disabled = True
            self.query_one("#library").focus()

    def action_filter(self) -> None:
        filt = self.query_one("#filter", Input)
        filt.disabled = False
        filt.add_class("visible")
        filt.focus()

    @on(Input.Changed, "#filter")
    def filter_changed(self) -> None:
        self.refresh_rows()

    @on(Input.Submitted, "#filter")
    def filter_submitted(self) -> None:
        self.query_one("#library").focus()

    def action_tab(self, tab: str) -> None:
        self.query_one(TabbedContent).active = f"tab-{tab}"

    def action_export(self) -> None:
        reports = [self.reports[p] for p in self.files if p in self.reports]
        if not reports:
            self.notify("Nothing analyzed yet: press R first.", severity="warning")
            return
        target = Path.cwd() / f"tunelens-report-{datetime.now():%Y%m%d-%H%M%S}.json"
        try:
            target.write_text(to_json(reports), encoding="utf-8")
        except OSError as e:
            self.notify(f"Export failed: {e}", severity="error", timeout=10)
            return
        self.notify(f"Exported {len(reports):,} reports to {target}")

    def action_help(self) -> None:
        self.notify(
            "O open file · D open library · R analyze all · E export JSON\n"
            "/ filter · Esc cancel · 1–6 switch tabs · Q quit",
            title="Keys",
            timeout=10,
        )
