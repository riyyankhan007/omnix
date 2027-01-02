# G4 performance / QA / contracts pass (28 Dec 2026)

Candidate pushed to PR #4 (`muse/g4-language-memory`): `cb8171bdf735b319e896961c26b20a26424bc9e2`
(on top of checkpoint `50cfd4c`, CI run 52289380829: 7 pass / 2 macOS cancelled).
Exact-SHA CI for `cb8171b` must be observed on GitHub; queued/cancelled is not pass.
Proposed workflow `docs/ci-proposed.yml` adds `differential_g4.py` on all OS;
upload needs founder Chrome (integration lacks Workflows permission).

## Performance fixes

- **Runtime object cache** (`crates/omnix-codegen/src/lib.rs`): embedded
  runtime.c compiled once, cached under `~/.cache/omnix-runtime-v1`
  (override `OMNIX_CACHE_DIR`), key = FNV-1a(runtime source + cc + flags
  version). `-ffunction-sections` + `--gc-sections` (Linux) /
  `-dead_strip` (macOS) / `/Gy`+`/OPT:REF` (cl) drops unused builtins.
  Build dir is unpredictable + `create_dir` (no pre-planted symlink, B7).
  Cold build ~1.1 s (includes runtime compile), **warm build 35 ms**
  (was ~762 ms; G3 ~98 ms — warm is within 1.5x G3, in fact faster).
  Hello binary 38,752 -> 16,824 B.
- **Bump arena** (`runtime.c`): 64 KiB chunks, 16 B alignment, no
  per-object malloc/registry. 1 GiB total budget traps OMX-RUNTIME-005;
  checked size arithmetic.
- **Strings**: empty-operand concat identity (immutable, safe),
  pointer-equality fast path. Full SSO deferred: it changes the pointer
  ABI across codegen/runtime/interp; bump allocation captured most of
  the win (string bench below).
- **Map**: chunked FNV hash with length mixing; `map_remove` reindexes
  in place (was retaining a fresh slot array per remove).
- Checked arithmetic / bounds / traps unchanged.

## Benchmarks (median of 7, output asserted, checks on)

G4 suite (`benchmarks/g4/results.json`), before -> after:
list_sort_sum_100k 8.54 -> 8.31 ms (C 6.11, 1.36x C);
map_put_get_50k 32.58 -> 27.92 ms (Rust 21.37 this run, 1.31x);
string_concat_eq_200k 27.36 -> 16.24 ms (C 12.90, 1.26x C).
Native suite (`benchmarks/native/results.json`): fib24 1.69 ms
(C 1.09, 1.55x), loop_hash_2m 20.25 (C 16.41, 1.23x),
function_calls_500k 2.88 (C 2.05, 1.40x), string 14.54 (C 13.17, 1.10x).
Representative suite is ~1.5x C except fib at 1.55x on a shared VM;
performance score stays **3/5** until exact-SHA CI + quieter rerun
justify 4. No cherry-picking: all workloads reported.

## Contracts (VER)

Implemented runtime-checked `requires` / `ensures` / `assert` / `old(param)`
/ `result`, desugared in both parsers (Rust + Python oracle) to an
`assert` builtin (OMX-CONTRACT-001 trap, span-accurate) so HIR/MIR/
verifier/codegen/interp share semantics. Contract expressions must be
side-effect free: calls rejected except `old(param)` in ensures.
Status: **runtime-checked, not proven** — no SMT/proof claim (G6).
Differential cases: contract-ok, requires-fail, ensures-old-fail,
assert-fail, impure-rejected in `scripts/differential_g4.py` (28 cases).

## Security disposition (A6-A8, B1-B7)

Fixed: A6 allocation budget + checked sizes; strict UTF-8 validation in
read_file (overlong/surrogate/>U+10FFFF rejected); B1 IR type-param
truncation aliasing rejected; B3 heap constants rejected by verifier;
B5 transitive call effects enforced; B7 secure build temp dir + cache
outside shared /tmp. Partial/deferred: A7 IO error-message fidelity,
A8 hash seed (deterministic hash retained; insertion order unaffected,
adversarial-key DoS documented), B2 array invariant, B4 unreachable
blocks, B6 malformed-MIR panic surface, B7 big-endian/32-bit targets.
TCB: Rust crates forbid unsafe; C runtime (~570 lines) is the TCB.

## Memory

ADR 0003 revisited (addendum): arena retained for G4, hybrid
arena+ownership is G5 target. Retention-until-exit remains the honest
limitation, now bounded by the 1 GiB budget trap. 1-hour
bounded-live-data stress: see `benchmarks/g4/memory-stress.json`
(RSS trend sampled every 30 s).

## GO / NO-GO

**NO-GO for G4 exit / merge yet**: exact-SHA CI all 9 jobs incl. macOS
+ differential_g4 workflow upload (founder Chrome), QA evidence
completion, founder review. No G5, no release.
