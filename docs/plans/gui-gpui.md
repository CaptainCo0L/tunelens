# Plan: a GPUI desktop app, and the terminal UI becomes CLI commands

Status: agreed, 2026-11-16. Platforms: **Windows and Linux now, macOS postponed**: the code stays portable, but nothing is verified on macOS until a Mac or CI is available.

## Goal

- **Desktop app:** a native GUI for TuneLens built with GPUI (Zed's GPU-accelerated UI framework, `gpui` 0.2.2 on crates.io). It shows everything the ratatui UI shows, and uses a GUI's strengths where they help: a native folder picker, drag and drop, vector drawing for the meter bridge and spectrum, mouse and keyboard.
- **Terminal:** the interactive ratatui UI is retired. The terminal keeps non-interactive **commands** for scripting and quick checks, with human-readable output by default and `--json` for machines.

The analysis engine doesn't change. `build_report()`, `scan()` and the export are already deep modules with tested interfaces, and `tests/golden/` keeps guarding them.

## Verified on this machine

- `gpui = "0.2.2"` **builds** with the installed windows-gnu toolchain (first build 5 m 18 s). Visual Studio is not needed. **Not yet verified: that a window opens and renders** (phase 0).
- GPUI 0.2.2 provides:
  - `prompt_for_paths` (native open dialog);
  - `uniform_list` (virtualised list);
  - `canvas` (custom painting);
  - a background executor;
  - `TestAppContext` (headless tests);
  - drag and drop, and menus (in its examples).
- **GPUI has no text-input widget.** `examples/input.rs` shows how to build one on `EntityInputHandler`. The library filter needs one.
- WSL (Kali) is available for Linux. The repo has no remote.

## Phase 0 results (spike, 2026-11-16, Windows)

The spike was a throwaway GPUI window with a toolbar, a filter input, a 10,000-row `uniform_list`, three `canvas` meters and a native folder dialog. All of it worked:

| Question | Answer |
|---|---|
| Does a window open and render? | **Yes**: text, the list, and the canvas meters with teal/amber/red zones and a 0 dBFS hairline, all GPU-drawn. |
| Does the text input work? | **Yes**: real keystrokes filtered 10,000 rows live ("0042" → 11 rows). It's **~600 lines**, taken verbatim from GPUI's `examples/input.rs` (Apache-2.0); it goes into `tunelens-gui` as its own module, with attribution. |
| Native folder dialog? | **Yes**: `prompt_for_paths` opens the Windows "Select Folder" dialog with our button label; cancelling comes back through the async task. |
| Build times | First debug build 5 m 18 s; **incremental 7 s**; release about 3 m 40 s. |
| Binary size | Debug 469 MB (debug info); **release 33 MB**. |
| Release build | **Fails out of the box**: GPUI's build script precompiles Windows shaders with `fxc.exe` from the Windows SDK, which isn't installed. Works with the profile override below. |

**Release builds without the Windows SDK.** In release mode GPUI precompiles HLSL shaders with `fxc.exe`; in debug it compiles them at runtime. Until the SDK is installed (or `GPUI_FXC_PATH` points at an `fxc.exe`), the workspace takes the runtime path in release too:

```toml
# Without the Windows SDK's fxc.exe, take GPUI's runtime-shader path in release builds.
[profile.release.build-override]
debug-assertions = true
[profile.release.package.gpui]
debug-assertions = true
```

The spike's release build ran correctly with it. A packaged release should use precompiled shaders (the Windows SDK, which CI runners have) and drop this override.

Also noted: GPUI leaves the window title empty unless one is set (`WindowOptions::titlebar`).

## The modules

### Unchanged

`toolchain`, `inspection`, `decoding`, `measurement`, `assessment`, `report`, `export`, `library`.

### New: `batch`, analyze many files on every core

```rust
/// Analyze `paths` on up to `workers` threads (0: one per core), calling `on_report` on the
/// calling thread as each finishes (completion order). Blocks; when `cancel` is set, files not
/// started are skipped and files under way stop mid-file, and neither is reported.
pub fn analyze_all(
    paths: Vec<PathBuf>,
    toolchain: &Toolchain,
    workers: usize,
    cancel: &AtomicBool,
    on_report: impl FnMut(PathBuf, Report),
);
```

**Built (phase 2)** with `std::thread::scope`, which made the interface smaller than first drafted: plain borrows instead of `&Arc<…>`, and `on_report` runs on the caller's thread, so it needn't be `Send`. `Session` runs it on its own thread.

- **Hides:** the work queue, thread spawning, cancel propagation into `build_report()` (it stops mid-file), and the core count when `workers` is 0.
- **Two callers:** `Session` (GUI) and `tunelens audit` (CLI). That's leverage, and the CLI's speed-up comes for free.
- **Tests at its interface:**
  - every path is reported exactly once (the old "analyze pressed twice" bug class);
  - cancel stops further reports;
  - reports match `build_report()` on the fixtures.

### New: `Session`, the GUI's library state machine

```rust
impl Session {
    fn new(toolchain: Toolchain) -> Self;
    fn open(&mut self, path: &Path);              // folder or file; drops the old library
    fn focus(&mut self, path: &Path);             // analyze it now if pending and no batch runs
    fn analyze_all(&mut self) -> Result<(), Busy>;
    fn cancel(&mut self);
    fn export(&self, dir: &Path) -> io::Result<PathBuf>;
    fn poll(&mut self) -> bool;                   // apply worker results; true if anything changed
    fn files(&self) -> &[FileEntry];
    fn report(&self, path: &Path) -> Option<&Report>;
    fn status(&self) -> Status;
    fn busy(&self) -> bool;
}
```

- **Hides:** the scan thread, the library *generation* guard, one batch at a time, focus-analysis cancel, file-state transitions, dropping stale results.
- **Invariants:**
  - nothing from an older library is visible after `open()`;
  - at most one batch runs at a time;
  - after `cancel()` and a drained `poll()`, no file is left `Analyzing`.
- **Not a seam.** It has one front end, and "one adapter means a hypothetical seam", so the GUI calls it directly and there's no trait. It is still a **deep module**: deleting it would put all its concurrency logic into the GUI's views.
- **Tests:** the race and cancel tests from `tests/app.rs` move here and drive `Session` directly instead of through key presses (*replace, don't layer*).

**Built (phase 3)** in `crates/tunelens/src/session.rs`, and the TUI now runs on it. Differences from the sketch above:

- `analyze_all() -> Result<(), AnalyzeError>` with `Busy` and `NothingPending`; `export(dir) -> Result<(PathBuf, usize), ExportError>` with `NothingAnalyzed` and `Io`.
- `status() -> Status` is data (`Ready`, `Scanning { found }`, `Scanned { files }`, `Analyzing { done, total, cancelling }`, `Cancelled { analyzed, files }`, `Finished { analyzed }`); each front end picks the words.
- Added `library()`, `toolchain()`, and `settle(timeout)` for callers without an event loop (tests, benchmarks).
- `busy()` is exact: each worker's drop guard sends a final `Exited` message (even on panic), and `busy()` counts workers whose `Exited` hasn't been applied. When it turns false, every result has been applied.
- Files queued in a batch show as `Analyzing` until their report arrives (`batch` reports completions only).
- Tests: 7 at the interface, every guard mutation-checked. Two needed strengthening to catch a removed generation guard: the stale results must be left *unpolled* before reopening, or the cancelled workers simply never send them.

### New: `present`, front-end-neutral presentation

It turns a `Report` into plain view data, with no ratatui or GPUI types:

- `Headline { name, facts, unreadable }`
- `MeterBridge { scale, meters: [Meter; 4], notes }`, where `Meter { name, db, text, zone }`
- `Spectrum { bands: [Band { hz, height, beyond_cutoff }], cutoff, axis, note }`
- `ObservationView { severity, title, rule, why, seen, limitations }`, sorted worst first.
- `DetailSections`, `TagRows`, `RawRows`, `AuditView`.
- `Tone { Normal, Mute, Signal, Caution, Over }`. Each front end maps tones to its own colours.

Its contents come from the `ui-redesign` branch: rule titles, codec names, number formatting (no negative zeros), zone thresholds, scale ticks, spectrum geometry and the cutoff marker.

- **Seam:** `present` → renderer. **Two adapters:** the GUI and the CLI's text output. Both say the same things the same way, and a wording fix lands once.
- **Tests:** plain data assertions: rule titles, zones at −6/0 dB, the cutoff band, observation order, "No audio stream TuneLens could read." No rendering involved.

**Built (phase 4)** as `tunelens::present` (plus `present::format`, moved from the TUI). As built: `headline() -> Headline { name, facts, warning }`; `meter_bridge() -> Option<MeterBridge { scale, meters, notes }>` with `Scale::position`/`level`/`tick_label`, `zone(db) -> Tone` and `NOT_MEASURED`; `spectrum() -> Option<Spectrum { bands: [Band { hz, height, beyond_cutoff, label }], cutoff_band, note: [Span] }>`; `observations() -> [ObservationView]` (problems first, then warnings); `details()`, `tags()`, `raw_tags() -> [Row::Section | Row::Field { label, value, quiet }]`; `audit(files, reports) -> Audit`; `Verdict::of(report)` with `marker()` and `tone()`; `rule_title`, `codec_name`. Text that needs mixed emphasis is `[Span { text, tone, strong }]`. Widths, wrapping and glyphs stay in the front ends.

The TUI became the first adapter (its `ui` module keeps only glyphs, colours and wrapping). Checked by rendering 14 screens (every tab; files with problems, warnings and a cutoff) before and after: identical apart from an FFmpeg pointer address. 12 tests, 11 mutations, all caught.

### The CLI (`tunelens`)

Replaces the ratatui UI. Proposed commands:

| Command | Output |
|---|---|
| `tunelens inspect PATH...` | Per file: headline, levels (text meter bars), observations; colour when stdout is a terminal |
| `tunelens inspect --json PATH...` | Today's `--json` (object for one file, array otherwise) |
| `tunelens audit DIR` | Library summary: counts by codec, sample rate and observation; the files with warnings and problems. Analyzed on every core via `batch`, with progress on stderr |
| `tunelens audit --json DIR` | All reports as a JSON array |
| `--fail-on warning\|problem` | Exit code 1 when any file reaches that level, for scripts and CI |

Argument parsing uses `clap` (subcommands, help, errors), in the CLI crate only.

- **Tests:** run the binary on fixtures (`assert_cmd`-style, using `std::process::Command`): output content, exit codes, JSON shape. The existing CLI argument tests move here.

### The GPUI app (`tunelens-gui`)

- **`Workspace` root view:** owns the `Session`, the view state (selection, filter, tab, scroll) and the tab bar. While `session.busy()`, a `cx.spawn` task polls every ~30 ms and calls `cx.notify()` on change. When idle there's no timer.
- **`LibraryPanel`:** a `uniform_list` (tens of thousands of rows), with marker, name, codec and rate columns, selection that calls `session.focus()`, and the filter input.
- **`ReportPanel` tabs:** Overview, Details, Tags, Observations, Raw tags, Audit.
  - The **meter bridge** and **spectrum** are drawn with `canvas` from `present`: smooth bars, a hairline at 0 dBFS, colour zones, the cutoff marker.
- **Opening files:**
  - `prompt_for_paths` for a folder or file;
  - drop a folder or file onto the window;
  - the first argument on the command line (`tunelens-gui PATH`).
- **Keyboard:** the TUI's keys carry over (arrows, `/` filter, `1`–`6` tabs, `r` analyze all, `Esc` cancel, `e` export, `Ctrl/⌘+O` open); mouse throughout.
- **Theme:** the redesign's palette (teal / amber / red on quiet greys), dark and light.
- **Tests:** `TestAppContext` smoke tests. Open a fixture library, analyze, and check that the Overview shows the right headline and the meters the right zones. The behaviour itself is already covered at `Session` and `present`.

## Crate layout (agreed: workspace)

```text
crates/
├── tunelens/        engine + batch + session + present   (no UI dependencies)
├── tunelens-cli/    binary `tunelens`: inspect, audit       (clap)
└── tunelens-gui/    binary `tunelens-gui`                  (gpui)
tests/golden/, docs/, GLOSSARY.md stay at the root.
```

GPUI's heavy, platform-specific build stays out of `cargo test -p tunelens` and out of the CLI.

## Platforms

| | Windows | Linux | macOS |
|---|---|---|---|
| GPUI renderer | DirectX 11 | Vulkan (blade), Wayland or X11 | Metal |
| Build | here (verified) | WSL (Kali): needs `libxkbcommon`, `libwayland`, `libxcb`/`libx11`, `libvulkan`, `fontconfig` dev packages | **postponed** |
| Run | here | WSLg: **renders**, through X11 and Mesa's software Vulkan (llvmpipe); see phase 7 | **postponed** |

- **Portability rule while macOS waits:** no `cfg(windows)`-only behaviour outside small, named helpers, and no hard-coded paths or separators.
- **FFmpeg discovery for GUI launches.** Apps started from a launcher don't inherit the shell's PATH. `Toolchain::detect()` will also check next to the executable, then the usual places (`/usr/bin` and `/usr/local/bin` on Linux; `/opt/homebrew/bin` for macOS later). The GUI tells the user plainly when FFmpeg is missing and how to install it.

## Phases (each ends green and committed, on a branch)

0. **Spike (throwaway):** a GPUI window on Windows with text, a 10,000-row `uniform_list`, a `canvas` meter, `prompt_for_paths`, and a minimal text input adapted from `examples/input.rs`. Answers: does it render, how much code is the input, how fast are incremental builds.
1. **Workspace split.** Moves only, starting from `ui-redesign`; all 82 tests stay green. **Done:** the TUI, `main.rs`, `tests/app.rs` and the examples went to `tunelens-cli` (a lib `tunelens_cli` plus the `tunelens` binary, until phase 5); engine tests and the fixture recipes to `crates/tunelens/tests/`; `tests/golden/` and the generated fixtures stay at the root, reached via `CARGO_MANIFEST_DIR/../..`.
2. **`batch`**, test-first. **Done:** three tests at its interface, each mutation-checked.
3. **`Session`**, extracted from `app.rs`, with the race and cancel tests moved to its interface. **Done.**
4. **`present`**, test-first, seeded from the redesign. **Done.**
5. **CLI commands** (`inspect`, `audit`, `--json`, `--fail-on`); **delete the ratatui UI** and its dependencies (ratatui, crossterm), and remove the screenshot example. **Done**, plus `--color auto|always|never` (forcing colour made it testable, and pagers need it). `batch_bench` moved to the engine crate. ADR 0004 written. Reviewing real output found a bar-drawing bug the TUI also had: a level under 1/8 into a cell drew a zero-width glyph, so that bar came out one cell short.
6. **GPUI app, slice by slice:**
   - window and library list;
   - headline and meter bridge;
   - spectrum;
   - the other tabs;
   - open dialog and drag and drop;
   - filter;
   - export;
   - keyboard;
   - with smoke tests per slice.
   - **Done (2026-11-17):** slices 7–8. Export: an *Export…* button and `e` pick a folder, `Session::export` writes the JSON there, and the status line says where (or that nothing is analyzed yet). Keyboard: Up/Down move through the files the filter shows; `1`–`6` tabs; `/` filter; `r` analyze all; `e` export; `Ctrl/⌘+O` open folder; Esc clears the filter, then leaves it and cancels a batch. Single keys are bound to `Workspace && !TextInput` (GPUI's `!` checks the whole focus path), so they type normally in the filter; arrows and Ctrl+O work everywhere. The window focuses the workspace on open, or no key reaches it. 15 smoke tests; both guards mutation-checked. The export folder dialog is untested headless, like the open dialogs.
   - **Progress (2026-11-16):** slices 1–6 done and committed (window and library list; headline and meter bridge; spectrum; the other tabs; dialogs, drag and drop, Analyze all/Cancel; filter with Esc). 9 smoke tests assert on drawn elements via `debug_selector`. **Left:** export (slice 7), keyboard shortcuts (slice 8). Gotchas: GPUI never clears debug bounds between frames, so check each new state in a fresh window; the test platform has no file dialog, and `ExternalPaths` can't be built outside GPUI, so the dialogs were verified in the real app and drag and drop is untested.
7. **Linux in WSL:** install the dev packages, build, run the tests, and try the GUI under WSLg.
   - **Done (2026-11-17), Kali rolling, Rust 1.100.** Packages: `build-essential pkg-config cmake clang git ffmpeg libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libx11-dev libx11-xcb-dev libvulkan-dev libvulkan1 mesa-vulkan-drivers vulkan-tools libfontconfig-dev libfreetype-dev libasound2-dev libssl-dev libzstd-dev`. Clean debug build of the workspace about 3 min, in a clone on the Linux filesystem (not `/mnt/d`).
   - **Build fix:** gpui 0.2.2 pulls in `xattr 0.2.3` (via `zed-async-tar`), which reads `libc::ENOATTR`; libc **0.2.190** removed it on Linux. Bisected: 0.2.189 builds. `tunelens-gui` carries a Linux-only `libc = "0.2, <0.2.190"` bound until gpui moves on.
   - **Tests:** everything passes except three in `tests/report.rs`, and only because Kali's FFmpeg is **8.1.2** while the golden files were made with **9.0**. Proof: run on the Windows-built (FFmpeg 9) fixtures, 14 of 15 pass, and the golden diff drops from 268 values to 22, all AAC decoding (FFmpeg 8 doesn't trim 256 frames of AAC padding; spectrum bands differ in the 6th decimal). The other two failures are encoder-side: `truncated.flac` is `tone.flac` cut at a fixed 65,000 bytes, and FFmpeg 8's FLAC is bigger (151 KB vs 129 KB), so less audio survives (0.77 s, test expects 0.94 ± 0.1); FFmpeg 8's AAC encoder peaks at −4.8 dBFS where the test allows −6.02 ± 0.5. **The golden test pins an FFmpeg version**, so it isn't a cross-platform check as it stands.
   - **GUI under WSLg:** GPUI's Wayland client panics at start (`wayland/client.rs:151`, `UnsupportedVersion`: it binds `xdg_wm_base` 2..=5, and WSLg's Weston offers less). With `WAYLAND_DISPLAY=` it takes the X11 path through XWayland and renders correctly: library, meters, spectrum, tabs, light theme. Vulkan is llvmpipe (no GPU passthrough to Vulkan in WSL). Launch: `WAYLAND_DISPLAY= ./target/debug/tunelens-gui PATH`.
8. **FFmpeg discovery** for GUI launches; packaging. **Scoped to Windows only (2026-11-25)**; Linux packaging waits with macOS.
   - **Decided:** a portable zip (no installer, no admin, nothing to sign); FFmpeg is **found, not bundled** (keeps the zip at ~6 MB and avoids shipping FFmpeg's GPL licence and a source offer).
   - **Done (2026-11-25):** `Toolchain::detect_in(exe_dir, env)` searches beside the exe, then PATH, then winget (`%LOCALAPPDATA%\Microsoft\WinGet\Links`, and `Packages\*ffmpeg*\*\bin`, where Gyan.FFmpeg actually lives, since winget adds that folder to PATH instead of linking), `%ProgramFiles%\WinGet\Links`, Scoop shims and Chocolatey's bin. Unset variables add nothing, so elsewhere it's just PATH. Four tests; every search location was mutation-checked except the two `Links` folders. A missing FFmpeg now says `winget install Gyan.FFmpeg`. Release builds use `windows_subsystem = "windows"` (no console). `scripts/package-windows.ps1` builds `dist\TuneLens-<version>-windows-x64.zip` (GUI, CLI, README).
   - **Verified:** the zipped exes import only system DLLs (no MinGW runtime; `icuuc.dll` and `d3dcompiler_47.dll` ship with Windows 10 1903+). With FFmpeg off PATH, the packaged CLI and GUI found winget's FFmpeg 9.0 and measured. With it hidden everywhere, the GUI showed the install hint on the status line. The release build still uses GPUI's runtime shaders (no `fxc.exe` here).

**Later:** macOS (Metal build, `.app` bundle, signing). CI once there's a remote.

[ADR 0004](../adr/0004-gpui-desktop-app-and-cli-commands.md) records: GPUI for the desktop app (over egui, iced, Slint and Tauri) and the TUI's retirement in favour of CLI commands. GPUI's trade-offs: GPU-rendered, native and proven by Zed; but pre-1.0 with API churn, sparse widgets (no text input), thin docs and a heavy build.
