# ADR 0002: Cranelift as first G3 native backend

Status: ACCEPTED — founder approval 28 Dec 2026 (Cranelift as
first native backend), after measured spike evaluation
(spikes/cranelift/). G2 exit remains conditional on green CI on
all platforms; no full native-compilation claim until actual
Omnix source produces a verified standalone executable.
No public release without approval.

## Context
G3 = native MVP (COMP-08/13, PR-04/09). MIR v1 verified before
lowering (COMP-06). Checked arithmetic, observable effects and trap
behaviour must be preserved; safety/verification never optimised
away for benchmarks.

## Decision
Cranelift (exact version pinned in spike Cargo.lock) behind a
COMP-13 backend interface trait:
`Backend { fn compile(&MirProgram, target) -> Result<ObjectFile> }`.
LLVM remains a later optimising backend behind the same interface.
Custom emitter and C transpile rejected (docs/G3.md).

## Consequences
- Pure-Rust dependency; CI needs no LLVM install (macOS/Windows).
- Peak codegen below LLVM; acceptable for MVP, measured in spike.
- Runtime (print, strings, trap reporting with span) remains ours;
  string representation UTF-8 bytes+length (LANG-04) precedes runtime.
- API churn risk: pin exact version, commit Cargo.lock, isolate
  Cranelift types inside the backend crate.
