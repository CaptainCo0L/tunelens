# FFmpeg/FFprobe as subprocesses, Mutagen for tags

Stream properties and decoding come from the `ffprobe` and `ffmpeg` executables, run as subprocesses. Tags come from Mutagen. A reader might expect in-process bindings (PyAV) or a single source. We chose subprocesses because TuneLens deliberately opens malformed and untrusted files. A subprocess can be timed out and killed, and a decoder crash can't take down the TUI. A hung call inside a C extension can be neither interrupted nor isolated. The executables also report an exact version for the report's tool provenance. Mutagen is kept for tags because it exposes raw frames, artwork and bitrate mode (Xing/LAME headers) that FFprobe either normalises away or doesn't report.

## Considered options

- **PyAV (bundled FFmpeg wheels)**: no PATH requirement, simpler install, but no process isolation or kill-on-timeout.
- **FFprobe only**: one source of truth, but loses raw tag frames and artwork detail.
- **Mutagen only**: no decoding, and stream properties are incomplete for several formats.

## Consequences

- FFmpeg on PATH is a runtime requirement. Without it, inspection still shows tags and the report records a problem instead of signal measurements.
- Two sources can disagree (e.g. duration). The inspection module owns the reconciliation: stream properties prefer FFprobe, tags prefer Mutagen, and a disagreement beyond tolerance becomes a problem in the report.
