# G4 finalization + G5 preparation — 30 Dec 2026

Verdict: **NO-GO for unconditional G4 exit / merge yet.** No self-merge,
no release, no full G5. PR #4 retargeted to main (G3 merged `0e59cac`,
macOS Python 3.12 exception monitored, not waived).

## What changed in this candidate

Defects A6/A7/A8/B2/B4/B6/B7/QA-D4/QA-D6/QA-D9 fixed as detailed in
`docs/G4-DEFECT-DISPOSITION.md` finalization addendum, with named
regressions (`crates/omnix-compiler/tests/g4_defects.rs` 8 tests,
`tests/test_g4_defects.py` 5 tests). Declaration validation added to
verifier. Roadmap G1–G12 (`docs/ROADMAP.md`), architecture
(`docs/ARCHITECTURE.md`), README/REQUIREMENTS/quality scorecard
consolidated without deleting history.

## Verification (this candidate, local Linux)

- Rust workspace tests: 51 passed. Python: 106 + 5 new = 111.
- Clippy `--all-targets -D warnings` clean, fmt clean.
- Differential 419/419, G4 differential 28/28 (oracle=MIR=native).
- GC harness 7,554 checks, -O0/-O2/-O3 + ASan/UBSan clean.
- Native differential 425 and fresh 1h checksum stress: see final
  report; prior candidate evidence does not carry over automatically.
- Exact-SHA CI 9/9 for this candidate: **pending push/CI observation**.
  Prior `3a7b2db` 9/9 does not cover changed code.

## Competitive position

Blood/C/C++/Rust/Go/Java/Python benchmark (raw results in workspace
competitive report): scalar/float near native league, startup/binary/
compile strengths; allocation 9.9x Blood, list push 8.4x, map 4.5x,
sort 3.2x, string 1.9x behind. Performance **3/5**. Safety guarantees
not equivalent; Blood pre-alpha checker gaps.

## G5 proposal

Hybrid ownership-first GC-optional (ADR 0004 + G5 proposal):
stack/SSO/views → owned → region → explicit Shared RC → selective Gc
on demand; alloc-free strings/collections; escape analysis
diagnostic-first; no breaking aliasing/value change without
compatibility evidence + founder approval.

## Remaining blockers / decisions

1. Exact-SHA CI 9/9 (Linux/Windows/macOS) for this candidate.
2. Fresh 1h checksum stress on this candidate.
3. G3 macOS Python 3.12 check outcome (monitor).
4. Founder G4 merge authorization after 1–3.
5. Performance 3/5 < 4/5 target — G5 owning gate, not hidden.
6. DEV-NATIVE-STEP: native not safe for untrusted programs (G6 fuel).
7. Atomic write, adversarial hash stress: deferred with gates named.
