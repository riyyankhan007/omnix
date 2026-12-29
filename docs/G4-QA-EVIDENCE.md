# G4 QA evidence (28 Dec 2026, 12:13–12:44 UTC)

> **Status pointer (29 Dec 2026):** historical evidence snapshot. Current per-defect disposition: `docs/G4-DEFECT-DISPOSITION.md` (QA-D10 fixed by alignment + founder conditional approval; several defects below are now FIXED, others PARTIAL — do not read this file as current status).

Independent QA pass over `~/workspace/omnix-build`. No source was edited by
this pass; the only files written are this document and
`benchmarks/g4/qa-results.json` (machine-readable copy of every count
below). Founder approval to run/build/test the repo was given 28 Dec.

**Verdict: PARTIAL — NO-GO for unconditional G4 exit on QA evidence.**
The core is strong (all suites, differentials, demos, property, fuzz,
IR/verifier mutation, ASan/UBSan, allocation failure), but three open
correctness defects block a clean sign-off: documented index assignment
missing in the Rust frontend (QA-D2), for-in mutation semantics diverging
between oracle and MIR/native (QA-D3), and invalid-UTF-8 input boundaries
including a MIR CLI panic on argv (QA-D4). Conversion/alias/lexer
divergences QA-D5…D9 sit behind them.

## Snapshot warning (concurrent edits during QA)

The tree moved under this pass. Two snapshots are reported honestly
instead of blending them:

- **As-found, ~12:13 UTC:** native build was broken (QA-D1). Cargo
  36/38, G4 differential 23/23 (pre-contracts), probes 126/136 with
  assert failures caused by oracle/Rust version skew mid-edit.
- **Final, 12:29–12:44 UTC:** after the concurrent perf pass (runtime
  object cache, bump arena) and contracts pass
  (`requires`/`ensures`/`assert`/`old`) landed 12:13–12:21 UTC, plus a
  further `syntax.rs` edit at 12:31 UTC. Cargo, `differential_g4.py` and
  the adversarial probes were re-run after that edit with identical
  results. Source hashes were stable 12:42–12:44 UTC.

Toolchain: cargo/rustc 1.101.0, Python 3.12.3, gcc 13.3.0, Linux x86_64.

## Suite results (final snapshot unless stated)

| Check | Result |
|---|---|
| `cargo test --workspace --no-fail-fast` | **38/38 pass, 0 warnings** (g3 codegen 3/3, g2 19/19, g2_assurance 8/8, g4 8/8), run twice |
| `python3 -m unittest discover -s tests` | **104/104 pass** |
| `scripts/differential.py` (oracle vs MIR) | **419/419** |
| `scripts/differential_native.py` (oracle = MIR = native) | **425/425** |
| `scripts/differential_g4.py` (10 demos + feature/malformed + 5 contract cases) | **28/28** (23/23 pre-contracts) |
| 10 demos, 3-way, independently computed expected values | **10/10, 155/155 expected checks** |
| Adversarial probes, 3-way (see below) | **141/149** (8 mismatches = QA-D2…D7) |
| Property tests, oracle vs MIR + independent expected | **300/300** |
| Parser fuzz (mutations + garbage + structural) | **2115/2127 agree, 0 panics, 0 unhandled oracle exceptions** |
| Invalid-IR deserialize fuzz | **16,000 mutations, 0 panics, 0 roundtrip failures**; 2,000 garbage, 0 accepted |
| Verifier direct MIR mutation | **3,000 mutations, 0 panics** (2,784 rejected, 216 benign accepted) |
| ASan/UBSan native runtime | **20/20 clean** incl. leak detection |
| Allocation failure under `ulimit -v` | **6/6 clean `OMX-RUNTIME-005`, exit 101, no segfault/abort** |

As-found snapshot for the record: cargo 36/38 (QA-D1), Python 104/104,
differential 419/419, differential_g4 23/23, native 425/425 (prebuilt
debug binary), demos 10/10, probes 126/136.

## Demos (examples/g4) — independent expected values

Expected values were recomputed in Python from the demo inputs (not copied
from the README), then each demo was run under oracle, MIR and native and
required to agree exactly on stdout and exit status.

| Demo | Checks | Independently verified key values |
|---|---:|---|
| word_frequency | 17/17 | 16 words, 11 unique, the=4, fox=2, dog=2, first-seen order |
| student_records | 15/15 | total 416, avg 83.2, top Esha 97, sorted median 85, Asha 88→92 B→A honours |
| inventory | 13/13 | 62 units, 26178 cents, avg 422.225806, low stock gadget/gizmo, restock 3→23 |
| csv_processor | 9/9 | bytes written = exact CSV length, total 505, avg 126.25, largest cherries 240, missing file = handled Err |
| sorting_searching | 12/12 | LCG list recomputed, sorted sum 105271, median 5613 at index 10, mean 5263.55, absent search −1 |
| json_subset_parser | 13/13 | 4 fields (2 string, 2 int), int sum 134, array + bad int rejected as Err |
| financial_ledger | 15/15 | 5 applied / 1 rejected (500000 overdraft), closing 192500, 4% interest 7700, statement bytes exact |
| task_manager | 10/10 | 6 tasks, 2 done, 33.333333%, next "Tag release" priority 1, save/load bytes exact |
| unicode_processor | 29/29 | codepoint `string_len` per sample (accented Latin, Devanagari, Japanese, emoji), split/join on ` • ` → 4 pieces |
| large_collection | 22/22 | 10,000 list sum 49995000 before/after sort, 5000 evens, 2,000-entry map sum 1999000, overwrite returns previous 42 |

## Adversarial probes (149 cases, oracle = MIR = native)

Covered: aliasing (list/record/map via assignment, function argument,
return value; map_keys copy isolation; string immutability), lifetime
(returned collections after 20k allocations), mutation during for-in,
collection edges (pop/remove/set/get at −1 and i64::MAX, sort with
duplicates/unicode, map overwrite/remove/reinsert order, empty and
unicode keys, 5,000-entry churn, 2,000 long-common-prefix keys, range
edges/huge/MIN..MAX, arrays), Unicode (combining marks, ZWJ/flag
codepoints, slice/get bounds, empty-separator split, NBSP/ideographic
trim, ASCII-only case, cmp), numerics (i64/uint boundaries, NaN/inf/−0,
float formatting incl. 1e308 and 5e-324, conversion boundaries),
`string_to_int`/`string_to_float` edge strings, contracts
(requires/ensures/old/result, impure rejection, div-by-zero and overflow
inside contracts, multiple clauses), match exhaustiveness/duplicates,
scope/shadowing, recursion depth 1000, mutual recursion, short-circuit
and evaluation order, IO (missing file, directory read/write, invalid
UTF-8 and NUL files, append/exists, env, args, read_line variants), and
20 malformed programs. 141/149 agree exactly on status + stdout + trap
code; the 8 mismatches are QA-D2…D7 below. Contracts and `assert` pass
in all three engines on the final snapshot.

## Property and fuzz

- Property (seeded, expected values computed independently):
  arithmetic 80/80, sort 60/60, map put/remove/get with insertion order
  60/60, string split/join/len/bytes 60/60, float ops 40/40.
- Parser fuzz: 1,500 seeded mutations (byte flips, truncations,
  deletions, insertions, slice replacement) of the 10 demos plus feature
  seeds — 1,488 agree oracle vs MIR; 12 mismatches = 10 step-limit
  stdout divergences (QA-D10), 1 oracle whitespace acceptance (QA-D9),
  1 diagnostic-code precedence difference (QA-D9). 600 random-garbage /
  token-soup inputs: 600/600 agree. 27 structural cases (nesting to
  5,000, 5,000-term chains, 100k literal, 20k comments): 27/27.
  **Zero MIR panics and zero unhandled oracle exceptions in all 2,127.**
- Invalid IR: 16,000 seeded mutations (bit flips, byte sets,
  truncations, multi-byte + trailing) of serialized MIR from 4 seeds —
  2,838 accepted (benign span/name/constant fields), 13,162 rejected,
  **0 panics**, every accepted IR re-verified and re-serialized
  identically (0 roundtrip failures), accepted programs ran to
  completion (2,813) or controlled trap (25). 2,000 pure-garbage
  inputs: 0 accepted, 0 panics.
- Verifier: 3,000 direct MIR field mutations — 2,784 rejected, 216
  accepted (benign), **0 panics** in verifier or interpreter.

## Sanitizers and allocation failure

ASan/UBSan (`gcc -g -O1 -fsanitize=address,undefined
-fno-sanitize-recover=all`, leak detection on; object from current
codegen `compile_object` linked against current `runtime.c`, sha256
`275438ad…f27ad`): 20/20 clean — all 10 demos, 20k-entry map churn +
50k sort, string growth/slice/split, records/enums, floats, IO, 1M
range, bounds/overflow/div-zero traps (exit 101, stable codes), deep
recursion (`OMX-LIMIT-007`, exit 101). No sanitizer or leak findings.

Allocation failure: native list-push, string-list growth and map-put
loops under `ulimit -v` 64 MiB and 128 MiB — 6/6 trap
`OMX-RUNTIME-005` with exit 101, no segfault/abort/OOM-kill. String
doubling traps `OMX-LIMIT-003` at 131072 bytes
(`max_string_bytes=100000`) before allocation pressure.

## Defect register

- **QA-D1 (critical, fixed during QA):** at the 12:13 UTC snapshot
  `build_executable` never wrote `program.o` (unused `object`,
  `crates/omnix-codegen/src/lib.rs:933`); cargo 36/38 with both native
  g3 tests link-failing `OMX-COMP-008`. The concurrent perf pass fixed
  it; verified closed (cargo 38/38 twice, native differential 425/425).
  The existing g3 tests did catch it — keep them in CI.
- **QA-D2 (high, open):** index assignment is documented
  (`docs/LANGUAGE.md:34`, `docs/G4.md:23`) and the oracle implements it,
  but the Rust parser rejects `var xs=[1,2]; xs[0]=9;` with
  `OMX-COMP-001: expected ;` (ListInt and ListString). Native therefore
  lacks a documented feature; `set_int`/`set_string` are the workaround.
- **QA-D3 (medium-high, open, needs spec decision):** for-in mutation
  semantics diverge. Popping inside `for x in xs` over `[1,2,3,4,5]`:
  oracle iterates a snapshot and completes (sum 15, `[]`); MIR/native
  iterate by live index and trap `OMX-RUNTIME-004` after 3 iterations.
  Push-inside-for agreed across all three. Whichever semantics is
  chosen must be specified and made identical in all engines.
- **QA-D4 (high, open):** invalid UTF-8 at input boundaries.
  `read_line` with `0xFF 0xFE`: native returns `Some` raw bytes
  (violating the String UTF-8 invariant), oracle `OMX-SRC-001`, MIR
  `OMX-IO-001`. Invalid-UTF-8 argv: MIR CLI **panics** in
  `std::env::args` (exit 101, panic message, no OMX code), oracle
  `OMX-SRC-001` after partial output, native `Some` raw bytes.
  Invalid-UTF-8 env value: oracle `OMX-SRC-001`, MIR `None`, native
  `Some` raw bytes. One specified behaviour, enforced at every
  boundary, is needed; a panic on untrusted argv is the worst of it.
- **QA-D5 (medium, open):** oracle conversions accept Python-isms:
  `string_to_int("1_000")` → `Ok(1000)`, `string_to_int("9223372036854775808")`
  → `Ok(9223372036854775808)` (outside Int range),
  `string_to_float("1_000.5")` → `Ok(1000.5)`; MIR/native correctly Err.
- **QA-D6 (medium, open):** native conversion whitespace handling
  (C `strtoll`/`strtod` endptr): `string_to_int("  ")`/`("\t")` →
  native `Ok(0)`, `string_to_float("  ")` → native `Ok(0.0)`,
  oracle/MIR Err; conversely `string_to_int("5\n")` → oracle/MIR
  `Ok(5)`, native Err (only space/tab skipped natively).
- **QA-D7 (low-medium, open):** native `string_to_float("0x1p4")` →
  `Ok(16.0)` (C hex float); oracle/MIR Err.
- **QA-D8 (low-medium, open):** generic alias tables diverge:
  `map_remove` is unknown in both oracle and Rust (`map_remove_int`
  works; `docs/G4.md` lists map remove), while `map_contains`/`contains`
  on `MapStringString` work in Rust but are unknown-function in the
  oracle.
- **QA-D9 (low, open):** oracle lexer accepts U+001D as whitespace
  (Python regex `\s`); Rust `OMX-LEX-001`. Control character in a string
  combined with an earlier parse error: Rust reports `OMX-LEX-002`,
  oracle `OMX-COMP-001`.
- **QA-D10 (info, documented deviation):** step-limit counting differs,
  so stdout emitted before `OMX-LIMIT-007` differs between oracle and
  MIR (10/1,500 fuzz cases). `differential.py` already excludes
  step-limit boundaries; recorded here because it is observable.

## What was not verified

Windows/macOS exact-SHA CI (not run in this pass; queued/cancelled is
not pass), hash-collision adversarial timing against the deterministic
map hash (documented limitation), and long-running arena retention
beyond the allocation-failure traps above. No public release is implied
by this evidence.
