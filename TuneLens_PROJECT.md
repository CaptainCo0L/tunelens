# TuneLens — Project Specification

> A desktop app and command-line tool for inspecting music files, understanding their technical properties, analyzing decoded audio, and auditing music-library quality.

- **Project name:** TuneLens
- **Version:** 0.2.0 (unreleased)
- **Project type:** Desktop app (GPUI, in progress) and command-line tool
- **Primary language:** Rust (edition 2024). Rewritten from Python; see [ADR 0003](docs/adr/0003-rewrite-in-rust-with-ratatui.md).
- **Target platforms:** Linux, Windows, macOS
- **Interface:** `tunelens inspect` / `tunelens audit` commands now; a GPUI desktop app is being built ([ADR 0004](docs/adr/0004-gpui-desktop-app-and-cli-commands.md), [plan](docs/plans/gui-gpui.md)).
- **Status:** v0.2 analysis complete in Rust, matching the Python version's reports on every fixture (`tests/golden/`). The terminal UI is retired in favour of CLI commands; the desktop app is next. Spectrogram view open. 103 tests, built test-first.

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

- Provide a native desktop interface, keyboard- and mouse-friendly, and command-line commands for scripts.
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
| Language | Rust | Application logic |
| Desktop app | GPUI (in progress) | Windows, library list, report tabs, meters and spectrum drawn on the GPU |
| Command line | clap | `inspect` and `audit` subcommands, help, argument errors |
| Tags | lofty | ID3, FLAC, MP4, Vorbis, APE, RIFF INFO tags |
| Stream properties | FFprobe (subprocess) | Container, codec, stream and format properties, artwork |
| Decoding, loudness, true peak | FFmpeg (subprocess, `ebur128` in the same pass) | Decode any supported codec to PCM for measurement |
| FFT | rustfft | Spectrum and cutoff estimate |
| JSON | serde / serde_json | Reports |
| Testing | `cargo test` | Unit, integration and reference-comparison tests |
| Lint / format | clippy, rustfmt | |

FFmpeg and FFprobe run as subprocesses rather than in-process bindings, so that a malformed file can be timed out and killed ([ADR 0002](docs/adr/0002-ffmpeg-as-subprocess-plus-mutagen.md); still true after the rewrite). lofty replaced Mutagen in the Rust rewrite ([ADR 0003](docs/adr/0003-rewrite-in-rust-with-ratatui.md)).

> **Gotcha:** lofty's `read_from_path` picks its parser from the **extension**, the same flaw Mutagen had. Always probe content: `Probe::open(path)?.guess_file_type()?.read()`.
>
> **Gotcha:** `serde_json` silently writes infinite floats as `null`, which would turn silence's "−∞ dBFS" into "unknown". Level fields are exported as the strings `"-inf"`/`"inf"`.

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

## 6. Interface Design

Built around the vocabulary of studio hardware: a meter bridge and a spectrum analyser, not a form of key/value rows. What every front end says, and in which tone, comes from one module, `present` (§7); each front end only decides how it looks.

### Visual language

- **Colour encodes level and state only.** Teal `#4FB3A9` is signal within range; amber `#E3B341` is near full scale (−6 to 0 dBFS) or a warning; red `#E5534B` is over full scale or a problem. Labels are grey `#8A8F98`, rules `#3A3F47`, the selection `#2D4F67`. `present` names these as tones (`Signal`, `Caution`, `Over`, `Mute`); each front end maps them to colours.
- **Values carry the weight, labels stay quiet.** Bold is for the file name and values; labels are grey; everything is sentence case. Severities are coloured words (`warning`, `info`, `problem`), not capitalised badges.
- **One bold element: the meter bridge.** Sample peak, true peak, RMS and integrated loudness share one dBFS scale with safe/near/over zones, coloured cell by cell. A true peak past 0 turns red exactly where it goes over, beside a sample peak that stops at 0: the spec's "sample peak is not true peak" made visible.
- **The spectrum shows its wall.** Third-octave bands drawn as columns over a frequency axis; when content stops early, an amber marker runs down the band where it stops.
- **Plain language first, IDs second.** Observations are titled for a listener ("Clipping", "Mono stored as stereo"); the rule ID stays alongside, quieter, for reports and search.
- **No placeholders as content.** A file with no readable audio says so in one sentence instead of a row of dashes; empty states say what to do next.

### Command line

```text
$ tunelens inspect clipped.wav
clipped.wav
PCM   16-bit   48 kHz   mono   00:01.00   768 kb/s

Levels
                -48    -36      -24 -18 -12  -6   0
  Sample peak   █████████████████████████████████▉··  0.00 dBFS
  True peak     █████████████████████████████████▉··  0.0 dBTP
  RMS           ████████████████████████████████▊│··  -1.54 dBFS
  Loudness      ████████████████████████████████▉│··  -1.4 LUFS
  Crest factor 1.5 dB    Loudness range 0.0 LU    Full-scale run 13

Spectrum
  Content reaches the format's 24 kHz limit.

Observations
  warning  Clipping                         signal.full_scale_runs
  info     Title, artist or album missing   tags.missing_common
  info     No embedded artwork              tags.no_artwork
```

| Command | Output |
|---|---|
| `tunelens inspect PATH...` | Per file: headline, set tags, meters, spectrum note, observations. Folders are searched. |
| `tunelens audit DIR` | Counts by codec, sample rate and observation, then the files that need attention (`▲` warning, `!` problem). Analyzes on every core, with progress on stderr when it's a terminal. |
| `--json` | Reports instead: `inspect` prints an object for a single file argument and an array otherwise; `audit` always an array. |
| `--fail-on warning\|problem` | Exit code 1 when any file reaches that level, for scripts and CI. |
| `--color auto\|always\|never` | `auto` colours only a terminal, and honours `NO_COLOR`. |

Exit codes: 0 done, 1 `--fail-on` reached, 2 bad arguments, a missing path, or no supported audio. Tag values and file names pass through `format::clean`, so control characters show as `�` instead of reaching the terminal.

### Desktop app (in progress)

A GPUI window: the library list on the left (marker, name, codec, rate; filterable), the report tabs on the right, the meter bridge and spectrum drawn on the GPU. Open a folder or file from a native dialog, by dropping it on the window, or as `tunelens-gui PATH`. Library markers: `✓` nothing beyond info, `▲` has a warning, `!` has a problem (TuneLens couldn't read something). See [the plan](docs/plans/gui-gpui.md).

### Tabs (desktop app)

1. **Overview**: what the file is in one line, the meter bridge, the spectrum, and every observation by its plain-language title.
2. **Details**: every property and measurement, grouped (File, Stream, Levels, Channels, Silence, Spectrum, Decoding, Loudness).
3. **Tags**: common tags and artwork.
4. **Observations**: each observation with why it matters, what was seen, and its limitations; problems first.
5. **Raw tags**: every tag item under its format's own key name.
6. **Audit**: library-wide counts by codec, sample rate and observation.

### Interaction principles

- Keyboard and mouse both work throughout; every action has a key.
- Analysis runs on worker threads (one per CPU core for analyze-all); the UI never blocks.
- Batch analysis shows progress and can be cancelled.
- Problems are shown in place, with what failed and what still worked.
- No destructive actions in the initial release.
- The UI only renders reports; it computes nothing (§7).

## 7. Architecture

The design aims for a few **deep modules**: small interfaces with a lot of behaviour behind them. The UI should need to learn *one* call per file, not nine.

### Layout

A Cargo workspace. The engine crate has no UI dependencies; each front end is its own crate (see `docs/plans/gui-gpui.md`).

```text
crates/tunelens-cli/   binary `tunelens`
├── src/main.rs        `tunelens inspect` / `tunelens audit` (clap); exit codes
├── src/text.rs        plain-text adapter for `present`: meter bars, ANSI colour
└── tests/cli.rs       runs the binary (shares the engine's fixture recipes)
crates/tunelens/src/   the engine (library crate `tunelens`)
├── session.rs         Session: a library analyzed in the background  ← front ends' entry point
├── batch.rs           analyze_all(): many files on every core
├── report.rs          Report + build_report()  ← one file, end to end
├── library.rs         scan()
├── toolchain.rs       Toolchain: locate tools, versions, run with timeout
├── inspection/        inspect(): path → Inspection
│   ├── tags.rs          lofty reading, MP3 bitrate mode (internal)
│   └── streams.rs       FFprobe JSON parsing (internal)
├── decoding.rs        decode(): path → SampleStream + Outcome   ← the real seam
├── measurement/       measure(): SampleStream → SignalMeasurements
│   └── spectrum.rs      FFT bands and cutoff (internal)
├── assessment.rs      assess(): evidence → Vec<Observation>; rules table
├── export.rs          strict JSON
└── present/           a report as view data (words, numbers, tones) for any front end
    └── format.rs        value formatting; strips control characters
crates/tunelens/tests/
├── common/mod.rs      fixture recipes (FFmpeg lavfi), built on first use
└── measure.rs · inspect.rs · assess.rs · report.rs · batch.rs · session.rs · present.rs · toolchain.rs
tests/
├── golden/            the Python v0.2 reports: the reference
└── fixtures/generated/  built fixtures (gitignored), shared by every crate's tests
```

### Module interfaces

| Module | Interface | Hides | Tested through |
|---|---|---|---|
| `session` | `Session::new`, `open`, `focus`, `analyze_all`, `cancel`, `export`, `poll`, `files`, `report`, `status`, `busy`, `settings`, `set_true_peak` (applies to files analyzed afterwards) | Scan and analysis threads, the library generation guard, one batch at a time, file states, dropping stale results | Fixture libraries, driven like a front end |
| `batch` | `analyze_all(paths, toolchain, settings, workers, cancel, on_report)` | Worker threads, the shared queue, cancel mid-file | Fixtures: each path once, cancel, equal to `build_report()` |
| `report` | `build_report(path, toolchain, settings, cancel: Option<&AtomicBool>) -> Report` | Ordering of inspect → decode → measure → assess; turning each stage's failure into a problem while later stages still run | Fixture files, end to end, and against `tests/golden/` |
| `library` | `scan(root) -> impl Iterator<Item = PathBuf>`, lazy | Recursion, extension filter, unreadable entries, symlink loops | Untested by agreement (low risk) |
| `toolchain` | `Toolchain::detect()`; `.versions()`; `.run(exe, args, timeout) -> ToolResult` | PATH lookup, Windows `.exe`, argument arrays (never a shell), timeout + kill, stderr capture | Real tools; tests skip when absent |
| `inspection` | `inspect(path, toolchain) -> Inspection` (never fails for a bad file) | lofty content probing, FFprobe JSON, attached-pic filtering, FFprobe filling tags lofty lacks, MP3 bitrate mode | Generated fixture files |
| `decoding` | `decode(path, toolchain, rate, channels, timeout, true_peak, cancel) -> Result<Decoded, DecodeError>` (`.stream`, plus `.outcome`: error, decoder messages and loudness, complete once the stream is drained) | FFmpeg arguments and the `ebur128` branch, pipe reading, chunking, kill on timeout or cancel | Through `build_report()` |
| `measurement` | `measure(stream, &settings) -> SignalMeasurements` | One pass: levels, same-rail runs, channels, windowed silence, FFT bands, cutoff | Synthetic in-memory streams (no files) |
| `assessment` | `assess(&inspection, signal, loudness) -> Vec<Observation>` (takes the evidence, not a Report, because a Report contains the observations) | Every rule and its thresholds | Hand-built evidence, table-driven |
| `export` | `to_json(&report)`, `to_json_array(&[Report])`, `to_value(&report)` | Schema shape, `"-inf"` for infinite levels | Strict parsing in the report tests |

`SampleStream` is `sample_rate`, `channels` and an iterator of interleaved `f32` chunks. It is the seam between decoding and measurement, and it has **two real adapters**: FFmpeg in production, and vectors generated in memory in tests. This is the only seam in the design that needs a stand-in. Every other module is tested against its real dependency.

### Rules

- The UI calls `scan()`, `build_report()` and the export only. It never uses `inspection`, `decoding` or `measurement`.
- Every module receives a `Toolchain`; none of them locates tools itself. Missing FFmpeg becomes a problem in the report, not an error.
- Pure modules (`measurement`, `assessment`, `export`) do no I/O.
- Test at each module's interface. A test that reaches into an internal file (`spectrum.rs`, `streams.rs`, `tags.rs`) is testing past the interface.
- The UI's worker threads tag every message with the library *generation*; results from an older library are dropped. Analyze-all runs one worker per CPU core.

## 8. Report Schema

Reports use a stable, versioned structure. Absent information is `null`, and the reason appears in `problems`. **Unknown is not the same as missing:** `tags.artwork` is `null` when FFprobe couldn't read the file and `[]` when it read it and found none, and `tags.read` is `false` when no tool could read the tags. Rules such as `tags.no_artwork` and `tags.missing_common` fire only on known absence. Illustrative example:

```json
{
  "schema_version": "1.2",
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
    "settings": { "full_scale_threshold_dbfs": -0.1, "true_peak": true, "rms_reference": "unweighted, full-scale square = 0 dBFS" },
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

Changing a field's meaning or removing it bumps the `schema_version` major. Adding a field bumps the minor. 1.1 added `loudness`; 1.2 added `signal.settings.true_peak`, and when it is `false`, `loudness.true_peak_dbtp` is `null`.

## 9. Testing

- **Fixtures are generated, never committed music.** `crates/tunelens/tests/common/mod.rs` builds them on first use into `tests/fixtures/generated/` (git-ignored), using FFmpeg's `lavfi` sources. Each file is built only if missing, the set is rebuilt when the recipes change, and a format whose encoder the local FFmpeg lacks is skipped. Edge cases:
  - a FLAC with damaged frames (probes fine, decodes with concealment);
  - a non-audio file with an `.mp3` extension;
  - an MP3 renamed to `.flac` (extension mismatch);
  - a file with artwork (attached-pic stream) and one without;
  - a hard-clipped sine (full-scale runs);
  - pure digital silence (RMS = `-inf`).
- **Measurement oracles are exact.** A 1 kHz sine at amplitude 0.5 must give a sample peak of −6.02 dBFS, RMS of −9.03 dBFS and a crest factor of 3.01 dB (±0.01). These run on synthetic `SampleStream`s with no files involved.
- **Tool-dependent tests** skip cleanly when FFmpeg or a fixture's encoder is missing.
- **Assessment tests** are table-driven: hand-built evidence goes in, the expected rule IDs come out.
- **Reference comparison.** `tests/golden/` holds the Python v0.2 report for every fixture. `reports_match_the_python_reference_for_every_fixture` builds each report in Rust and compares every field (numbers to 1e-6; raw tag names and tool versions excluded, as lofty and Mutagen name some keys differently). The fixtures are deterministic, so it only holds with the FFmpeg version that recorded them (9.0); after an FFmpeg upgrade, regenerate the goldens from a reviewed run.
- **Mutation checks.** Tests that pass on their first run are checked by deliberately breaking the code they cover; a test that still passes is tightened or the code is deleted.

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
- Treat all tag text as untrusted: control characters are shown as `�` in the UI (never sent to the terminal), and must be escaped for CSV/Markdown on export.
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

### Rust rewrite (ADR 0003)

- [x] Engine ported test-first; reports match the Python reference on all 22 fixtures.
- [x] ratatui UI with the Python version's behaviour, plus analyze-all on one worker per CPU core. Retired for CLI commands and a GPUI app ([ADR 0004](docs/adr/0004-gpui-desktop-app-and-cli-commands.md)).
- [x] `tunelens inspect` and `tunelens audit`, with `--json`, `--fail-on` and `--color`.
- [ ] Raw tags: lofty 0.25's generic view drops items it can't map (e.g. custom `TXXX` frames). Read format-specific tags for a complete raw view.

Measured on this machine (Windows, 16 logical cores, FFmpeg 9.0), 5-minute stereo FLAC: Python 1.92 s per report, Rust 1.11 s, of which FFmpeg's decode + true peak is ~0.95 s. TuneLens's own analysis went from 1.02 s to ~0.16 s. Library of 16 one-minute tracks: 4.13 s one at a time, 1.19 s with analyze-all (3.5×).

### Desktop app (ADR 0004; plan in [docs/plans/gui-gpui.md](docs/plans/gui-gpui.md))

Windows first; Linux and macOS packaging wait.

- [x] Workspace split: `tunelens` (engine, `batch`, `Session`, `present`), `tunelens-cli`, `tunelens-gui`.
- [x] GPUI app: library list, headline and meter bridge, spectrum with cutoff marker, all six tabs, open dialogs and drag and drop, filter, analyze all with cancel, export, keyboard shortcuts.
- [x] FFmpeg found beyond PATH (beside the exe, winget, Scoop, Chocolatey); a missing FFmpeg says how to install it.
- [x] Portable Windows zip (`scripts/package-windows.ps1`); FFmpeg found, not bundled.
- [x] Builds, passes the tests and renders on Linux (WSL), except 3 golden tests that pin FFmpeg 9.0. Not packaged.
- [ ] Precompiled shaders in release builds (needs the Windows SDK's `fxc.exe`; runtime shaders work meanwhile).
- [x] App icon and version info in the Windows exe (`crates/tunelens-gui/resources/make_icon.py` draws it).
- [x] UI standards applied (the "TuneLens UI Standards" design system, checked against Chrome's Modern Web Guidance): every text pair 4.5:1 and control edges 3:1 in both themes (a unit test checks the palette), a focus ring and Tab order over the toolbar, filter, library and tabs, Enter/Space on controls, ←/→ on tabs, `T` true peak, `Ctrl+Shift+O` open file, a True peak switch, a selection edge, minimum heights, 12px captions, bold only for values.
- [ ] Linux packaging.
- [ ] macOS: Metal build, `.app` bundle, signing.

### v0.2 — Advanced signal analysis

- [x] FFT spectrum (third-octave bars in the Signal tab).
- [ ] Spectrogram view.
- [x] Spectral cutoff estimate (`info` only, lossless files only).
- [x] DC offset, channel correlation/balance (+ rules).
- [x] Silence detection (+ `signal.silent`).
- [x] True peak and integrated loudness via `ebur128`, in the same decode pass (+ `signal.true_peak_over`).
- [x] Setting to skip true peak (`--no-true-peak`; a toggle in the desktop app). Its 4× oversampling makes decoding ~4.5× slower; end to end, a 5-min FLAC takes 1.28 s with it and 0.71 s without. Loudness is still measured.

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
- [ ] Packaged releases (Windows zip done; Linux and macOS to come).
- [ ] Accessibility review of the desktop app (contrast, keyboard-only use, screen readers).

## 13. Installation and Development

### Requirements

- A Rust toolchain (1.85 or newer).
- FFmpeg and FFprobe on PATH. Without them TuneLens still shows tags, and reports a problem for everything else.
- For the CLI's meter bars, a terminal with Unicode support.

### Build and run

```bash
cargo build --release
./target/release/tunelens inspect PATH...        # what each file is
./target/release/tunelens audit DIR              # a library at a glance
./target/release/tunelens inspect --json PATH    # reports as JSON
# or, while developing:
cargo run --release -p tunelens-cli -- inspect PATH
```

`--json` prints one object when given a single file, and an array otherwise (even for a folder holding one file), so the output's shape depends only on the arguments. A missing path, or paths with no supported audio, is an error (exit code 2), not an empty result.

### Checks

```bash
cargo test --workspace          # builds the fixtures on first run
cargo test -p tunelens          # the engine alone
cargo clippy --workspace --all-targets
cargo fmt --all --check
cargo run --release -p tunelens --example batch_bench -- DIR   # library throughput
```

## 14. Acceptance Criteria

A release is ready when:

- The CLI runs without a display; the desktop app needs no browser or web view.
- Every file in the fixture set produces a report: either complete, or with problems explaining what's missing.
- Stream properties match FFprobe's output for every fixture.
- Source files are byte-identical before and after analysis (checked by hash in tests).
- The measurement oracles in §9 pass.
- A 1,000-file batch scan keeps the UI responsive and can be cancelled.
- Exported JSON validates against the schema and includes `schema_version` and tool versions.
- Every observation states its evidence and limitations.

## 15. Key Design Decisions

1. **A GPUI desktop app and CLI commands.** One interactive interface, plus commands for scripts. [ADR 0004](docs/adr/0004-gpui-desktop-app-and-cli-commands.md).
2. **Local-first.** No network service for any core feature.
3. **Observations, not scores.** [ADR 0001](docs/adr/0001-observations-not-a-quality-score.md).
4. **FFmpeg as subprocess.** [ADR 0002](docs/adr/0002-ffmpeg-as-subprocess-plus-mutagen.md).
5. **Rust, with lofty for tags.** [ADR 0003](docs/adr/0003-rewrite-in-rust-with-ratatui.md).
6. **Read-only.** Source files are never modified.
7. **Deep modules, few entry points.** Front ends drive `Session` (or `batch`) and draw `present`'s view data; analysis stays out of them (§7).
8. **Graceful capability detection.** A missing tool or unsupported codec becomes a problem in the report, never a crash.

## 16. Future Ideas

- Compare two encodings of the same track.
- Near-duplicate detection (acoustic fingerprinting).
- ReplayGain verification against measured loudness.
- Album-level consistency reports (mixed sample rates, missing tracks, inconsistent tags).
- Optional plugin rules for `assessment`.

## 17. References

- [GPUI](https://www.gpui.rs/) · [clap](https://docs.rs/clap) · [lofty](https://docs.rs/lofty) · [rustfft](https://docs.rs/rustfft)
- [FFmpeg](https://ffmpeg.org/documentation.html) · [FFmpeg `ebur128` filter](https://ffmpeg.org/ffmpeg-filters.html#ebur128-1)
- [ITU-R BS.1770](https://www.itu.int/rec/R-REC-BS.1770) (loudness and true peak) · [EBU R 128](https://tech.ebu.ch/publications/r128)

---

**Project principle:** TuneLens tells users what can be measured, explains what those measurements may indicate, and is honest about what cannot be determined from an audio file alone.
