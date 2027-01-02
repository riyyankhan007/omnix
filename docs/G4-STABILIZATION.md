# G4 stabilization — Windows stack-overflow fix (28 Dec 2026)

> **Status pointer (29 Dec 2026):** historical evidence snapshot. Current per-defect disposition: `docs/G4-DEFECT-DISPOSITION.md` (QA-D10 fixed by alignment + founder conditional approval; several defects below are now FIXED, others PARTIAL — do not read this file as current status).

## Root cause (run 52285829545, job 161696971122, candidate cd48616)

Differential failed 417/419 on `fuzz/deep_not.omx` and
`fuzz/deep_unary.omx`: Python oracle returns OMX-LIMIT-006, Rust
compiler aborted with a main-thread stack overflow on Windows.

Reproduced locally by limiting the stack to 1 MiB (the Windows
main-thread default) with the debug binary: overflow at expression
depth ~42, well below the deterministic limit of 100. Unoptimized
debug frames for the large recursive-descent / HIR / MIR match
functions are ~24 KB per nesting level, so depth 42 exhausts 1 MiB
before the depth limit (100) can fire. Release builds and Linux
(8 MiB stack) masked it. The same overflow affected valid programs:
90-deep calls, blocks, else-if chains, records and enums all aborted
at 1 MiB in debug. Else-if chains additionally had no depth counter
at all (`block_depth` does not count them).

## Fix (no stack-size increase, no fixture removal, limits unchanged)

1. **Lexer unary-run pre-check** (`syntax.rs`): mirrors the Python
   oracle's `check_source_limits` exactly — a prefix `!`/`-` run
   longer than `max_expr_depth` is rejected with OMX-LIMIT-006 during
   lexing, before recursive descent, deterministically on every
   platform and stack size.
2. **Iterative prefix parsing**: `prefix_expr` consumes a whole
   `!`/`-` run in a loop with identical logical depth accounting
   (including the i64::MIN literal special case).
3. **Frame-size reduction**: large match arms in the parser
   (`expr_inner`, `stmt_inner`), HIR (`expr_expected`, `stmt`, call
   constructors) and MIR lowering (`expr`) were extracted into
   `#[inline(never)]` helpers, so each recursion level carries only
   the locals of the arm actually taken. Postfix/binary loops and
   record/enum/call parsing were likewise split out.
4. **Deterministic depth guards**: statement nesting (else-if) and
   type nesting (`List<List<…>>`) now count against
   `max_ast_depth` and reject with OMX-LIMIT-006 before exhaustion.

Verified at 1 MiB stack, debug build: 500-deep unary/not/call/block/
else-if/record/enum/match all reject with OMX-LIMIT-005/006 (or the
same type error as the oracle); within-limit programs (96 unary,
90 calls, 90 blocks, 90 else-if, 50 match) compile and run.
Regression test: `deep_nesting_stack_safe` in
`crates/omnix-compiler/tests/g2.rs` (runs on Windows CI).

## Arena audit defects fixed in the same pass

From `docs/G4-STABILIZATION-ARENA.md` (static audit), A1–A5 fixed and
probe-verified native == MIR:

- A1 `range(INT64_MIN, INT64_MAX)` signed-overflow UB (native) /
  debug panic (interp) → unsigned span check; both trap
  OMX-LIMIT-003.
- A2 `string_to_int` overflow saturated to INT64_MAX native
  (`strtoll` without errno) → ERANGE returns Err, matching interp.
- A3 `read_file` on a directory returned Ok("") native (missing
  `ferror`) → Err, matching interp.
- A4 `print(1.0e308)` truncated at 63 chars native (64 B buffer) →
  512 B buffer, byte-identical to interp.
- A5 `string_trim` ASCII-only native → full Unicode whitespace set
  (Rust `char::is_whitespace`), matching interp.

Remaining audit items (A6–A8, B1–B7 in the arena doc) are **not**
fixed: no total allocation budget, IO error-message fidelity,
unseeded map hash, IR type-parameter truncation, array invariant,
heap constants, unreachable-block codegen, non-transitive effects.
Arena retention-until-exit remains the documented ADR 0003
limitation: NO-GO for long-running programs.

## Evidence (local, this tree)

- Rust workspace: 38 tests pass (37 + new deep-nesting regression);
  `cargo fmt` clean; `cargo clippy --workspace --all-targets --
  -D warnings` clean.
- Python oracle: 104/104.
- Differential: 419/419 (oracle vs MIR), 23/23 G4
  (oracle = MIR = native), 425/425 native (stdout + status + trap
  code vs oracle and MIR).
- 10/10 G4 demos: native == MIR == Python oracle byte-identical
  stdout/stderr/status; spot-checked expected values (word
  frequency `the = 4`, student total 416, CSV total 505, ledger
  closing 192500, large-collection sum 49995000).
- Stress probe: 20k string concats (80,000 chars) + 50k map entries
  agree native/MIR.
- Benchmark vs G3 and acceptance checklist:
  `docs/G4-ACCEPTANCE.md` (compile-time regression ~8x from
  recompiling embedded runtime.c every build; binary 2.3x; scalar
  execution ~preserved; string concat +33%).

## CI / workflow status

Exact-SHA CI for the new candidate must be observed on GitHub after
push (Linux/Windows/macOS). The proposed workflow in
`docs/ci-proposed.yml` (adds `differential_g4.py`) still needs
upload via founder Chrome — the GitHub integration lacks Workflows
permission. Queued/cancelled jobs are not passes.

## Recommendation

**NO-GO for G4 exit / merge yet.** The Windows stack-overflow defect
is fixed with regression coverage, but G4 exit remains blocked on:
(1) green exact-SHA CI on all three platforms including the new
workflow, (2) arena audit items A6–A8/B1–B7 disposition, (3)
compile-time regression fix (runtime object caching), and
(4) founder review. PR #4 stays draft; no G5, no release.
