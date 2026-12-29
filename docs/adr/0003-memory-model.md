# ADR 0003 — G4 memory model: program arena with reference semantics

Status: implemented in G4 candidate, founder review pending.
Date: 28 Dec 2026.

## Decision

Heap values (String, List, Map, Option, Result, Record, Enum) are
arena-allocated. Safe Omnix code has no manual free, no pointers, no
null. Collections/records are reference types: assignment aliases, and
mutation through one alias is observable through another (documented
semantics, tested). List/Map growth updates a holder cell so aliases
never observe a stale buffer. All arena blocks are freed at normal
program exit (native: atexit registry; interpreters: host GC).

## Alternatives evaluated

| Model | Safety | Overhead | Predictability | AI/dev usability | Concurrency | Verdict |
|---|---|---|---|---|---|---|
| Rust-style ownership/borrowing | Excellent | Zero | High | Hard; large checker | Excellent | Deferred: needs lifetime design + generics maturity (G5 revisit) |
| Tracing GC (Go-style) | Excellent | Runtime + pauses | Medium | Easy | Good | Rejected for G4: mandatory managed runtime conflicts PR-04 footprint |
| Reference counting | Good (cycles leak) | Per-op atomic/non-atomic counts | High | Easy | Cycle/thread complexity | Rejected: cycles + count overhead, still leaks |
| Arena/region (chosen) | No UAF/double-free by construction | Allocation only | High | Easy | Single-threaded G4; arena per task later | **Chosen for G4** |
| Hybrid arena + ownership | Excellent | Low | High | Medium | Good | Target evolution G5 |

## Guarantees (supported safe subset)

No use-after-free, no double-free, no unchecked out-of-bounds (index
traps OMX-RUNTIME-004; get returns Option), no uninitialized reads
(verifier dominance), no null dereference (Option instead), defined
lifetimes (program duration), checked arithmetic, allocation failure
traps OMX-RUNTIME-005 (native) rather than UB.

## Limitations (honest)

Unreachable objects are retained until exit: long-running programs that
allocate unboundedly will grow. This is disqualifying for long-running
services and is the primary G5 memory work (ownership or scoped arenas).
No finalizers, no weak references, no cycle collection needed (no free).

## Addendum 28 Dec 2026 (G4 perf/security pass)

Revisited ownership/regional/RC/escape/hybrid: decision unchanged for
G4 (hybrid arena+ownership remains G5 target; RC cycles+overhead, GC
footprint, ownership checker scope). Improvements within arena model:
bump allocation from 64 KiB chunks (no per-object malloc/registry),
1 GiB total allocation budget trapping OMX-RUNTIME-005 instead of
unbounded growth/OOM, checked allocation sizes, map_remove reindexes
in place (no retained slot array per remove), empty-string concat
identity. Retention-until-exit remains: bounded-live-data programs
still grow O(total allocated) until budget trap. Compile-fail/memory
tests: differential_g4 contract/bounds cases + deep-nesting regression.

## Addendum 2 — 28 Dec 2026 (founder P0: reclamation not deferred)

Decision revised: hybrid scoped values over a conservative tracing
collector in the native runtime (no manual free/null in safe code).
Every heap block is registered; when allocation since the last
collection exceeds max(32 MiB, 2x live), roots (callee-saved registers
via setjmp, main-thread stack) and marked heap words are scanned,
unreachable blocks (including cycles and abandoned growth buffers)
are reclaimed to size-class free lists (32 MiB cap, excess to OS).
Allocation budget (1 GiB) applies to live bytes after collection.
Bounded-live-data programs therefore have bounded heap: string churn
2M iterations peaks ~5.4 MiB RSS (was ~158 MiB arena); stress program
RSS flat ~56.8 MiB at 500k iterations. Limitations: conservative roots
may retain blocks whose address pattern remains in a register/stack
slot/data word (retention, never premature free); interior pointers
are not roots (compiler/runtime never store them across allocation);
single-threaded; pauses proportional to registry size. MIR interpreter
uses Rc (cycles in interpreter values are not constructible in G4
types); Python oracle uses host GC. Ownership/borrowing remains a
possible future refinement, not a prerequisite for bounded memory.

## Addendum 3 — 29 Dec 2026 (GC recovery + D10 boundary)

- Interior pointers and one-past-the-end addresses **are** roots now;
  addendum 2's "interior pointers are not roots" is superseded by
  `docs/G4-GC-RECOVERY.md` (sorted interval index, fail-closed
  collection on metadata/stack-bounds failure, live-byte accounting
  by registered capacity, checked size arithmetic). Conservative
  retention (stale address-shaped words) remains; premature free is
  the failure mode the design refuses, at the cost of retention.
- Execution-step accounting (QA-D10, aligned across the Python
  oracle and Rust MIR interpreter, founder conditional approval
  29 Dec 2026, `docs/G4-D10.md`) is an interpreter development
  safeguard only. It is **not a native security boundary**: the
  native engine has no step limit (deviation DEV-NATIVE-STEP), so
  native CPU time and output volume are unbounded; only live heap
  is bounded, by the 1 GiB live-byte budget above. No memory-safety
  or DoS claim in this ADR rests on step accounting.
- Status remains: implemented in G4 candidate, founder review
  pending for unconditional G4 exit. The D10 conditional approval
  does not accept this ADR unconditionally, merge G4, or start G5.
