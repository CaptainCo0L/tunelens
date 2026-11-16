---
status: accepted
---

# A GPUI desktop app, and CLI commands instead of the terminal UI

TuneLens's interactive interface moves from a ratatui terminal UI to a native desktop app built with GPUI (Zed's GPU-rendered UI framework). The terminal keeps non-interactive commands, `tunelens inspect` and `tunelens audit`, for scripts and quick checks. This was the owner's choice; the plan is `docs/plans/gui-gpui.md`.

## Why a GUI

A library inspector benefits from what a terminal can't do well: a native folder picker, drag and drop, vector-drawn meters and spectrum, and mouse selection across tens of thousands of rows. The terminal UI drew its meter bridge in eighth-cell block glyphs; a GUI draws it exactly.

## Why GPUI

Considered: egui, iced, Slint, Tauri.

- **GPUI:** native and GPU-rendered (DirectX 11 on Windows, Vulkan on Linux, Metal on macOS), proven by Zed, plain Rust with no second language or web view. Phase 0 verified on this machine that a window renders text, a 10,000-row virtualised list, canvas meters and the native folder dialog.
- **egui:** immediate mode is quick to start, but its look is hard to make feel native, and every frame redraws everything.
- **iced:** a solid Elm-style architecture, but less proven for large virtualised lists.
- **Slint:** a separate markup language and licence terms to track.
- **Tauri:** a web view and a second stack (HTML/JS) for what is a native data viewer.

## Trade-offs accepted

- **Pre-1.0 with API churn** (0.2.2 at adoption). Kept contained: the GUI crate only draws `present`'s view data and drives `Session`; neither knows GPUI.
- **Sparse widgets: no text input.** The filter box uses GPUI's own `examples/input.rs` (~600 lines, Apache-2.0), kept as an attributed module.
- **Thin docs**, so its examples and Zed's source are the reference.
- **A heavy build:** 5 minutes from clean, but 7 s incremental. Release builds on Windows need the Windows SDK's `fxc.exe`, or a profile override that compiles shaders at runtime (see the plan).

## Why CLI commands instead of keeping the terminal UI

Two interactive front ends would double every UI change. Once the GUI exists, the terminal's real jobs are scripting and quick checks, which commands do better: `inspect` prints a file's headline, meters and observations; `audit` summarises a library on every core; `--json` gives machines the reports; `--fail-on` gives CI an exit code. Both commands print from the same `present` view data as the GUI, so the words match.

## Consequences

- ratatui and crossterm are gone. The TUI's presentation logic survives in `tunelens::present`, and its concurrency in `tunelens::session::Session`.
- `tunelens --json PATH` became `tunelens inspect --json PATH`, and `tunelens PATH` no longer opens an interface.
- macOS is postponed until a Mac or CI is available; the code stays portable.
- Supersedes the interface half of [ADR 0003](0003-rewrite-in-rust-with-ratatui.md); its Rust and lofty decisions stand.
