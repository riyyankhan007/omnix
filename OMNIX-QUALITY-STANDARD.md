# Omnix Quality Standard (permanent)

Status: founder-directed 28 Dec 2026. Applies to every milestone.
Constitution-consistent: correctness, safety and evidence outrank speed,
ecosystem and promotion. This document never overrides REQUIREMENTS.md
gates or founder approvals; it defines how quality is measured within them.

## Target

- **>= 4/5 in every intrinsic scorecard category**, 5/5 where feasible.
- A category below 4 is a documented defect with an owning gate, not a
  marketing problem. Scores are never inflated, concealed or fabricated.
- Community/hiring is tracked separately: it is adoption, not intrinsic
  quality, and cannot raise or lower an intrinsic score.
- Priority order: completeness, correctness, safety, performance,
  portability, AI assurance — before ecosystem and promotion.
- Foundational standard library ships with the compiler; advanced
  libraries wait for stable foundations (G5+).

## Scoring rules (objective, reproducible)

Each score cites evidence: exact commit SHA, test/benchmark command, raw
result file, or CI run. No evidence = score cannot rise. Synthetic,
mocked, modelled and live-verified evidence are labelled distinctly.
Test counts alone never justify a score. Tradeoffs are documented in an
ADR with the rejected alternatives. The scorecard is updated every
milestone in this file; regressions lower the score in the same change.

| Score | Meaning |
|---|---|
| 0 | Absent |
| 1 | Prototype / demo only |
| 2 | Works for a narrow subset, known gaps |
| 3 | Solid for supported scope, gaps documented |
| 4 | Production-grade for supported scope, evidence complete |
| 5 | Best-in-class, independently verified |

## Categories and 4/5 criteria

| Category | 4/5 requires (objective) |
|---|---|
| Correctness | Differential oracle+MIR+native agreement on conformance, malformed, boundary and generated corpora; zero known wrong-result defects |
| Safety / memory | No UAF/double-free/OOB/uninitialized/null in safe subset, proven by construction + regression/fuzz tests; lifetimes documented |
| Expressiveness / completeness | Real applications writable without workarounds: data types, collections, errors, IO, modules |
| Performance | Within 1.5x of C on representative suite with safety checks on; raw data + methodology published |
| Footprint | Startup <5ms, RSS <10MiB, binary <1MiB for hello-world class programs |
| Portability | Green exact-SHA CI on Linux/Windows/macOS incl. native execution |
| Diagnostics | Stable codes, spans, JSON, recovery; invalid programs rejected pre-execution |
| AI assurance | Intent/evidence/policy machine-enforced; UNKNOWN blocks release; proof claims only with proof |
| Standard library | Foundational collections/strings/IO/errors complete, documented, tested |
| Tooling | Formatter, LSP, debugger, package manager, docs — each end-to-end tested |
| Concurrency | Safe-by-construction model, race-free safe subset, stress-tested |
| Maturity | Stable spec, signed releases, security policy, migration path |
| Ecosystem (separate) | Packages, FFI, integrations — after foundations |
| Community/hiring (separate) | Adoption metrics only; never intrinsic quality |

## Evidence scorecard

Updated: G4 finalization candidate (30 Dec 2026). G1/G2/G3 merged
(G3 exception: macOS Python cancelled, monitored). Prior G4 candidate
3a7b2db CI 9/9; new candidate needs fresh exact-SHA CI.

| Category | Score | Evidence / gap | Owning gate |
|---|---:|---|---|
| Correctness | 3 | 425/425 native differential (G3 corpus) + G4 demos agree Python/MIR/native; G4 corpus expansion pending | G4/G6 |
| Safety / memory | 3 | Conservative GC ADR 0003 + interior-pointer fix, checked bounds/arithmetic; native fuel absent, untrusted execution unsafe | G5/G6 |
| Expressiveness | 3 | Records/enums/Option/Result/match/collections/IO; no generics beyond foundational, no modules/closures | G5 |
| Performance | 3 | Scalar near C/Blood; allocation/collections 2-10x behind Blood/C (30 Dec competitive benchmark) | G5 |
| Footprint | 4 | 16.8KB binary, 1.36ms startup, 1.5MiB RSS (G3 measurements) | — |
| Portability | 3 | Prior G4 3a7b2db CI 9/9; G3 macOS Python exception monitored; new candidate CI pending | G4 |
| Diagnostics | 4 | Stable OMX codes, spans, JSON, parser recovery | G5 (LSP) |
| AI assurance | 3 | Evidence/policy/oracle enforced; proof engine not built | G6 |
| Standard library | 2 | Foundational builtins only; no modules/packages | G5 |
| Tooling | 1 | CLI check/run/build/emit; no formatter/LSP/debugger | G5 |
| Concurrency | 0 | Not implemented | G5 |
| Maturity | 1 | No public release, no license decision recorded in repo | G7 |
| Ecosystem (separate) | 1 | No packages/FFI | G5+ |
| Community/hiring (separate) | 0 | Pre-release; not intrinsic quality | — |

No category is claimed 5/5. Every score below 4 has an owning gate above.
