# Omnix G4 report — PARTIAL candidate (28 Dec 2026)

Verdict: **PARTIAL**. G4 language/memory/runtime implemented and locally
verified; exact-SHA CI on Linux/Windows/macOS and founder review pending.
No self-merge, no public release. G3 PR #3 (25a6e2f) remains draft and
is not bypassed; G4 branch is based on it.

## Evidence (local, this candidate tree)

- Rust workspace tests, Python oracle tests, clippy `-D warnings`, fmt:
  see PR description for exact counts at candidate SHA.
- Differential: pre-G4 corpus oracle=MIR and oracle=native; G4 corpus
  23/23 oracle=MIR=native including all 10 demos, malformed, bounds,
  UInt overflow, Float NaN/inf, match expression, aliasing.
- 10 demos in examples/g4/ written in Omnix, deterministic, agree on
  Python oracle, Rust MIR interpreter and native executable.
- Memory: ADR 0003 hybrid conservative GC; hash-indexed insertion-ordered maps in
  native runtime and MIR interpreter.
- Quality: OMNIX-QUALITY-STANDARD.md scorecard; no category claimed
  5/5, below-4 categories have owning gates.

## G4 benchmarks (benchmarks/g4/results.json, raw runs kept)

Whole-process wall ms incl. startup, median of 7, output asserted.
Linux x86_64, Python 3.12.3. Java/Go NOT_VERIFIED (no toolchain here).
C map omitted: no standard hashmap, not equivalent.

| Workload | Omnix native | C -O2 | Rust -O | Python |
|---|---:|---:|---:|---:|
| list sort+sum 100k | 8.50 | 6.48 | 1.98 | 34.09 |
| map put/get 50k | 30.75 | — | 17.45 | 56.04 |
| string concat/eq 200k | 27.45 | 12.46 | 11.23 | 54.05 |

Honest read: collections/strings are usable but not yet competitive
with Rust/C; string allocation and map key allocation dominate.
G3 scalar results (loop 1.18x C) are in benchmarks/native/results.json.

## Deferred / NOT_VERIFIED

- Exact-SHA G4 CI Windows/macOS (queued is not pass).
- CI workflow adding differential_g4.py: proposed in
  docs/ci-proposed.yml; workflow upload needs founder Chrome
  (GitHub integration lacks Workflows permission).
- User generics, closures, modules/packages, concurrency/async,
  networking, LSP/formatter/debugger: G5.
- Conservative GC retention possible via stale root patterns; ownership refinement future.
- Mathematical proof: not claimed; assurance artifact states
  unverified assumptions explicitly.
