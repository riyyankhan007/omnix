#!/usr/bin/env python3
"""Executable local verification & structural accounting benchmark (Python 3.11+).

NOTE: These are *structural/algorithmic* measurements (allocation counts,
metadata bytes, copy bytes, reindex overhead, and timing of Python reference
models). They do NOT claim native C/Rust/Blood execution speedups — native
toolchains are not installed in this Windows sandbox host.
"""

from __future__ import annotations

import json
import time
from pathlib import Path
from typing import Dict, List

from bench_harness import detect_toolchains, summarize


def bench_string_layouts(n: int = 10_000) -> Dict[str, object]:
    """Compare allocation counts and metadata footprint across string lengths."""
    short_9 = "omnix_g5!"  # 9 bytes
    med_20 = "omnix_g5_short_str!!"  # 20 bytes
    long_64 = "a" * 64  # 64 bytes

    def stats_for(label: str, sample: str, max_inline: int, struct_size: int, gc_hdr: int) -> Dict[str, object]:
        heap_allocs = 0 if (max_inline >= 0 and len(sample.encode()) <= max_inline) else 1
        meta_bytes = struct_size + (gc_hdr + 8 + len(sample.encode()) if heap_allocs else 0)
        return {
            "layout": label,
            "input_len": len(sample.encode()),
            "heap_allocs_per_str": heap_allocs,
            "heap_allocs_total": heap_allocs * n,
            "bytes_per_str": meta_bytes,
            "total_bytes": meta_bytes * n,
        }

    rows = []
    for sample in (short_9, med_20, long_64):
        rows.append(stats_for("g4_heap_32B_hdr", sample, -1, 8, 32))
        rows.append(stats_for("sso_16B", sample, 15, 16, 0))
        rows.append(stats_for("sso_24B", sample, 23, 24, 0))
        rows.append(stats_for("sso_32B_cached_hash", sample, 23, 32, 0))
    return {"n": n, "rows": rows}


def bench_region_vs_per_object(items: int = 2000, chunk_size: int = 65536, obj_size: int = 64) -> Dict[str, object]:
    """Exact allocation-count comparison: G4 per-object GC vs 64 KiB bump region."""
    per_obj_allocs = items
    per_obj_bytes = items * (32 + obj_size)  # 32B G4 GC header
    region_payload = items * obj_size
    region_chunks = (region_payload + chunk_size - 1) // chunk_size
    return {
        "items": items,
        "obj_size": obj_size,
        "g4_per_object_allocs": per_obj_allocs,
        "g4_per_object_bytes_incl_header": per_obj_bytes,
        "region_chunk_allocs": region_chunks,
        "region_total_payload_bytes": region_payload,
        "alloc_count_reduction_ratio": round(per_obj_allocs / region_chunks, 2),
    }


def bench_map_remove_allocs(entries: int = 2000) -> Dict[str, object]:
    """Compare G4 map_reindex-per-remove vs G5 FlatMap backward-shift delete."""
    # G4 pre-recovery worst-case allocated a fresh slot index per remove.
    slot_cap = 1
    while slot_cap < entries * 2:
        slot_cap *= 2
    g4_old_reindex_allocs = entries
    g4_old_reindex_bytes = entries * slot_cap * 8
    g5_flatmap_remove_allocs = 0
    g5_flatmap_remove_bytes = 0
    return {
        "entries": entries,
        "slot_cap": slot_cap,
        "g4_reindex_remove_allocs": g4_old_reindex_allocs,
        "g4_reindex_remove_bytes": g4_old_reindex_bytes,
        "g5_flatmap_remove_allocs": g5_flatmap_remove_allocs,
        "g5_flatmap_remove_bytes": g5_flatmap_remove_bytes,
    }


def bench_python_model_timing(runs: int = 35, warmup: int = 5) -> Dict[str, object]:
    """Exercise the statistical harness (warmup + n>=30 + bootstrap 95% CI + >=1000 tails)."""
    samples: List[float] = []
    for i in range(warmup + runs):
        t0 = time.perf_counter_ns()
        acc = 0
        for j in range(5000):
            acc = (acc + j * 3) & 0xFFFF_FFFF
        dt_us = (time.perf_counter_ns() - t0) / 1000.0
        assert acc == 37492500
        if i >= warmup:
            samples.append(dt_us)

    # 1,200 single-event samples for valid p95/p99
    tail_samples: List[float] = []
    for _ in range(1200):
        t0 = time.perf_counter_ns()
        _ = "omnix".encode("utf-8")
        tail_samples.append((time.perf_counter_ns() - t0) / 1000.0)

    return summarize(samples, tail_samples)


def main() -> int:
    result = {
        "note": "Structural accounting & Python harness self-test. NOT native C/Rust/Blood timing claims.",
        "toolchains": detect_toolchains(),
        "strings": bench_string_layouts(),
        "region_vs_g4": bench_region_vs_per_object(),
        "map_remove": bench_map_remove_allocs(),
        "harness_statistical_selftest": bench_python_model_timing(),
    }
    out = Path(__file__).parent / "raw_structural_results.json"
    out.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {out}")
    print(json.dumps({
        "region_alloc_ratio": result["region_vs_g4"]["alloc_count_reduction_ratio"],
        "g5_flatmap_remove_allocs": result["map_remove"]["g5_flatmap_remove_allocs"],
        "harness_median_us": result["harness_statistical_selftest"]["median"],
        "harness_ci95": result["harness_statistical_selftest"]["ci95_median"],
        "harness_p99_us": result["harness_statistical_selftest"]["p99"],
    }, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
