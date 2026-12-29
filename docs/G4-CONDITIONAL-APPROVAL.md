# G4 conditional approval execution (29 Dec 2026)

Founder conditionally approved D10 step-accounting semantics and G5
hybrid memory research direction. This is not unconditional G4
acceptance, not G5 implementation approval, and no merge/release.

## Candidate and CI

- Successor candidate `975ffc79bcab6c8eea16c6c01d4759730431bc89`
  on PR #4 `muse/g4-language-memory` (draft).
- Exact-SHA CI run 52557119593: **6 PASS / 0 FAIL / 3 CANCELLED**.
  Cancelled: all three macOS jobs (rust, Python 3.11, Python 3.12)
  at the 15-minute workflow limit. Ubuntu + Windows all pass,
  including Windows Rust (native differential + GC runtime path).
  9/9 is therefore NOT achieved; macOS interior-pointer/root
  verification remains unproven in CI. Rerun requires founder
  Chrome (connector has no Actions rerun tool).
- Previous `b19ebed` run 52500796535: 7 PASS / 2 macOS cancelled.
- G3 PR #3 `25a6e2f` run 52266841096 attempt 2: **8 PASS /
  1 cancelled** (macOS Python 3.12). Prepared for authorized
  merge once that job passes on rerun; not self-merged.

## One-hour stress (continuous, checksum-verified)

`benchmarks/g4/stress_1h.py` -> `stress-1h-results.json` +
`stress-1h.log`. Total **3732.5 s (62.21 min)**, all checksums
independently recomputed and verified, RSS sampled 1 s from /proc.

| phase | duration s | RSS max MiB | RSS end MiB | checksum |
|---|---:|---:|---:|---:|
| bounded | 1081.8 | 48.6 | 48.6 | 16682274 |
| growing | 802.7 | 329.7 | 139.3 | 522463649 |
| pressure | 675.8 | 184.9 | 171.1 | 940551888 |
| nested | 728.4 | 100.9 | 100.9 | 487802529 |
| gc_c | 443.9 | 119.4 | 64.1 | 901418183 |

GC C phase: 16,881 collections, 0 aborted, final live 800,512 B,
free 24,003,328 B, overflow 0. Bounded-live RSS flat at 48.6 MiB
(max = end). Growing-phase peak is threshold accumulation
(max(32 MiB, 2x live)) plus 32 B/block headers, released after.

## String performance

- Literal concatenation constant-folded in MIR lowering
  (`crates/omnix-compiler/src/mir.rs`): immutable strings, no
  observable difference; non-constant path unchanged.
  `string_concat_eq_200k`: 24.59 -> **2.17 ms** (C 12.89, Rust 11.78).
- Allocator fast path for small slab carves (identical accounting/
  registration). Variable-operand benchmark added so folding does
  not hide runtime cost: `string_var_concat_eq_200k` **25.64 ms**
  vs C 13.17 / Rust 11.78 — the variable path regression is NOT
  eliminated; it is the registered-allocation + 32 B header cost
  of reclamation. Performance stays **3/5**, no inflation.
- Full suite in `benchmarks/g4/recovery-results.json` (median 7,
  output asserted): list 7.12, map 29.46, fib 2.01, loop 19.20,
  calls 3.30 ms.

## Verification this pass

Rust 43/43, Python 106/106, fmt + clippy -D warnings clean,
differential 419/419, native 425/425, G4 28/28, GC runtime
7,554 checks at -O0/-O2/-O3 + ASan/UBSan clean (Linux).
Windows GC/native verified via CI rust job; macOS unverified
(cancelled, not failed).

## D10, defects, G5

- D10 docs updated; interpreter step accounting explicitly NOT a
  native security boundary, native has no step limit
  (DEV-NATIVE-STEP). See `docs/G4-D10.md`.
- Every audit defect dispositioned in
  `docs/G4-DEFECT-DISPOSITION.md` (FIXED with evidence, or
  PARTIAL/DEFERRED with reason, risk, owner gate). Several
  previously overstated FIXED rows corrected to PARTIAL.
- G5: ADR 0004 conditional research approval recorded; actual
  Omnix compiler benchmarks vs prototype tiers in
  `spikes/g5-memory/OMNIX_RESULTS.md`, aliasing compatibility
  breakage examples in `spikes/g5-memory/COMPATIBILITY.md`.
  No breaking aliasing/value change implemented.

## Verdict: NO-GO for G4 exit

Blockers: exact-SHA 9/9 CI (macOS cancellations), G3 merge
dependency (8/9, one cancelled job), PARTIAL defects in the
disposition table, variable-string performance. No self-merge,
no release, no full G5 until gates pass + founder approval.
