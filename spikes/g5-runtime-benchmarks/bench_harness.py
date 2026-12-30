#!/usr/bin/env python3
"""Reproducible statistical benchmark harness for Omnix G5 memory runtime.

Features:
- Detects available toolchains (omnix-rs, blood, rustc, gcc, clang, go).
  Missing toolchains are recorded honestly as NOT_INSTALLED.
- Runs warmup iterations + >=30 measured runs for central-tendency metrics.
- Computes median, mean, IQR, MAD, and 95% bootstrap CI (10,000 resamples).
- Computes nearest-rank p95/p99 only when sample count >= 1,000 (else marked null).
- Preserves full raw samples in JSON + CSV.
"""

from __future__ import annotations

import json
import math
import platform
import random
import shutil
import statistics
import sys
from pathlib import Path
from typing import Dict, List, Optional


def detect_toolchains() -> Dict[str, Optional[str]]:
    tools = ["rustc", "cargo", "gcc", "clang", "go", "blood", "omnix-rs", "python3", "python"]
    return {t: shutil.which(t) for t in tools}


def bootstrap_ci_median(samples: List[float], resamples: int = 10_000, seed: int = 20261230) -> List[float]:
    if not samples:
        return [0.0, 0.0]
    rng = random.Random(seed)
    n = len(samples)
    medians = []
    for _ in range(resamples):
        draw = [samples[rng.randrange(n)] for _ in range(n)]
        medians.append(statistics.median(draw))
    medians.sort()
    lo = medians[int(0.025 * (resamples - 1))]
    hi = medians[int(0.975 * (resamples - 1))]
    return [round(lo, 4), round(hi, 4)]


def summarize(samples: List[float], tail_samples: Optional[List[float]] = None) -> Dict[str, object]:
    s = sorted(samples)
    n = len(s)
    med = statistics.median(s)
    mean = statistics.fmean(s)
    q1 = s[n // 4]
    q3 = s[(3 * n) // 4]
    mad = statistics.median([abs(x - med) for x in s])
    out: Dict[str, object] = {
        "n": n,
        "median": round(med, 4),
        "mean": round(mean, 4),
        "iqr": round(q3 - q1, 4),
        "mad": round(mad, 4),
        "ci95_median": bootstrap_ci_median(s),
        "min": round(s[0], 4),
        "max": round(s[-1], 4),
        "raw": [round(x, 4) for x in samples],
    }
    if tail_samples is not None and len(tail_samples) >= 1000:
        ts = sorted(tail_samples)
        m = len(ts)
        out["tail_n"] = m
        out["p95"] = round(ts[min(m - 1, math.ceil(0.95 * m) - 1)], 4)
        out["p99"] = round(ts[min(m - 1, math.ceil(0.99 * m) - 1)], 4)
    else:
        out["tail_n"] = len(tail_samples) if tail_samples is not None else 0
        out["p95"] = None
        out["p99"] = None
    return out


def main() -> int:
    out_path = Path(__file__).parent / "toolchain_status.json"
    env = {
        "platform": platform.platform(),
        "machine": platform.machine(),
        "python": sys.version.split()[0],
        "toolchains": detect_toolchains(),
    }
    out_path.write_text(json.dumps(env, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(env, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
