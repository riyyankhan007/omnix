# G4 final blocker resolution (28 Dec 2026)

Candidate: 5869be52fa81abc63100a24746fa3f94f8985134 (base 3094f45, CI 52298181911 5 pass/2 fail fmt/2 cancelled). Follow-up push adds _GNU_SOURCE + stress evidence.
PR #4 draft, branch muse/g4-language-memory. No merge/G5/release.

## Fixes
- cargo fmt --all (syntax.rs:1379), clippy -D warnings clean.
- Memory P0: hybrid conservative tracing GC (ADR 0003 addendum 2),
  bounded live-data heap, cycles reclaimed, live-byte budget.
  String churn 2M: ~5.4 MiB RSS (arena ~158 MiB). Stress RSS flat
  ~56.8 MiB at 500k iterations; 1h stress: 3900s, 778 samples, RSS median/max 57.5 MiB, quartile ratio 1.002, slope ~199 B/s (benchmarks/g4/stress-results.json + stress-rss.svg); terminated at duration, checksum verified on completing shorter runs.
- Contracts: typed obligations (kind/expr/Bool/span/runtime-checked)
  preserved AST->HIR->MIR, verifier-validated, assurance emit MONITORED.
- Hash: per-process seeded map hash (A8).
- Verifier: contract/array invariants, terminator targets in all blocks.

## QA disposition
| ID | Status |
|---|---|
| QA-D2 index assignment | FIXED earlier, regression in differential |
| QA-D3 for-in mutation | FIXED: snapshot semantics specified, all engines, regression test |
| QA-D4 invalid UTF-8 | FIXED: arg/env/read_line -> None all engines; CLI args_os, OMX-CLI-001, no panic |
| QA-D5 oracle conversions | FIXED earlier (strict regex/range) |
| QA-D6 whitespace conversions | FIXED: strip set aligned space/tab/nl/cr |
| QA-D7 hex float | FIXED earlier native rejection |
| QA-D8 aliases | FIXED: map_remove/map_contains/map_len/contains all engines, regression test |
| QA-D9 lexer whitespace | FIXED oracle explicit ASCII whitespace; diagnostic precedence residual documented |
| QA-D10 step counting | DOCUMENTED DEVIATION: stdout before OMX-LIMIT-007 may differ; needs founder approval as spec deviation |
| A6 budget | FIXED live-byte budget |
| A7 IO/NUL | FIXED NUL path rejection all engines; error-message fidelity partial |
| A8 hash collision | FIXED seeded hash native; MIR HashMap SipHash; oracle dict |
| B1 type param truncation | FIXED earlier |
| B2 array invariant | PARTIAL: positive length verifier; length-vs-list backing still runtime |
| B3 heap constants | FIXED earlier |
| B4 unreachable CFG | FIXED terminator/branch/return validation all blocks |
| B5 transitive effects | FIXED earlier |
| B6 malformed MIR panic | PARTIAL: fuzz evidence prior; verifier hardened |
| B7 portability/temp | FIXED earlier secure cache/temp |

## CI workflow
docs/ci-proposed.yml includes differential_g4.py all OS; active workflow
upload requires founder Chrome (Workflows permission). Exact-SHA CI
must be observed after push; queued/cancelled is not pass.

## GO/NO-GO
NO-GO until: exact-SHA 9/9 CI green incl macOS + differential_g4 in
active workflow, completed 1h stress evidence, founder review.
