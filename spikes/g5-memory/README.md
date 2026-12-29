# G5 memory spike (isolated prototype)

Status: research prototype for ADR 0004 (PROPOSED, not accepted).
Not linked to the Omnix compiler/runtime; touches no G4 code, no
`runtime.c`, no workflows. Nothing here is merged or pushed.

## Contents
- `bench.c` — hand-specialised C upper bounds per strategy:
  current conservative-GC replica (ADR 0003 addendum 2 essence),
  stack, owned (malloc/free deterministic), region (bump+bulk reset),
  RC / atomic RC, selective precise GC (cycle nodes only), hybrid.
- `run_bench.py` — compiles `-O2`, fresh process x5 per cell, median ms,
  peak RSS (VmHWM), asserts identical checksums per workload.
  Writes `results.json` + `RESULTS.md`.
- `escape.py` — toy escape/lifetime classifier (10 cases): allocation
  site -> stack/owned/region/shared/gc/reject. Demonstrates analysis
  shape only; NOT sound for closures/generics/FFI/async.

## Run
```sh
python3 escape.py     # classifier cases, expect ALL PASS
python3 run_bench.py  # ~10s, rewrites results.json + RESULTS.md
./bench churn current 2000000   # single cell
```

## Honesty box
- Strategies are hand-written C: the escape/ownership analysis that
  would *choose* a tier does not exist, so hybrid numbers are an
  upper bound, not a compiler result.
- The current-GC replica scans an explicit root array instead of
  stack+registers: fewer false retentions and less scan work than
  production `runtime.c`, i.e. it favours the current approach.
- malloc/free and RC inc/dec elision by GCC is defeated with
  noinline wrappers / volatile sink, because escaping handles in real
  code cannot be elided. Local non-escaping RC traffic *can* be
  optimised away by a good compiler — that case is not measured here.
- Single machine, single thread, 64-byte nodes, glibc malloc.
  No Java/Go/Swift/Rust programs were benchmarked (no toolchains
  verified in this environment); cross-language comparison in
  ADR 0004 is qualitative from primary documentation.
