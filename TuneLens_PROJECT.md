# TuneLens — Project Specification

> A terminal-only application for inspecting music files, understanding their technical properties, analyzing decoded audio, and auditing music-library quality.

- **Project name:** TuneLens
- **Version:** 0.1.0 (unreleased)
- **Project type:** Terminal User Interface (TUI)
- **Primary language:** Python 3.12+
- **Target platforms:** Linux, Windows, macOS
- **Interface:** Keyboard-driven terminal application
- **Status:** v0.1 done; v0.2 analysis done (loudness, true peak, channels, silence, spectrum, cutoff); spectrogram view open. 129 tests, built test-first.

Companion documents:

- [`GLOSSARY.md`](GLOSSARY.md) defines the project's terms. This spec uses them exactly. When it says *observation*, *full-scale sample* or *problem*, it means the glossary definition.
- [`docs/adr/`](docs/adr/) records decisions that are hard to reverse.

---

## 1. Project Overview

TuneLens inspects audio files and audits music libraries. It shows what an audio file actually contains, not just what its filename, extension or advertised format claims.

It examines three areas:

1. **Container and stream properties**: container, codec, duration, bitrate and encoding details.
2. **Tags**: common and raw tags, artwork and lyrics.
3. **Decoded audio**: sample peak, RMS level, full-scale samples, spectral distribution.

TuneLens keeps **measurements** (deterministic, labelled values) separate from **observations** (heuristic interpretations with stated limitations). A high bitrate, high sample rate or lossless codec does not prove that the original recording was high quality.

## 2. Goals

### Primary goals

- Provide a modern, keyboard-first terminal interface.
- Inspect individual audio files and whole libraries.
- Display container and stream properties and all embedded tags.
- Analyze decoded audio without modifying the source file.
- Report missing tags and suspicious technical characteristics as observations.
- Export reports in machine-readable formats.
- Work entirely locally, with no web service or account.

### Non-goals for the initial release

- Playing music.
- Editing tags or modifying audio files.
- Streaming or downloading music.
- Determining the provenance of a recording.
- A quality score of any kind (see [ADR 0001](docs/adr/0001-observations-not-a-quality-score.md)).

## 3. Technology Stack

| Layer | Technology | Responsibility |
|---|---|---|
| Language | Python 3.12+ | Application logic |
| TUI framework | Textual | Layout, navigation, tables, panels, workers |
| Terminal rendering | Rich | Styled terminal output |
| Tags | Mutagen | ID3, FLAC, MP4, Vorbis, APE tags; artwork; MP3 bitrate mode |
| Stream properties | FFprobe (subprocess) | Container, codec, stream and format properties |
| Decoding | FFmpeg (subprocess) | Decode any supported codec to PCM for measurement |
| Numerical processing | NumPy | Chunked sample processing |
| Signal processing | SciPy | FFT, spectrogram, resampling for true peak |
| Testing | Pytest | Unit and integration tests |
| Linting / formatting | Ruff | Lint and format |
| Packaging | PyInstaller | Optional standalone executable |

FFmpeg and FFprobe run as subprocesses rather than in-process bindings, so that a malformed file can be timed out and killed. Mutagen is kept alongside them because it exposes raw frames and artwork. Rationale and rejected options: [ADR 0002](docs/adr/0002-ffmpeg-as-subprocess-plus-mutagen.md).

## 4. Supported Audio Formats

Initial targets: MP3, FLAC, WAV, AIFF/AIF, M4A (AAC and ALAC), raw AAC (ADTS), Ogg Vorbis, Opus, WavPack, Monkey's Audio (APE).

Tags are read through one Mutagen parse with explicit key maps (ID3 frames, MP4 atoms, Vorbis/APEv2 names), not Mutagen's "easy" views, which exist for ID3 only in MP3. FFprobe fills any common tag Mutagen did not provide, length-bounded like every tag (this covers RIFF INFO chunks in WAV, the format FFmpeg itself writes and Mutagen cannot read). Raw entries from FFprobe are prefixed `ffprobe:`.

Support is **capability-based**. FFprobe decides the container from file content. The extension is only used to decide which files a scan picks up. If a tool can't parse a file, the report records a problem and the app carries on.

## 5. Functional Requirements

### 5.1 Library and file browsing

- Open a single audio file.
- Scan a library recursively for files with supported extensions.
- Display filename, extension, size and per-file status (`pending`, `inspected`, `analyzed`, `problem`).
- Select a file from a keyboard-navigable table.
- Filter and search the scanned library.
- Handle inaccessible, corrupt and unsupported files by recording a problem. Never crash.

### 5.2 Container and stream properties

Display the following where available. **Unknown is `null`; never guess.** In particular, never infer bit depth or bitrate from the extension.

| Property | Description |
|---|---|
| Container | Detected from content, not the extension |
| Extension mismatch | Whether the extension disagrees with the detected container |
| Codec | Audio codec identifier |
| Codec profile | Profile or variant (e.g. AAC-LC, HE-AAC) |
| Duration | Playback duration in seconds |
| Stream bitrate | Bitrate of the audio stream |
| Container bitrate | Overall bitrate from file size ÷ duration; often the only figure for FLAC |
| Bitrate mode | CBR, VBR, ABR or unknown (from Mutagen for MP3; otherwise usually unknown) |
| Sample rate | Hz |
| Bit depth | Source bit depth for PCM and lossless codecs. **Always `null` for lossy codecs**: they have no inherent bit depth |
| Sample format | The decoder's sample representation (e.g. `s16`, `fltp`). Not the same as bit depth |
| Channels | Count |
| Channel layout | Mono, stereo, 5.1, … |
| Encoder | Encoder tag or reported encoder |
| File size | Bytes and human-readable |
| Audio stream count | If more than one, the first audio stream is analyzed and the count is shown |

> **Gotcha (verified with FFmpeg 9.0):** FFmpeg **exits 0 on damaged audio**. It conceals bad frames and only logs `Decoding error: Invalid data…` to stderr. TuneLens keeps the measurements and records a `decode` problem whenever the decoder logs anything at `-v error`. `-xerror` would make it fail instead, but would discard the measurements.

> **Gotcha:** Mutagen's `File()` scores parsers partly by extension, so an MP3 named `.flac` goes to the FLAC parser and fails. Choose the Mutagen parser from the container FFprobe detected.

> **Gotcha:** FFprobe reports embedded artwork as a *video* stream with `disposition.attached_pic = 1`. Exclude these when choosing the audio stream. They are artwork, not streams to analyze.

### 5.3 Tags

Common tags: title, artist, album, album artist, genre, release date/year, track number/total, disc number/total, composer, conductor, publisher/label, copyright, comment, lyrics, ReplayGain (track/album gain and peak), encoder/software.

Every raw tag frame is also available, including fields outside the common list.

Artwork: report presence, picture type (front cover, back, …), MIME type and pixel dimensions where available. The initial release does not render artwork.

### 5.4 Signal analysis

Signal analysis works on decoded audio, streamed in chunks, and never modifies the source file.

**Initial measurements (v0.1)**, all per channel and overall:

| Measurement | Definition |
|---|---|
| Sample peak (dBFS) | `20·log10(max|x|)`, with full scale = 1.0 |
| RMS level (dBFS) | `20·log10(sqrt(mean(x²)))`, **unweighted, not sine-referenced**. A full-scale sine therefore reads −3.01 dBFS. State this in the UI and the report, because AES17 meters add +3.01 dB |
| Crest factor (dB) | Sample peak − RMS level |
| Full-scale samples | Count and percentage of samples with `|x| ≥` the full-scale threshold (default −0.1 dBFS, recorded in the report) |
| Longest full-scale run | Longest run of consecutive full-scale samples on one channel **at the same rail** (+1 → −1 starts a new run) |
| Decoded sample count | Frames actually decoded, compared with the frames expected from the duration (rule `file.decoded_length_mismatch`) |
| DC offset | Per-channel mean, linear (full scale = 1) |
| Channel balance | Stereo only: left RMS − right RMS, dB |
| Stereo correlation | Stereo only: Pearson correlation of left and right, −1…1; none if a side is flat |
| Integrated loudness, loudness range, true peak | FFmpeg `ebur128` (EBU R128 / BS.1770, 4× oversampled true peak), run in the same decode pass. Reported to 0.1 dB, FFmpeg's summary precision. Integrated loudness is null below the −70 LUFS absolute gate |
| Leading, trailing, longest inner silence | 10 ms windows; a window is silent when every sample on every channel is below −60 dBFS. A wholly silent file is all leading silence |
| Spectrum | Mono mix, Hann-windowed 8,192-point FFT blocks, averaged; reported as third-octave band levels (base-2 centres, 24.8 Hz–20.2 kHz) in dBFS RMS, so the bands sum to the RMS level |
| Spectral cutoff (estimate) | Highest frequency within 30 dB of the 1–5 kHz median level (100 Hz smoothing); none when that is within 5% of Nyquist |
| Analysis sample rate | Rate of the decoded audio (no resampling for level measurements) |

**Planned (v0.2+):** FFT spectrum, spectrogram, frequency-band energy, high-frequency cutoff estimate, channel correlation and balance, DC offset, silence detection, and **true peak and integrated loudness (EBU R128 / ITU-R BS.1770)**. Use FFmpeg's `ebur128=peak=true` filter rather than a home-grown implementation.

**Sample peak is not true peak.** Never write "peak" without qualifying it.

### 5.5 Observations

TuneLens gives observations, not scores ([ADR 0001](docs/adr/0001-observations-not-a-quality-score.md)). Each observation comes from a named **rule** and contains:

1. `rule`: stable identifier, e.g. `lossy.low_bitrate`.
2. `observed`: the value(s) that triggered it.
3. `why_it_matters`: one sentence.
4. `limitations`: what it cannot establish.
5. `severity`: `info`, `warning`, or `null`. Only `warning` when the measurement is unambiguous.

Initial rules:

| Rule | Triggers when | Max severity |
|---|---|---|
| `lossy.low_bitrate` | Lossy codec below a per-codec threshold (e.g. MP3 < 192 kb/s, Opus < 96 kb/s) | info |
| `stream.low_sample_rate` | Sample rate < 44.1 kHz | info |
| `lossless.high_resolution` | Lossless codec with > 48 kHz or > 16-bit | info |
| `lossy.high_sample_rate` | Lossy codec at > 48 kHz | info |
| `file.extension_mismatch` | Extension disagrees with detected container | warning |
| `tags.missing_common` | Title, artist or album missing | info |
| `tags.no_artwork` | No embedded artwork | info |
| `signal.full_scale_runs` | Longest same-rail full-scale run ≥ N samples (default 4) | warning |
| `file.decoded_length_mismatch` | Decoded length differs from declared duration by > max(0.25 s, 1%) (truncated file) | warning |
| `signal.true_peak_over` | True peak > 0 dBTP (inter-sample overs) | warning |
| `signal.dc_offset` | Any channel's DC offset beyond ±0.01 (−40 dBFS) | info |
| `signal.negative_correlation` | Stereo correlation < 0 | info |
| `signal.mono_as_stereo` | Correlation ≥ 0.999 and balance within 0.1 dB | info |
| `signal.spectral_cutoff` | **Lossless files only** (lossy encoders low-pass by design): a spectral cutoff below Nyquist | info, never higher |
| `signal.silent` | The whole file is below the silence threshold | warning |

A spectral cutoff can come from mastering, recording equipment, source material or processing. Never call a file "fake lossless" on spectral evidence. A lossy-to-lossless transcode cannot always be proven from the final file.

### 5.6 Reports and export

| Format | Scope | Version |
|---|---|---|
| JSON | One complete report per file; a library export is a JSON array | v0.1 |
| CSV | Library summary, one row per file | v0.3 |
| Markdown | Human-readable, per file | v0.3 |
| HTML | Optional | Future |

Every report includes the schema version, TuneLens version, generation timestamp (UTC, ISO 8601), file path, measurements and their settings, observations, problems, and tool versions (§8).

## 6. TUI Design

Clean, compact, keyboard-driven.

### Main screen

```text
┌─────────────────────────────── TUNELENS ───────────────────────────────┐
│ Music Library Inspector                              [?] Help          │
├────────────────────────────────────────────────────────────────────────┤
│ Library: /music                              1,204 files · 3 problems  │
├──────────────────────────────┬─────────────────────────────────────────┤
│ LIBRARY                      │ SELECTED FILE                           │
│                              │                                         │
│ ✓ 01 Example Track.flac      │ Title:        Example Track             │
│ ✓ 02 Another Track.flac      │ Artist:       Example Artist            │
│ ! 03 Broken File.mp3         │ Album:        Example Album             │
│ · 04 Not Yet Analyzed.m4a    │                                         │
│                              │ Container:    FLAC                      │
│                              │ Sample rate:  96 kHz                    │
│                              │ Bit depth:    24-bit                    │
│                              │ Channels:     2 (stereo)                │
│                              │ Duration:     04:32                     │
├──────────────────────────────┴─────────────────────────────────────────┤
│ [1] Overview [2] Tags [3] Signal [4] Observations [5] Raw [6] Audit    │
├────────────────────────────────────────────────────────────────────────┤
│ Analyzing 212/1204 · 03 Broken File.mp3                    Esc: Cancel │
│ O Open  D Library  R Analyze  E Export  / Filter  ? Help  Q Quit       │
└────────────────────────────────────────────────────────────────────────┘
```

### Tabs

1. **Overview**: file summary and core stream properties.
2. **Tags**: common tags, artwork and lyrics.
3. **Signal**: measurements; spectrum/spectrogram from v0.2.
4. **Observations**: observations and their limitations, plus any problems.
5. **Raw Tags**: every tag frame as stored.
6. **Audit**: library-wide results, filters and aggregate statistics.

### Interaction principles

- Keyboard-first; every action has a key shown in the footer.
- Analysis runs in Textual workers; the UI never blocks.
- Batch analysis shows progress and can be cancelled with `Esc`.
- Problems are shown in place, with what failed and what still worked.
- No destructive actions in the initial release.
- The UI only renders reports; it computes nothing (§7).

## 7. Architecture

The design aims for a few **deep modules**: small interfaces with a lot of behaviour behind them. The UI should need to learn *one* call per file, not nine.

### Layout

```text
tunelens/
├── __main__.py        CLI entry: parse args, launch app
├── app.py             Textual App: screens, bindings, workers
├── ui/                Screens and widgets. Renders Reports; no analysis logic
│
├── report.py          Report model + build_report()  ← the UI's one entry point
├── library.py         scan()
├── toolchain.py       Toolchain: locate tools, versions, run with timeout
├── inspection/        inspect(): path → Inspection
│   ├── tags.py          Mutagen reading (internal)
│   ├── streams.py       FFprobe JSON parsing (internal)
│   └── reconcile.py     merge the two sources (internal)
├── decoding.py        decode(): path → SampleStream   ← the real seam
├── measurement/       measure(): SampleStream → SignalMeasurements
│   ├── levels.py        peak, RMS, crest, full-scale (internal)
│   └── spectrum.py      FFT, spectrogram, cutoff (v0.2, internal)
├── assessment.py      assess(): Report → list[Observation]; rules table
└── export.py          to_json / to_csv / to_markdown
```

(`measurement/` is not named `signal/`, which would shadow the standard-library `signal` module.)

### Module interfaces

| Module | Interface | Hides | Tested through |
|---|---|---|---|
| `report` | `build_report(path, toolchain, settings, cancel) -> Report` | Ordering of inspect → decode → measure → assess; turning each stage's failure into a problem while later stages still run | Fixture files, end to end |
| `library` | `scan(root) -> Iterator[Path]`, lazy | Recursion, extension filter, permission errors, symlink loops | A temp directory tree |
| `toolchain` | `Toolchain.detect() -> Toolchain`; `.versions`; `.run(args, timeout) -> ToolResult` | PATH lookup, Windows `.exe`, argument arrays (never a shell), timeout + kill, stderr capture | Real tools; tests skip when absent |
| `inspection` | `inspect(path, toolchain) -> Inspection` (never raises for a bad file) | Mutagen parser chosen by detected container, FFprobe JSON, attached-pic filtering, which source wins, bitrate-mode detection | Generated fixture files |
| `decoding` | `decode(path, toolchain, *, sample_rate, channels, timeout, cancel) -> Decoded` (`.stream` plus `.messages`, the decoder's stderr, complete once the stream is read) | FFmpeg arguments, raw `f32le` pipe reading, chunking, kill on timeout or cancel | Through `build_report()` |
| `measurement` | `measure(stream, settings) -> SignalMeasurements` | Chunked accumulation, per-channel stats, dB conversion and `-inf` for silence | Synthetic NumPy streams (no files) |
| `assessment` | `assess(inspection, signal, rules=DEFAULT_RULES) -> list[Observation]` (takes the evidence, not a Report, because a Report contains the observations) | Every rule and its thresholds | Hand-built evidence, table-driven |
| `export` | `to_json(report)`, `to_csv(reports)`, `to_markdown(report) -> str` | Serialisation, escaping untrusted tag text, schema version | Golden files |

`SampleStream` is `sample_rate`, `channels` and an iterator of `float32` arrays shaped `(frames, channels)`. It is the seam between decoding and measurement, and it has **two real adapters**: FFmpeg in production, and arrays generated in memory in tests. This is the only seam in the design that needs a stand-in. Every other module is tested against its real dependency.

### Rules

- The UI calls `scan()`, `build_report()` and `export.*` only. It never imports `inspection`, `decoding` or `measurement`.
- Every module receives a `Toolchain`; none of them locates tools itself. Missing FFmpeg becomes a problem in the report, not an exception.
- Pure modules (`measurement`, `assessment`, `export`) do no I/O.
- Test at each module's interface. A test that reaches into an internal file (`levels.py`, `reconcile.py`) is testing past the interface.

## 8. Report Schema

Reports use a stable, versioned structure. Absent information is `null`, and the reason appears in `problems`. **Unknown is not the same as missing:** `tags.artwork` is `null` when FFprobe couldn't read the file and `[]` when it read it and found none, and `tags.read` is `false` when no tool could read the tags. Rules such as `tags.no_artwork` and `tags.missing_common` fire only on known absence. Illustrative example:

```json
{
  "schema_version": "1.1",
  "tunelens_version": "0.1.0",
  "generated_at": "2026-11-16T14:03:22Z",
  "tools": { "ffprobe": "7.1", "ffmpeg": "7.1", "mutagen": "1.47.0" },
  "file": {
    "path": "/music/example.flac",
    "name": "example.flac",
    "size_bytes": 42000000,
    "extension_mismatch": false
  },
  "audio": {
    "container": "flac",
    "codec": "flac",
    "lossless": true,
    "duration_seconds": 272.4,
    "stream_bitrate_bps": null,
    "container_bitrate_bps": 1233480,
    "bitrate_mode": null,
    "sample_rate_hz": 96000,
    "bit_depth": 24,
    "sample_format": "s32",
    "channels": 2,
    "channel_layout": "stereo",
    "audio_stream_count": 1
  },
  "tags": {
    "common": { "title": "Example Track", "artist": "Example Artist", "album": "Example Album", "genre": "Electronic" },
    "raw": { "TITLE": ["Example Track"], "ARTIST": ["Example Artist"] },
    "artwork": [ { "type": "front_cover", "mime": "image/jpeg", "width": 1200, "height": 1200 } ]
  },
  "signal": {
    "settings": { "full_scale_threshold_dbfs": -0.1, "rms_reference": "unweighted, full-scale square = 0 dBFS" },
    "decoded_frames": 26150400,
    "sample_peak_dbfs": -0.2,
    "rms_dbfs": -14.5,
    "crest_factor_db": 14.3,
    "full_scale_samples": 0,
    "longest_full_scale_run": 0
  },
  "observations": [
    {
      "rule": "lossless.high_resolution",
      "observed": { "sample_rate_hz": 96000, "bit_depth": 24 },
      "why_it_matters": "High-resolution parameters are often marketed as higher quality.",
      "limitations": ["Encoding parameters do not establish the resolution of the source recording."],
      "severity": "info"
    }
  ],
  "problems": []
}
```

A problem looks like `{ "stage": "decode", "message": "ffmpeg exited with code 1", "detail": "<stderr tail>" }`. `stage` is one of `scan`, `inspect`, `decode`, `measure`, `assess`, `toolchain`.

Non-finite levels (digital silence) are exported as the strings `"-inf"`/`"inf"`, because JSON has no infinity and Python's default `-Infinity` output is invalid JSON.

Changing a field's meaning or removing it bumps the `schema_version` major. Adding a field bumps the minor.

## 9. Testing

- **Fixtures are generated, never committed music.** `tests/conftest.py` builds them on the first test run into `tests/fixtures/generated/` (git-ignored), using FFmpeg's `lavfi` sources. Delete `.complete` there to rebuild. Edge cases:
  - a FLAC with damaged frames (probes fine, decodes with concealment);
  - a non-audio file with an `.mp3` extension;
  - an MP3 renamed to `.flac` (extension mismatch);
  - a file with artwork (attached-pic stream) and one without;
  - a hard-clipped sine (full-scale runs);
  - pure digital silence (RMS = `-inf`).
- **Measurement oracles are exact.** A 1 kHz sine at amplitude 0.5 must give a sample peak of −6.02 dBFS, RMS of −9.03 dBFS and a crest factor of 3.01 dB (±0.01). These run on synthetic `SampleStream`s with no files involved.
- **Tool-dependent tests** are marked `@pytest.mark.ffmpeg` and skip cleanly when the toolchain is missing.
- **Assessment tests** are table-driven: a hand-built report goes in, the expected rule IDs come out.

## 10. Performance and Reliability

- Decoding and analysis run in background workers; batch analysis is cancellable between and *within* files (the decode pipe is closed).
- Decode in chunks; never hold a whole file's samples in memory for level measurements.
- Every subprocess has a timeout (defaults: probe 15 s, decode scaled to duration) and is killed on expiry.
- Capture stderr and keep the tail in the problem's `detail`.
- Cache scan results only when invalidation is reliable (path + size + mtime at minimum).
- Source files are opened read-only.
- Show per-file status and overall progress.

## 11. Security and Privacy

- Process files locally; never upload audio or tags.
- Treat all tag text as untrusted: escape it for Rich markup (`[`/`]`) in the UI and for CSV/Markdown on export.
- Pass subprocess arguments as lists, never shell strings. Never build commands from tag content.
- Prefix file paths passed to FFmpeg with `file:` so a filename beginning with `-` or containing `:` cannot be read as an option or protocol.
- Never write to source files.
- Sanitize export filenames and paths.
- Bound resource use on malformed files: subprocess timeouts, a cap on raw tag sizes held in a report, a cap on artwork bytes read.

## 12. Development Roadmap

### v0.1 — Foundation

- [x] Project scaffolding (`pyproject.toml` via uv, Ruff, Pytest).
- [x] `toolchain`: detect FFmpeg/FFprobe and versions; run with timeout.
- [x] Fixture generation (in `tests/conftest.py`).
- [x] `library.scan()` (untested by agreement: low risk).
- [x] `inspection.inspect()`: FFprobe + Mutagen.
- [x] `decoding.decode()` and `measurement.measure()` (v0.1 measurements).
- [x] `assessment` with the initial rule table.
- [x] `report.build_report()`, JSON export, and `tunelens --json PATH` CLI.
- [x] Textual UI: library table, all six tabs, filter, batch analyze with cancel, export.
- [x] Problems surfaced for every failure path in the fixture set.
- [x] Fixtures for M4A (AAC, ALAC), raw AAC, Ogg Vorbis, Opus, WavPack, AIFF, tagged WAV.
- [ ] APE fixture: FFmpeg can decode Monkey's Audio but has no encoder; needs a real `.ape` file or the `mac` tool.
- [x] Truncation check: decoded vs declared length (replaces FFprobe-vs-Mutagen duration reconciliation, for which no reproducible disagreement could be generated).
- [ ] Mid-file cancellation test (currently only pre-cancelled is tested).

### v0.2 — Advanced signal analysis

- [x] FFT spectrum (third-octave bars in the Signal tab).
- [ ] Spectrogram view.
- [x] Spectral cutoff estimate (`info` only, lossless files only).
- [x] DC offset, channel correlation/balance (+ rules).
- [x] Silence detection (+ `signal.silent`).
- [x] True peak and integrated loudness via `ebur128`, in the same decode pass (+ `signal.true_peak_over`).
- [ ] Setting to skip true peak: its 4× oversampling makes decoding ~4.5× slower (0.94 s vs 0.21 s for a 5-min FLAC).

### v0.3 — Library auditing

- [ ] Audit tab: aggregate statistics, filters, search.
- [ ] Missing-tags summary; codec / sample-rate / bitrate distribution.
- [ ] Exact duplicate detection by content hash.
- [ ] CSV and Markdown export.

### v0.4 — Reporting

- [ ] Configurable rule thresholds.
- [ ] Side-by-side comparison of two files.
- [ ] Schema frozen at 1.x with a published JSON Schema.

### v1.0 — Stable release

- [ ] Cross-platform CI (Linux, Windows, macOS).
- [ ] Performance profiling on a 10,000-file library.
- [ ] Documentation and examples.
- [ ] Packaged releases.
- [ ] Accessibility and terminal-compatibility review (no-colour mode, narrow terminals).

## 13. Installation and Development

### Requirements

- Python 3.12 or newer.
- FFmpeg and FFprobe on PATH. Without them TuneLens still shows tags, and reports a problem for everything else.
- A terminal with Unicode support.

### Setup

```bash
python -m venv .venv

# Linux/macOS
source .venv/bin/activate

# Windows PowerShell
.venv\Scripts\Activate.ps1

python -m pip install -e ".[dev]"
python scripts/make_fixtures.py
```

### Run

```bash
tunelens [PATH]
# or
python -m tunelens [PATH]
# or, without the UI:
tunelens --json PATH...
```

`--json` prints one object when given a single file, and an array otherwise (even for a folder holding one file), so the output's shape depends only on the arguments. A missing path, or paths with no supported audio, is an error (exit code 2), not an empty result.

### Checks

```bash
pytest
ruff check .
ruff format --check .
ffmpeg -version
ffprobe -version
```

## 14. Acceptance Criteria

A release is ready when:

- The application launches in a terminal without opening a browser or GUI.
- Every file in the fixture set produces a report: either complete, or with problems explaining what's missing.
- Stream properties match FFprobe's output for every fixture.
- Source files are byte-identical before and after analysis (checked by hash in tests).
- The measurement oracles in §9 pass.
- A 1,000-file batch scan keeps the UI responsive and can be cancelled.
- Exported JSON validates against the schema and includes `schema_version` and tool versions.
- Every observation states its evidence and limitations.

## 15. Key Design Decisions

1. **TUI only.** Textual is the sole interface.
2. **Local-first.** No network service for any core feature.
3. **Observations, not scores.** [ADR 0001](docs/adr/0001-observations-not-a-quality-score.md).
4. **FFmpeg as subprocess, Mutagen for tags.** [ADR 0002](docs/adr/0002-ffmpeg-as-subprocess-plus-mutagen.md).
5. **Read-only.** Source files are never modified.
6. **Deep modules, one UI entry point.** The UI calls `build_report()`; analysis stays out of the UI (§7).
7. **Graceful capability detection.** A missing tool or unsupported codec becomes a problem in the report, never a crash.

## 16. Future Ideas

- Compare two encodings of the same track.
- Near-duplicate detection (acoustic fingerprinting).
- ReplayGain verification against measured loudness.
- Album-level consistency reports (mixed sample rates, missing tracks, inconsistent tags).
- Optional plugin rules for `assessment`.

## 17. References

- [Textual](https://textual.textualize.io/) · [Rich](https://rich.readthedocs.io/) · [Mutagen](https://mutagen.readthedocs.io/)
- [FFmpeg](https://ffmpeg.org/documentation.html) · [FFmpeg `ebur128` filter](https://ffmpeg.org/ffmpeg-filters.html#ebur128-1)
- [ITU-R BS.1770](https://www.itu.int/rec/R-REC-BS.1770) (loudness and true peak) · [EBU R 128](https://tech.ebu.ch/publications/r128)
- [NumPy](https://numpy.org/doc/) · [SciPy](https://docs.scipy.org/doc/scipy/) · [Pytest](https://docs.pytest.org/)

---

**Project principle:** TuneLens tells users what can be measured, explains what those measurements may indicate, and is honest about what cannot be determined from an audio file alone.
