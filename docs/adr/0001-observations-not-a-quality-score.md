# Observations, not a quality score

TuneLens reports observations (observed value, why it may matter, limitations, optional severity) and never a single quality score or a "fake lossless" verdict. A score would be the most-requested feature, but the evidence available in a final file cannot support one: spectral cutoffs, low levels and odd sample rates all have legitimate causes in recording and mastering, and a lossy-to-lossless transcode cannot always be proven from the file alone. A number would turn those uncertain heuristics into a confident-looking claim.

## Consequences

- The report schema has an `observations` list and no `score` field. Adding one later would be a breaking change to the report's meaning, not just a new field.
- Library-wide views sort and filter by observation rule and severity rather than by a rank.
- A rule may set `warning` severity only when the measurement itself is unambiguous (for example, long full-scale runs). Spectral heuristics stay `info` at most.
