# G4 acceptance — benchmark vs G3 + spec checklist (28 Dec 2026)

> **Update 29 Dec 2026 (candidate `b19ebed` content):** the verdict
> below stands (PARTIAL, unconditional G4 exit NOT accepted), but
> several blockers/rows are stale and superseded: QA-D10 step
> counting is FIXED by alignment with founder conditional approval
> (`docs/G4-D10.md` — interpreter step accounting is explicitly
> **not a native security boundary**; native has no step limit,
> deviation DEV-NATIVE-STEP); contracts are implemented
> runtime-checked (`docs/G4-CONTRACTS.md`, not MISSING); arena
> retention-until-exit is superseded by the conservative GC with
> 1 GiB live-byte budget (ADR 0003 addendum 2, `docs/G4-GC-RECOVERY.md`);
> compile-time regression is fixed by the runtime-object cache
> (`docs/G4-PERF-QA.md`, warm build ~35 ms). Authoritative current
> defect state: `docs/G4-DEFECT-DISPOSITION.md`. Benchmark/RSS
> numbers below are the 28 Dec historical snapshot, not current.

Verdict: **PARTIAL — unconditional G4 exit NOT accepted.** The G4 language/
runtime surface works and agrees across Python oracle, Rust MIR interpreter
and native executable, but (1) compile time regressed ~8x vs G3 because every
build recompiles the embedded C runtime, (2) binary size grew 2.3x,
(3) arena retention is now quantified and disqualifying for long-running
programs, (4) ownership/contracts requirements of the G4 gate in
REQUIREMENTS.md are substituted/deferred, not met, and (5) exact-SHA
Windows/macOS CI for the G4 candidate is still pending. No public release.

## Snapshot and method (reproducible)

- Tree: `~/workspace/omnix-build`, uncommitted G4 candidate on G3 `25a6e2f`
  lineage (docs/G4.md). Compiler measured: prebuilt
  `target/release/omnix-rs` = `omnix-rs 0.4.0 (G4)`, 9,273,128 B,
  built 28 Dec 10:54 UTC; embedded runtime `crates/omnix-codegen/src/runtime.c`
  (535 lines, 10:50 UTC).
- Machine: Linux x86_64 (kernel 7.0.0-58-generic), 4 vCPU shared VM,
  gcc 13.3.0, Python 3.12.3. Load average ~0.15 during runs, but the VM is
  shared: individual runs spike (hello max 30.3 ms vs 1.03 ms median), so
  medians are reported and small (<~10%) deltas are noise, not signal.
- Workloads are the existing ones, unmodified: G3 suite from
  `scripts/benchmark_native.py` (recorded G3 results in
  `benchmarks/native/results.json`) and G4 suite from
  `scripts/benchmark_g4.py` (recorded in `benchmarks/g4/results.json`).
  Fresh G4 numbers below re-ran the same Omnix sources with the G4 compiler:
  compile = median of 5 `omnix-rs build` invocations (includes the system C
  compiler linking the runtime, exactly as the scripts measure), execution =
  whole-process wall incl. startup, median of 15 (51 for startup), stdout
  asserted every run. Recorded results.json files were not overwritten.
- Peak RSS: `/usr/bin/time` is absent and `ru_maxrss` is inflated in this VM
  (it reports ~11.5 MB even for `/bin/true`), so RSS was measured by sampling
  `/proc/<pid>/status` `VmHWM` every 2 ms on scaled-up variants of the same
  algorithms (N stated per row; median of 3). Method sanity: a busy-loop C
  program measured 1,284 KB, an Omnix busy-loop baseline 1,288 KB.
- Concurrent-edit warning: `cargo test --workspace --release` passed at the
  start of this session (incl. `tests/g4.rs` 8/8, `g2_assurance.rs` 8/8), and
  `python3 scripts/differential_g4.py` passed 23/23 and
  `python3 -m unittest tests.test_g4` passed 6/6. During the session another
  process began editing `crates/omnix-compiler/src/{hir,mir,syntax}.rs`
  (mtimes 11:44–11:45 UTC) and a re-run of `cargo test` then failed to compile
  (6x E0277 in mir.rs). All benchmark numbers use the 10:54 prebuilt binary
  and are unaffected; the current source tree's build state must be
  re-verified once that edit lands. This document is the only file changed
  by this acceptance pass.

## Benchmark vs G3 (same workloads, G3 recorded vs G4 fresh)

| Workload | Compile ms G3→G4 | Binary B G3→G4 | Exec ms G3→G4 |
|---|---:|---:|---:|
| fib_recursive_24 | 184 → 762 (4.1x) | 16,776 → 38,752 (2.31x) | 1.67 → 1.57 (0.94x, noise) |
| loop_hash_2m | 98 → 762 (7.8x) | 16,744 → 38,712 (2.31x) | 19.55 → 21.68 (1.11x) |
| function_calls_500k | 115 → ~760* (6.6x) | 16,776 → 38,752 (2.31x) | 2.96 → 3.22 (1.09x) |
| string_concat_eq_200k | 95 → 770 (8.1x) | 16,888 → 38,856 (2.30x) | 20.57 → 27.36 (1.33x) |

\* function_calls compile median was outlier-contaminated (runs 813–1,699 ms);
~760 ms is the typical value across all programs (clean hello build median
739 ms over 9 runs, min 708 ms). Stripped G4 binaries: 30,792 B
(map program 34,888 B, unstripped 42,848 B).

Honest read:

- **Compile time is the big regression: ~0.74 s per program vs ~0.1 s at G3.**
  Decomposition (hello, median of 9): `omnix-rs check` 1.6 ms; full
  `omnix-rs build` 739 ms; `gcc -O2 -c runtime.c` alone 701 ms (95% of the
  build); `gcc -O0 -c runtime.c` 161 ms. Cause: `build_executable`
  (crates/omnix-codegen/src/lib.rs) writes the whole embedded runtime.c and
  recompiles it at -O2 on every build, with no caching and no
  `-ffunction-sections`/`--gc-sections`, so every binary also carries every
  builtin (hence 2.3x size even for fib). Fix is mechanical and should be
  G4-exit blocking: cache the compiled runtime object keyed by runtime
  source hash + cc + flags (or ship it precompiled), and/or gc-sections.
  Expected recovery to roughly G3 compile times; not implemented here
  (doc-only pass).
- Scalar execution is roughly preserved (fib flat, loop/calls ~+10%, within
  shared-VM noise of a real small regression). String concat/eq regressed
  33% vs G3 (20.6→27.4 ms): every concat now also registers in the arena.
- Startup/footprint remain excellent: empty main 0.91 ms, hello-print
  1.03 ms (median of 51, whole process), compiler `--version` 1.57 ms,
  baseline peak RSS ~1.29 MB (same as C baseline). Binary 38.7 KB is still
  far under the 1 MiB footprint criterion, just 2.3x G3.

## G4 workloads (fresh Omnix vs recorded competitors)

Recorded competitor numbers from `benchmarks/g4/results.json` (same machine,
median of 7); fresh Omnix exec reproduced the recorded Omnix medians closely
(list 8.54 vs 8.50, map 32.58 vs 30.75, string 27.36 vs 27.45 ms), so the
recorded ratios stand.

| Workload | Omnix ms | C -O2 | Rust -O | Python | Omnix vs best native |
|---|---:|---:|---:|---:|---:|
| list_sort_sum_100k | 8.54 | 6.48 | 1.98 | 34.09 | 1.32x C, 4.31x Rust |
| map_put_get_50k | 32.58 | — (no std hashmap) | 17.45 | 56.04 | 1.87x Rust |
| string_concat_eq_200k | 27.36 | 12.46 | 11.23 | 54.05 | 2.20x C, 2.44x Rust |

Java/Go NOT_VERIFIED (no toolchain on this machine). Omnix checks
(overflow/bounds/depth/arena registration) are on; C/Rust are -O2/-O
unchecked, so ratios are not like-for-like safety — but even allowing for
that, strings/maps are not yet competitive. Map cost is dominated by
allocating a fresh key string per put/get (`int_to_string` + arena);
string cost by malloc-per-concat plus arena registration, no SSO/interning.

## Peak RSS and arena retention (scaled variants, VmHWM)

| Variant | Peak RSS | Note |
|---|---:|---|
| busy-loop baseline (no heap) | 1,288 KB | = C baseline 1,284 KB |
| fib(28) x20 | 1,264 KB | no heap growth |
| loop_hash 200M | 1,320 KB | scalar only |
| list_sort_sum 1M | 32,888 KB | live list is 8 MB; growth copies retained in arena |
| map_put_get 500k | 119,848 KB | key strings + entries retained |
| string_concat_eq 2M | 157,984 KB | live set ~1 string; ~79 B retained per iteration |

This is ADR 0003 working as documented — nothing is freed until exit — now
with numbers: a long-running program doing string work grows without bound
(2M trivial concats = 158 MB). That, not baseline footprint, is the memory
blocker for G5 (scoped arenas or ownership).

## Acceptance checklist vs G4 spec

Spec sources: REQUIREMENTS.md gate G4 ("ownership and core types"; exit:
formal ownership/borrow design, safe arrays/records/enums/Option/Result,
runtime contract instrumentation, resource cleanup; compile-fail ownership
suite, runtime tests, explicit unsafe audit, contract failures verified)
and docs/G4.md feature matrix. Status per category:

| Category (IDs) | Status | Evidence / gap |
|---|---|---|
| Core types Int/UInt/Float/Bool/String/Unit (LANG-02..05, LANG-08) | COMPLETE (supported subset) | Checked u64/i64, f64 IEEE, codepoint strings, explicit conversions; differential uint-overflow + float NaN/inf cases pass. Sized ints I8..U32, wrapping/saturating ops, grapheme ops, F32: MISSING (not in G4.md scope). Float print is fixed 6-decimal trimmed, ASCII-only case conversion. |
| Option/Result, exhaustive match (LANG-06, LANG-14, LANG-17) | PARTIAL | Implemented + exhaustiveness verified live (`OMX-COMP-001` JSON diagnostic on non-exhaustive match). No `?` propagation operator; payloads scalar/String only; no nested generics (demos use parallel columns). |
| Arrays/lists/maps/records/enums (LANG-07, STD-01) | PARTIAL | All implemented, insertion-order maps, bounds traps; 10 demos + 23/23 differential. Array is list-backed, foundational concrete instantiations only, no List<Record>, no tuples/slices/iterators. |
| Memory safety (PR-03, PR-05, MEM-04, MEM-05, MEM-11) | PARTIAL | Arena: no UAF/double-free/null/uninitialized by construction, checked bounds/arithmetic, alloc-failure trap OMX-RUNTIME-005, stable trap codes. No sanitizer/fuzz run this milestone; native step limit absent (documented deviation). |
| Ownership/borrowing/RAII (MEM-01..03) | DEFERRED (substituted) | ADR 0003 arena chosen over ownership/GC/RC with alternatives table; reference/aliasing semantics documented + tested. REQUIREMENTS G4 exit asks for ownership design + compile-fail ownership suite: not met, explicitly pushed to G5. Retention quantified above. |
| Unsafe audit (MEM-06, MEM-12) | PARTIAL | All Rust crates `#![forbid(unsafe_code)]`; the C runtime (535 lines) is the unaudited TCB — no formal audit inventory yet. |
| Contracts (VER-01..03) | MISSING | No requires/ensures/assert syntax or runtime contract instrumentation in compiler or oracle (grep-verified); assurance layer only records `runtime_contract` as an evidence kind. G4 exit criterion not met. |
| Effects + assurance emit (EFF-01, AI-06) | COMPLETE (scope) | Effects in HIR/MIR verifier; `check --emit assurance` verified live: schema/IR v2, per-function effects, unverified assumptions stated, no proof claim. Proof engine: DEFERRED G6. |
| IO / foundational stdlib (STD-01, STD-03 partial) | PARTIAL | args/env/read_line/file read/write/append/exists as Result values, string ops; no time/random/process/path APIs, no modules to organise a stdlib (G5). |
| Diagnostics (AGENT-01) | COMPLETE (scope) | Stable OMX codes, spans, `--json` verified live, parser recovery tests pass. No remediation hints/counterexamples yet. |
| Correctness evidence (QA-03/04/05/07) | PARTIAL | Fresh: differential_g4 23/23 oracle=MIR=native, cargo workspace tests green at session start, test_g4 6/6. G4 corpus is only 23 cases; pre-G4 425-case corpus not re-run this pass; no new fuzz/property/mutation evidence. |
| Performance/footprint (PR-08, PERF) | PARTIAL | Raw recorded + fresh data above. Compile-time and binary-size regressions vs G3; strings 2.2x C. Startup/RSS/binary still pass footprint criteria. |
| Portability (PLAT-01) | PARTIAL | Linux verified fresh. Windows/macOS exact-SHA G4 CI pending (docs/G4.md limitation 7); G3 candidate was green on all three, G4 is not yet. Queued is not pass. |
| Generics/closures/modules/traits (LANG-10/11/15/16/18) | DEFERRED G5 | Documented in G4.md matrix; foundational instantiations only. |
| Concurrency/async/networking (CON-*) | DEFERRED G5 | Not implemented; single-threaded arena. |
| Tooling LSP/formatter/debugger/packages (TOOL-*) | DEFERRED G5 | CLI check/run/build/emit only. |

## Updated scorecard (reproducible)

Same rubric as OMNIX-QUALITY-STANDARD.md (4 = production-grade for supported
scope with complete evidence; performance 4 requires within 1.5x of C on the
representative suite with checks on; footprint 4 requires startup <5 ms,
RSS <10 MiB, binary <1 MiB). Only changes justified by fresh evidence:

| Category | Was | Now | Justification |
|---|---:|---:|---|
| Correctness | 3 | 3 | 23/23 differential fresh; corpus still small, 425-case suite not re-run |
| Safety / memory | 3 | 3 | Arena guarantees hold; retention now quantified (158 MB/2M concats) — documented defect, G5-owned |
| Expressiveness | 3 | 3 | Unchanged; no generics/modules/closures |
| Performance | 4 | **3** | Fresh suite: loop 1.31x C, list 1.32x C, but string 2.20x C and map 1.87x Rust — fails the stated 1.5x criterion; compile time ~8x G3 |
| Footprint | 4 | 4 | Fresh evidence replaces prior claim: startup 0.91–1.03 ms, RSS 1.29 MB, binary 38.7 KB — all pass, despite 2.3x binary growth |
| Portability | 3 | 3 | G4 exact-SHA Windows/macOS CI still pending |
| Diagnostics | 4 | 4 | JSON diagnostic verified live this pass |
| AI assurance | 3 | 3 | Assurance emit verified live; contracts/proof still absent |
| Standard library | 2 | 2 | Foundational builtins only |
| Tooling | 1 | 1 | CLI only |
| Concurrency | 0 | 0 | Not implemented |
| Maturity | 1 | 1 | No release/license decision |
| Ecosystem (separate) | 1 | 1 | — |
| Community/hiring (separate) | 0 | 0 | — |

This table is the proposed replacement scorecard for
OMNIX-QUALITY-STANDARD.md; that file was not edited in this doc-only pass.

## Blockers before unconditional G4 exit (priority order)

1. Re-verify the source tree builds/tests green after the in-flight
   hir/mir/syntax edit, then exact-SHA CI on Linux/Windows/macOS incl.
   native differential (workflow upload needs founder Chrome).
2. Cache/precompile the C runtime object (and/or gc-sections): restore
   compile time from ~740 ms toward G3's ~100 ms and shrink binaries.
   Re-benchmark with `scripts/benchmark_native.py` + `benchmark_g4.py`
   and commit fresh raw results.
3. Founder decision on the two unmet REQUIREMENTS G4 exit items —
   ownership (arena substitution) and contracts (missing) — either accept
   ADR 0003 + deferral explicitly in REQUIREMENTS.md, or keep G4 open.
   Currently docs/G4.md says PARTIAL and REQUIREMENTS still demands both;
   they should not silently diverge.
4. String/map allocation work (interning/SSO/scoped arena) or an explicit
   accepted performance limitation; re-run RSS scaled variants to show
   retention bounded or documented per-workload.
5. Expand G4 differential corpus beyond 23 cases and re-run the 425-case
   pre-G4 native corpus on the G4 compiler.
