---
status: accepted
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
- Some 0.1 dB-level and tag-name differences from the Python reports are expected; anything beyond the stated tolerances is a bug in one of the two.
