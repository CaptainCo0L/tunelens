---
status: accepted; the ratatui interface is superseded by ADR 0004
---

# Rewrite in Rust with ratatui

The working Python v0.2 (Textual, Mutagen, NumPy) is being replaced by a Rust implementation with ratatui. This was the owner's choice, made against a measured recommendation to stay on Python. On a 5-minute FLAC, FFmpeg's decode plus true peak took 0.87 s and our NumPy measurements 1.02 s, of which only 0.11 s was interpreter time. A rewrite is therefore capped near 2× per file, while parallelism across files and a true-peak switch gain more in either language. The rewrite is recorded so a future reader doesn't assume it was done for speed alone.

## What carries over

- The seams and their tests: `measure()`, `inspect()`, `assess()`, `build_report()` + JSON, and UI smoke tests (ratatui's `TestBackend`).
- FFmpeg/FFprobe as subprocesses (ADR 0002): isolation and kill-on-timeout still matter, and Rust's pure decoders don't cover every target format.
- The report schema. The last Python version's reports for every fixture are kept in `tests/golden/` as the reference; the Rust tests compare against them.

## What changes

- **Tags: lofty instead of Mutagen.** lofty detects the format from content, so the Mutagen extension-scoring bug (an MP3 named `.flac`) cannot recur. Raw tag key names may differ from Mutagen's, so the golden comparison checks common tags and artwork, not raw keys.
- **FFT: rustfft instead of NumPy.**

## Consequences

- Python's history stays on `master` up to commit `43ff241` for reference.
- The comparison against `tests/golden/` passes on all 22 fixtures with numbers to 1e-6. The only difference found during the port was a band label: Python's `round()` rounds ties to even (31.25 Hz → 31.2), Rust's away from zero (31.3); the Rust code now uses `round_ties_even`.
- **Raw tags are narrower than Mutagen's.** lofty 0.25's generic tag view drops items whose key it can't map (custom `TXXX` frames, for example). Fixing this means reading format-specific tags; it's on the roadmap.
- Measured outcome (5-minute stereo FLAC): Python 1.92 s per report, Rust 1.11 s, with FFmpeg's decode and true peak taking ~0.95 s of that. Analyze-all now uses one worker per CPU core: 3.5× on a 16-file library on a 16-thread machine.
