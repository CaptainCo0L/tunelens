# TuneLens

TuneLens inspects audio files and music libraries and reports what can be measured about them, what those measurements may indicate, and what cannot be known from the file alone.

## Files and libraries

**Audio file**:
A single file on disk that TuneLens is asked to examine. Its extension is a claim, not a fact.
_Avoid_: track, song (those describe the music, not the file)

**Library**:
A directory tree that is scanned for audio files.
_Avoid_: collection, folder (when meaning the scanned set)

**Scan**:
Discovering which audio files exist in a library. A scan reads no audio content.
_Avoid_: index, crawl, analysis

## What is in the file

**Container**:
The file format that wraps the encoded audio and metadata (e.g. MP4, Ogg, FLAC, WAV), as detected from content, not from the extension.
_Avoid_: format (ambiguous), file type

**Codec**:
The encoding of an audio stream inside the container (e.g. AAC, Vorbis, FLAC, PCM).
_Avoid_: format

**Audio stream**:
One encoded audio track inside a container. Embedded cover art stored as an attached picture is not an audio stream.

**Lossy / Lossless**:
A property of the codec. A lossless codec says nothing about whether the audio it holds was ever lossy.

**Tags**:
Text and binary metadata embedded in the file (title, artist, ReplayGain, lyrics…). **Common tags** are the normalised fields TuneLens knows by name; **raw tags** are every frame exactly as stored.
_Avoid_: metadata (when meaning only tags; container and stream properties are not tags)

**Artwork**:
An image embedded in the tags.
_Avoid_: cover (when it might be a non-front image)

## Measuring the signal

**Decoded audio**:
The PCM samples produced by decoding an audio stream. Every signal measurement is taken on decoded audio, never on the encoded bytes.

**Measurement**:
A value computed deterministically from the file or its decoded audio, labelled with its exact definition and unit.
_Avoid_: metric, score, stat

**Sample peak**:
The largest absolute decoded sample value, in dBFS.
_Avoid_: peak (unqualified), true peak

**True peak**:
The estimated peak of the reconstructed analogue waveform, found by oversampling. Always greater than or equal to the sample peak.
_Avoid_: peak (unqualified)

**Full-scale sample**:
A decoded sample whose magnitude reaches the full-scale threshold (by default −0.1 dBFS). Evidence that clipping may have happened, not proof.
_Avoid_: clipped sample

**Full-scale run**:
Consecutive full-scale samples on one channel at the same rail (all positive or all negative). Long runs are stronger evidence of clipping than isolated full-scale samples. A waveform swinging from +1 to −1 is not a run.

**Integrated loudness**:
The loudness of a whole file under EBU R128 / ITU-R BS.1770, in LUFS. Unmeasurable when nothing passes the −70 LUFS absolute gate.
_Avoid_: volume, level (those are sample-domain)

**Stereo correlation**:
How alike the left and right channels are over the whole file, from −1 (inverted) through 0 (unrelated) to 1 (identical).
_Avoid_: phase (a related but different property)

**Silence**:
Audio below −60 dBFS on every channel for at least one 10 ms window. Distinct from digital silence (exact zeros), which is one kind of silence.

**Spectral cutoff**:
The frequency above which a file's average spectrum falls far below its midrange level. An estimate, and not by itself evidence of a lossy source.
_Avoid_: lowpass (that is what an encoder does, not what is measured)

## Judging the evidence

**Observation**:
A statement about a file derived from measurements by a named rule. It carries the observed value, why it may matter, its limitations, and optionally a severity.
_Avoid_: warning (that is a severity), issue, flag, verdict

**Rule**:
A named, documented heuristic that turns measurements into zero or more observations.
_Avoid_: check, detector

**Severity**:
An optional rating on an observation, set only when the rule can defend it: `info` or `warning`.
_Avoid_: score, grade

**Limitation**:
A statement of what an observation or measurement cannot establish.
_Avoid_: caveat, disclaimer

**Provenance**:
Where a recording came from and what processing it went through. TuneLens never claims to determine it.

**Problem**:
A failure to obtain information (unreadable file, decoder error, missing tool). A problem is about TuneLens's ability to look, not about the audio.
_Avoid_: error (when meaning a recorded problem), warning

## Output

**Report**:
The complete, versioned, structured result of examining one audio file: measurements, tags, observations, problems and tool versions.
_Avoid_: result, analysis (as a noun for the output)

**Toolchain**:
The external tools TuneLens found on this machine (FFmpeg, FFprobe) and their versions. It determines which measurements are possible.
_Avoid_: dependencies, environment
