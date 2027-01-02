# G4 final blocker resolution (28 Dec 2026)

Candidate: 5869be52fa81abc63100a24746fa3f94f8985134 (base 3094f45, CI 52298181911 5 pass/2 fail fmt/2 cancelled). Follow-up push adds _GNU_SOURCE + stress evidence.
PR #4 draft, branch muse/g4-language-memory. No merge/G5/release.

Update 29 Dec 2026 (candidate `b19ebed` content, uncommitted local):
QA-D10 is resolved by alignment with founder conditional approval
(`docs/G4-D10.md`); the QA table below is aligned to the audited
disposition in `docs/G4-DEFECT-DISPOSITION.md`, which is now the
authoritative per-defect record (several rows previously read FIXED
where the audit found PARTIAL residuals — see that file).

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
| QA-D4 invalid UTF-8 | PARTIAL: arg/env/read_line -> None native+MIR, CLI args_os OMX-CLI-001 no panic; oracle argv surrogates still reach arg() |
| QA-D5 oracle conversions | FIXED earlier (strict regex/range) |
| QA-D6 whitespace conversions | PARTIAL: native+oracle strip space/tab/nl/cr; MIR trim() strips broader Unicode whitespace |
| QA-D7 hex float | FIXED earlier native rejection |
| QA-D8 aliases | FIXED: map_remove/map_contains/map_len/contains all engines, regression test |
| QA-D9 lexer whitespace | PARTIAL: U+001D fixed (oracle explicit ASCII whitespace); diagnostic-code precedence residual unverified |
| QA-D10 step counting | FIXED by alignment + founder conditional approval 29 Dec (`docs/G4-D10.md`); interpreter accounting is NOT a native security boundary; native no-step-limit remains separate deviation DEV-NATIVE-STEP |
| A6 budget | PARTIAL: native 1 GiB live-byte budget fixed; interp/oracle have no total allocation budget, join/read bypass max_string_bytes |
| A7 IO/NUL | PARTIAL: NUL path rejection all engines; error-message fidelity, file_exists divergence, non-atomic write remain |
| A8 hash collision | PARTIAL: native per-process ASLR-derived seed (not CSPRNG), no collision stress test; MIR HashMap SipHash; oracle dict |
| B1 type param truncation | FIXED earlier |
| B2 array invariant | PARTIAL: positive length verifier; Array<->List dest/builtin-argument aliasing still allowed, length-vs-list backing still runtime |
| B3 heap constants | FIXED earlier |
| B4 unreachable CFG | PARTIAL: terminator/branch/return validation all blocks; dominance/definedness still skipped in unreachable blocks |
| B5 transitive effects | FIXED earlier |
| B6 malformed MIR panic | PARTIAL: fuzz evidence prior; verifier hardened; interp silent-no-op type mismatches and unwrap/indexing remain |
| B7 portability/temp | PARTIAL: exclusive unpredictable build dir; cache integrity/ownership + shared-temp fallback, endian/32-bit, max_string_bytes i64 cast remain |

## CI workflow
docs/ci-proposed.yml includes differential_g4.py all OS; active workflow
upload requires founder Chrome (Workflows permission). Exact-SHA CI
must be observed after push; queued/cancelled is not pass.

## GO/NO-GO
NO-GO until: exact-SHA 9/9 CI green incl macOS + differential_g4 in
active workflow, completed 1h checksum-verified stress evidence
(not re-verified in the 29 Dec docs pass; conflicting shorter-run
records in `docs/G4-RECOVERY-PERF.md` stand until reconciled),
PARTIAL defects in `docs/G4-DEFECT-DISPOSITION.md` fixed or formally
accepted at their owner gates, and founder review. QA-D10 is no
longer a blocker; DEV-NATIVE-STEP (native has no step limit) blocks
any untrusted-code/DoS-resistance claim, not G4 exit by itself.
