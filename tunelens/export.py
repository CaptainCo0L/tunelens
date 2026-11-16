"""Report serialisation. Output is strict JSON: non-finite levels become "-inf"/"inf"."""

import json
import math
from dataclasses import asdict

from tunelens.report import Report

RMS_REFERENCE = "unweighted, full-scale square = 0 dBFS"


def _finite(value):
    if isinstance(value, float) and not math.isfinite(value):
        return None if math.isnan(value) else ("inf" if value > 0 else "-inf")
    if isinstance(value, dict):
        return {k: _finite(v) for k, v in value.items()}
    if isinstance(value, list | tuple):  # spectrum bands are (Hz, dB) tuples
        return [_finite(v) for v in value]
    return value


def to_dict(report: Report) -> dict:
    data = asdict(report)
    settings = data.pop("signal_settings")
    if data["signal"] is not None:
        data["signal"] = {"settings": settings | {"rms_reference": RMS_REFERENCE}} | data["signal"]
    return _finite(data)


def to_json(report: Report | list[Report], indent: int = 2) -> str:
    data = [to_dict(r) for r in report] if isinstance(report, list) else to_dict(report)
    return json.dumps(data, indent=indent, ensure_ascii=False, allow_nan=False)
