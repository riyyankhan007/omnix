# G4 recovery performance + extended stress (29 Dec 2026)

Status: runtime optimization implemented in
`crates/omnix-codegen/src/runtime.c` only (plus benchmark/stress
scripts and raw results under `benchmarks/g4/`). No workflow files
touched, nothing pushed, collector not disabled or bypassed, checks
and contracts preserved. Performance score stays **3/5** (evidence
below). Extended stress ran **over 10 minutes with verified
checksums; it is not a 1-hour run** and does not replace one.
Candidate context: G4 candidate `6c22ee5` content plus the GC
recovery (`docs/G4-GC-RECOVERY.md`) and D10 alignment
(`docs/G4-D10.md`). Exact-SHA CI still required; no merge/G5/release
implied.

## Regression profile (why map/string regressed, list did not)

Method: `benchmarks/g4/profile_runtime.py` links an instrumented
copy of `runtime.c` (counters exact; rdtsc shares include wrapper
overhead) into identical programs via a private `OMNIX_CACHE_DIR`.
Raw: `benchmarks/g4/profile-results-baseline.json` (pre-optimization)
and `benchmarks/g4/profile-results.json` (post). Ablations:
`benchmarks/g4/ablation.py` -> `ablation-results.json` (patched
runtime copies, interleaved median of 15; `MEASURE_ONLY_*` variants
are unsafe bounds, not candidates).

Task-reported regression reproduced on this VM (median of 7):
list 9.64 ms (C 6.03, Rust 1.92), map 40.82 (Rust 17.05),
string 38.64 (C 12.25, Rust 11.33). Pre-GC arena numbers from
`docs/G4-PERF-QA.md`: list 8.31, map 27.92, string 16.24.

Findings at benchmark scale:

- **Zero collections in all three workloads.** Allocation totals
  (list 4.29 MiB, map 10.10 MiB capacity, string 9.16 MiB) never
  cross the 32 MiB threshold, so collection pause and root scanning
  explain none of the benchmark regression.
- **Per-allocation cost is the regression.** Map: 200,037 allocations,
  every one a `malloc` + registry insert + accounting (100k key
  strings + 100k tagged `Option`s + growth buffers). String: 400,000
  allocations/mallocs for 200k iterations (two concats each). List:
  only 22 allocations, so GC allocation cost is irrelevant there;
  its gap is `qsort` comparator callbacks (7.4M of ~14M sampled
  cycles), 100k `push_int` builtin calls (4.8M), snapshot/sum loops.
- Bounds from unsafe ablations (median ms): string baseline 37.9 ->
  malloc-without-registry 30.7 -> bump arena 21.7; map 43.0 -> 37.0
  -> 31.6. So malloc itself and registry/accounting/reuse checks
  each cost roughly 6-9 ms on string.
- `int_to_string` via `snprintf` was the single biggest map cost
  after allocation (23.0M cycles incl. its allocation; manual itoa
  ablation: map 43.0 -> 37.6 alone).
- Hash-once in `map_put` and a short-key hash fast path were tried
  and **rejected**: no gain within noise (42.8 vs 43.0; 44.5 for
  short-key), so hash behaviour is unchanged.

At 10x scale (collections occur; instrumented totals, 2 collections
each): map pause total 226.6 ms (max 176.5), string 194.5 ms
(max 98.1). Phase split (index build / root scan / heap scan /
sweep): map 116.9 / 21.9 / 81.3 / ~6.3 ms; string 175.4 / 8.8 /
~0 / ~10.3 ms. Root scanning itself is trivial (132-138 words);
the index build (registry walks + `qsort` over 1.2-1.5M block
pointers + 19-24 MB metadata malloc page faults) and, for map,
heap-word marking (6.51M words scanned, 683k in-range binary
searches) dominate pauses. No hardware perf counters are available
in this VM (`perf` absent), so cache behaviour is inferred from
phase timings and access patterns, not measured directly: index
fill and sweep chased the registry linked list, marking binary
search touches a 16-24 MB index array per in-range word.

Footprint: every block carries a 32-byte header, so a 16-byte string
payload costs 48 bytes carved (3x requested bytes; string workload
requests 6.29 MiB, capacity 9.16 MiB, carved ~22 MiB incl. headers).
Binary sizes and RSS are in `recovery-results.json`; absolute RSS in
this VM is inflated (empty C program measures 11.4 MiB), so only
deltas vs `empty_main` are meaningful.

## Optimizations (runtime.c only, each evidence-backed above)

1. **Slab allocation for small blocks** (data <= 1 KiB): carved from
   64 KiB chunks, one malloc per ~1-4k blocks. Every carved block
   keeps its own header, registry entry, marking and sweeping;
   `pad` holds the owning chunk (0 = malloc block). Swept chunk
   blocks go to free buckets up to the existing 32 MiB cap, excess
   to overflow buckets (reused from there, not counted in
   `gc_free_bytes`); fully-dead retired chunks are released to the
   OS once overflow retention exceeds 8 MiB, so retention stays
   bounded by live + free cap + overflow threshold, not peak
   history. Chunk/malloc failure keeps the old semantics: collect,
   retry reuse, retry carve and plain malloc, then trap
   `OMX-RUNTIME-005`. Budget accounting unchanged (capacities).
2. **Faster collection**: registered-block counter (no counting
   walk; index build verifies it and aborts fail-closed on desync),
   byte-radix index sort for >= 2048 blocks using the worklist half
   of the single metadata allocation as scratch (no comparator
   callbacks, no allocation; glibc `qsort` may malloc a merge
   buffer), mark-clear via the index, sweep via the sorted index in
   address order. Still exactly one metadata allocation per
   non-empty collection, zero allocation during marking/sweeping,
   fail-closed aborts and backoff unchanged.
3. **Manual `int_to_string`/`uint_to_string`** (no `snprintf`;
   `INT64_MIN` handled).
4. **Radix `sort_int`** for len > 64 (4x16-bit LSD, sign-bit flip;
   aux buffer is plain malloc freed before return, qsort fallback
   on malloc failure so sort never traps where it did not before).
5. **`list_push` fast path** (no `list_grow` call when capacity
   remains) and **small-string concat/eq** (byte copy <= 32 bytes;
   word-compare eq, reads only within the string length).

Measured effect (ablation interleaved medians, then final suite
below): slab+collect map 43.0 -> 34.5, string 37.9 -> 27.3,
map x10 811 -> 621, string x10 399 -> 261; +itoa map -> 29.5;
radix sort list 9.8 -> 7.1; small-string string -> 25.1.
Post-optimization profile: map x1 mallocs 200,037 -> 25 (+172 chunk
mallocs), string x1 mallocs 400,000 -> 0 (+343 chunks); x10 pause
totals map 226.6 -> 117.7 ms, string 194.5 -> 102.3 ms, with index
phase map 116.9 -> 36.3 ms and string 175.4 -> 84.3 ms. Heap-scan
marking is now the dominant map pause phase (75.2 ms).

## Final benchmarks (median of 7, output asserted, vs C/Rust)

`benchmarks/g4/bench_recovery.py` -> `recovery-results.json`
(whole-process wall incl. startup, interleaved rounds; Omnix checks
on, C `gcc -O2`, Rust `rustc -O`; C map is hand-rolled open
addressing allocating keys on insert only, unlike Omnix/Rust):

| workload | Omnix ms | C ms | Rust ms | Omnix/C | Omnix/Rust | Omnix binary |
|---|---:|---:|---:|---:|---:|---:|
| list_sort_sum_100k | 6.76 | 6.22 | 2.14 | 1.09x | 3.16x | 27232 B |
| map_put_get_50k | 28.24 | 15.09 | 17.89 | 1.87x | 1.58x | 27616 B |
| string_concat_eq_200k | 24.59 | 13.14 | 11.50 | 1.87x | 2.14x | 22976 B |
| fib_recursive_24 | 1.98 | 1.28 | 1.50 | 1.55x | 1.32x | 17160 B |
| loop_hash_2m | 18.91 | 16.08 | 18.00 | 1.18x | 1.05x | 17120 B |
| function_calls_500k | 3.17 | 2.27 | 2.39 | 1.39x | 1.32x | 17160 B |
| empty_main | 1.03 | 1.08 | 1.26 | 0.95x | 0.82x | 16600 B |

Versus the pre-GC arena: list is now faster (radix sort), map is
close (within ~1% in the final run; 28.85 in the original suite), string remains ~52% slower — two registered
allocations per iteration with 32-byte headers cannot match a bump
arena that never reclaims, and that trade is the price of bounded
memory. Versus C/Rust, map/string/fib remain >1.5x C and list/string
>2x Rust, on a shared VM without exact-SHA CI: **performance stays
3/5**. Remaining known costs: 32-byte header per block, registry +
accounting per allocation, tagged `Option` and key-string
allocation per map operation, binary-search marking over a large
index, metadata malloc per collection, conservative retention via
uninitialized slack words (observed in C stress: live blocks with
unwritten slack retained garbage chains until memset-cleaned),
`qsort` for `sort_string`, and generated-code checked arithmetic /
call-depth guard for fib/loop/calls (codegen, outside runtime.c).

## Extended stress (over 10 minutes, checksums verified, not 1 hour)

`benchmarks/g4/stress_recovery.py` -> `stress-recovery-results.json`
+ `stress-recovery.log`. Each phase's checksum is recomputed
independently in Python; RSS sampled every second from `/proc`.

| phase | size | duration s | throughput | RSS max MiB | RSS end MiB | checksum |
|---|---:|---:|---:|---:|---:|---|
| bounded | 6000000 iterations | 191.5 | 31327.3/s | 48.6 | 48.6 | verified (796841912) |
| growing | 1400 rounds | 170.1 | 8.2/s | 289.6 | 69.2 | verified (327776341) |
| pressure | 3000 rounds | 137.2 | 21.9/s | 177.1 | 167.3 | verified (542521809) |
| nested | 3600 reps | 142.3 | 25.3/s | 100.9 | 100.9 | verified (118141223) |
| gc_c | 45 scale | 87.5 | 0.5/s | 66.0 | 64.0 | verified (628672766) |
| **total** | | **728.6** | | | | all verified |

Coverage: bounded live churn (`examples/g4/stress_bounded.omx`);
growing live per round then dropped (`stress_growing.omx`: 200k
list + 50k map + 20k strings live during 200k garbage strings);
collection pressure with a 300k-entry live map
(`stress_pressure.omx`); nested recursion depth 60 with per-frame
collections live across calls (`stress_nested.omx`); and C-level
`stress_gc.c`: cyclic rings (64x4096) retained only by cycle heads,
300k-deep nested chain, interior + one-past-the-end sole references
under churn, slab overflow + fully-dead chunk release (~51 MiB dead
capacity per round, overflow bounded after release, reuse verified),
collection pause statistics under pressure (100k live blocks +
300k garbage per round), and exhaustion children that must trap 101
(metadata failure over budget; `RLIMIT_AS` allocation failure with
stack roots). Accounting invariants (`gc_live` = registered
capacities, free/overflow sums, registered counter) are asserted
after collections throughout the C phases. C pressure phase: 1350
forced collections, pause mean 23.4 ms, max 64.0 ms (100k live +
300k garbage blocks per round); 3381 collections total in `gc_c`,
0 aborted. Bounded-phase RSS was flat at 48.6 MiB after warmup
(free-list cap + chunk retention, no growth over 6M iterations).
Growing-phase RSS peaked at 289.6 MiB and oscillated down to
69.2 MiB by the end: garbage accumulates up to the adaptive
threshold (max(32 MiB, 2x live)) between collections and carved
memory includes 32-byte headers, so peak RSS is a multiple of live
capacity even though retention is bounded and released.

## Verification (after the runtime change)

```
sh tests/run_gc_runtime_tests.sh
  gc_runtime_test: 7554 checks passed at -O0/-O2/-O3 and
  -O1 ASan/UBSan (detect_leaks=1, detect_stack_use_after_return=0),
  851 collections, 2 aborted, ~847 metadata allocs per config
cargo test --workspace --no-fail-fast   # 43 passed, 0 failed
python3 scripts/differential_g4.py      # 28/28
python3 scripts/differential_native.py  # 425/425
python3 scripts/differential.py         # 419/419
python3 -m unittest discover -s tests   # 106 tests OK
python3 scripts/benchmark_g4.py         # list 6.68, map 28.85, string 27.39 ms
python3 scripts/benchmark_native.py     # fib 1.98, loop 19.91, calls 3.03, string 25.19 ms
```

Candidate slab/collect code was also validated against a copy of
the GC harness before being applied to `runtime.c` (7554 checks,
all four configurations). Edge cases checked directly: radix sort
with negatives/duplicates/`INT64_MAX`, `int_to_string(INT64_MIN)`,
string eq at lengths 0/3/8/16/17, concat at 32/33/64 bytes. Clang
compiles `runtime.c` with no warnings beyond the 17 pre-existing
misleading-indentation warnings (same count as before the change).
`runtime.c` sha256 at stress/benchmark time:
`b74053d573fb2e4bb85843e860d09ad590a00462b116c6718b12286d485ed173`.

## Commands

```
cargo build --release
python3 benchmarks/g4/profile_runtime.py        # post-opt counters
PROFILE_SRC=<pre-opt runtime.c> PROFILE_OUT=benchmarks/g4/profile-results-baseline.json \
  python3 benchmarks/g4/profile_runtime.py      # baseline counters
python3 benchmarks/g4/ablation.py baseline slab_collect slab+itoa all all+strfast
python3 benchmarks/g4/bench_recovery.py
python3 benchmarks/g4/stress_recovery.py        # >10 min; --quick for smoke
sh tests/run_gc_runtime_tests.sh
cargo test --workspace --no-fail-fast
python3 scripts/differential_g4.py
python3 scripts/differential_native.py
python3 scripts/differential.py
python3 -m unittest discover -s tests
```

## Limitations / not verified

- Windows/macOS paths unchanged in structure and slab code is plain
  malloc, but neither was compiled or run here; exact-SHA CI on
  those OSes is still required before any GO claim.
- ASan cannot detect use-after-free inside a slab chunk (blocks are
  sub-allocations); harness ASan/UBSan still passes with leak
  detection, and chunk memory is freed at exit.
- Pauses remain stop-the-world O(registered log-ish + live words);
  metadata is still one fresh malloc per collection (caching it
  would break the harness's one-allocation accounting).
- Conservative retention remains, including via uninitialized slack
  words in otherwise-live blocks.
- Single-threaded only; no heap-pointer globals (unchanged contract).
- Stress is >10 minutes, not 1 hour; the 1-hour bounded stress
  remains outstanding.
