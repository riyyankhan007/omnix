# G4 contracts — status, minimal sound design, security disposition (28 Dec 2026)

Verdict: **contracts are absent; G4 exit remains NO-GO under REQUIREMENTS.md
as written.** No `requires`/`ensures`/`assert` syntax, semantics, runtime
instrumentation, IR data model, or assurance reporting exists in the Rust
compiler, Cranelift backend, MIR interpreter, or Python oracle. The only
contract-adjacent machinery is the G1/G2 assurance layer, which knows
`runtime_contract` as an *evidence kind* and `precondition`/`postcondition`/
`invariant` as *intent-manifest property kinds* — labels that can describe a
contract, with nothing executable behind them. This matches
`docs/G4-ACCEPTANCE.md` ("Contracts (VER-01..03) | MISSING").

This document is investigation + design only. No compiler source was edited
(parallel perf work is in flight in the same files; snapshot read
2026-12-28 ~12:13 UTC). Recommendation in §5: **defer implementation until
the perf work lands and the founder approves contract syntax/semantics via
ADR, and either (a) implement the minimal scope in §4 plus amend
REQUIREMENTS to defer `old(...)`/invariants/proof explicitly, or (b) amend
REQUIREMENTS to move contracts out of the G4 gate.** Silently shipping G4 as
"complete" with contracts missing is not an option; neither is a rushed
desugar that loses the contract data model (§4.4).

## 1. What REQUIREMENTS.md demands

| ID | Requirement | Gate |
|---|---|---|
| PR-07 | Verifiable AI-generated code through contracts, effects, provenance, oracles, evidence | G1–G7 |
| §2.4 | Syntax illustration: `requires`/`ensures`/`effects []` between signature and body (`clamp` example). "Syntax shown is a design target; phase-specific grammar and verification semantics must be accepted before implementation. Contracts are not comments." | — |
| COMP-06 | Verify CFG/types/dominance/ownership/**effects/contracts** before/after passes; reject malformed IR | G2+ |
| STD-01 | Core primitives incl. **assertions** | G4 |
| AI-01 | Intent manifest linking requirement IDs to **typed contracts**, tests, effects, invariants, resource bounds | G2/G6 |
| VER-01 | Typed executable preconditions, postconditions, assertions, invariants. Bool; **pure, total/bounded, deterministic; no hidden effect or mutation**; explicit scope, checked failure | G2/G4 |
| VER-02 | Postconditions may reference `result` and pre-state via explicit `old(...)` snapshot semantics | G4 |
| VER-03 | Preconditions checked at unproven call boundaries, postconditions on normal returns unless proven; invariant construction/mutation/boundary rules | G4/G6 |
| VER-04..12 | Violation ≠ Result error (G6), refinement types (G6), solver IR/SMT (G6), loop invariants/variants (G6), release enforcement (G6/G7), proof certificates (R/G7) | G6+ |
| G2 exit | "effect/**contract data model**, intent validation" | G2 |
| G4 exit | "runtime contract instrumentation … **contract failures verified**" | G4 |
| §13/§14 | "contract syntax and precise semantics" listed as an open decision needing an ADR | — |

Two consequences. First, the G2 "contract data model" deliverable and the G4
"runtime contract instrumentation / contract failures verified" exit
criteria are both currently unmet — this is not only a G4 gap. Second,
REQUIREMENTS itself forbids implementing before the grammar/semantics are
accepted (§2.4, ADR list), so implementation needs a founder-approved ADR
first; this doc is the input to that decision, not a substitute for it.

The §8.3 example also fixes a semantic point any implementation must honour:
`absolute` with `requires x != -9223372036854775808`,
`ensures result >= 0`, and the relational ensures — checked Int arithmetic
must be modelled honestly (abs(INT64_MIN) is not representable), and a
deliberately wrong implementation (return 0) must fail the contract for
permitted nonzero inputs. That is the acceptance test shape in §6.

## 2. Evidence — grep status per layer

Commands run read-only against the tree (excluding `target/`, `.git`):

```sh
grep -rn -i -E 'requires|ensures|contract|assert' REQUIREMENTS.md docs/LANGUAGE.md docs/G4.md
grep -rn -i -E '\brequires\b|\bensures\b|\bcontract|\bassert\b|invariant|precondition|postcondition' \
  crates/*/src omnix tests examples scripts --include='*.rs' --include='*.py' --include='*.omx' --include='*.c'
grep -rn -E '\bassert(_eq|_ne)?\s*\(|assert_stmt|Assert' crates/omnix-compiler/src crates/omnix-codegen/src omnix docs/LANGUAGE.md
```

Results:

- **REQUIREMENTS.md**: the only `requires`/`ensures` occurrences in the repo
  are the two proposed-syntax examples (lines 94–95, 306–308). All other
  hits are requirement text (§1 table).
- **Rust compiler** (`syntax.rs`, `hir.rs`, `mir.rs`, `verify.rs`,
  `builtins.rs`, `ir_serde.rs`, `interp.rs`): zero contract hits. The word
  "requires" appears only inside English diagnostic strings (e.g.
  `hir.rs:552` "for requires a list/array"). Structural confirmation:
  - Lexer keyword table (`syntax.rs:406-424`): `fn let var if else while
    return true false struct enum match for` — no `requires`/`ensures`/
    `assert`/`old`/`invariant`. Those words lex as ordinary identifiers
    today (so adopting them as contextual keywords is not a breaking change
    for existing programs that use them as names *outside* contract
    position — see §4.1).
  - AST `Function { name, span, params, result, body }` (`syntax.rs:605`),
    `StmtKind` has no Assert variant (`syntax.rs:613`), `ExprKind` has no
    `old(...)` (`syntax.rs:682`).
  - `HirFunction` / `MirFunction` carry `effects: BTreeSet<&'static str>`
    and nothing contract-shaped (`hir.rs:103`, `mir.rs:62`). MIR
    `InstrKind` is Const/Copy/Binary/Unary/Call/Builtin/Print — no
    contract-check instruction, no trap instruction (`mir.rs:20`).
  - `builtins.rs` registry: no assert/contract builtin (full table read).
  - Trap codes in use: OMX-RUNTIME-001..005, OMX-LIMIT-000..007. No
    OMX-CONTRACT-* code exists anywhere.
- **Codegen/runtime** (`crates/omnix-codegen/src/lib.rs`, `runtime.c`):
  zero hits. `omnix_trap(code,line,col)` maps codes 1/2/3/4/5/7 to
  RUNTIME-001/002, LIMIT-003, RUNTIME-004/005, LIMIT-007, exits 101 —
  a contract trap would be a new code in this table.
- **Python oracle** (`omnix/core.py`): zero hits. `program()` parses
  `fn name(params) [-> T] block` directly (`core.py:212-222`); `stmt()`
  has no assert. A source file using the REQUIREMENTS syntax fails to
  parse in the oracle exactly as in the Rust compiler — at least the
  absence is consistent across all three implementations.
- **Assurance** (`assurance.rs`, `omnix/g1.py`, CLI emit): the *only*
  contract-adjacent code.
  - `assurance.rs:267,284` / `g1.py:170,515`: `"runtime_contract"` is a
    recognised evidence kind, satisfiable by status
    MONITORED/PROVEN/PROVEN_BOUNDED.
  - `assurance.rs:785-787` / `g1.py:173`: intent-manifest property kinds
    `postcondition`/`precondition`/`invariant` are accepted and validated
    as labels.
  - `check --emit assurance` (`crates/omnix-cli/src/main.rs:182-202`)
    emits per-function name/params/result/effects plus
    `unverified_assumptions` ("no mathematical proof claimed", …). It does
    not emit contracts (there are none to emit) and does not claim any
    runtime_contract evidence. Honest, but it means an intent manifest
    requiring `runtime_contract` evidence can never be satisfied by
    anything the toolchain produces today — only by an externally supplied
    evidence record.
- **Docs/examples/tests**: `docs/LANGUAGE.md` has no contract/assert
  mention (only trap documentation for indexing/arithmetic); `docs/G4.md`
  feature matrix and limitations register do not list contracts at all
  (neither implemented nor deferred — a documentation gap in itself);
  no `.omx` example or test uses contract syntax.

Summary: **absent at every layer, consistently.** There is no partial
implementation to complete; this is greenfield within the existing
pipeline, which is good news for design freedom and bad news for scope.

## 3. Why "just desugar it" is not sound

The tempting minimal hack — parse `requires e` as `if !e { trap }` at
function entry, `ensures e` before each return, `assert(e);` as a
statement, all in HIR — would produce correct *runtime behaviour* for
simple cases but fails REQUIREMENTS on four counts:

1. **No data model** (G2 exit, COMP-06): after desugaring, MIR/IR/assurance
   cannot distinguish a contract check from ordinary code. The verifier
   cannot verify contracts before/after passes; `--emit assurance` cannot
   list obligations or their MONITORED status; AI-01 manifest linkage to
   typed contracts has nothing to link to.
2. **Purity unenforceable**: VER-01 requires contract expressions to be
   pure/total/bounded with no hidden effect or mutation. If contracts are
   just expressions in the body, nothing stops `requires read_file(...)`
   or a mutating call unless HIR checks purity anyway — at which point
   contracts are already a distinct HIR concept and should be modelled
   as one.
3. **Blame/identity lost**: VER-04 (G6, but design now) requires contract
   violation distinguishable from Result errors and, by extension, from
   other traps, with precondition failure blaming the caller and
   postcondition failure blaming the callee. A generic trap loses kind,
   function, and clause identity.
4. **Proof path blocked**: VER-06/07 (G6) need obligations preserved into
   a solver-friendly IR. Desugared branches are not recoverable as
   obligations. Implementing desugar now means redoing it at G6.

So the minimal *sound* implementation keeps contracts explicit through
HIR → MIR → IR → assurance, even though v1 enforcement is purely runtime
(MONITORED, never PROVEN).

## 4. Minimal sound implementation scope (design, not code)

### 4.1 Syntax (ADR decision; proposal = REQUIREMENTS illustration)

```omnix
fn clamp(value: Int, low: Int, high: Int) -> Int
    requires low <= high
    ensures result >= low && result <= high
{
    if value < low { return low; }
    if value > high { return high; }
    return value;
}

fn main() {
    assert(clamp(5, 0, 10) == 5);
}
```

- `requires`/`ensures` are **contextual keywords** recognised only between
  the signature and the body brace, in that order, zero or more each.
  Existing programs using them as identifiers elsewhere keep working.
  `effects [...]` from the illustration is *not* adopted now (effects are
  currently inferred; declared-effect syntax is an EFF-02/G5 decision).
- `assert(expr);` is a statement. (STD-01 "assertions".)
- `result` is a reserved name inside `ensures` only; a parameter named
  `result` in a function with any `ensures` is a compile error
  (OMX-COMP-001), as is `result` anywhere else.
- Contracts on `main` are rejected in v1 (no params; Unit result);
  `assert` inside `main` covers the use case. `ensures` on a Unit-returning
  function is rejected (`result` would be Unit, uncomparable) — revisit if
  a use case appears.
- No `old(...)`, no invariants (struct/loop), no refinement types in v1.
  That makes v1 a **partial** VER-01/02/03 — see §5 for the required
  REQUIREMENTS amendment. Do not claim VER-01..03 complete.

### 4.2 Contract expression subset (purity/totality by construction)

VER-01's pure/total/bounded/deterministic is enforced by *restricting the
grammar*, not by analysing arbitrary expressions:

- Allowed: Bool/Int/UInt/Float literals; references to parameters (and, in
  `assert`, in-scope locals; in `ensures`, `result`); unary `!`/`-`;
  binary comparison, `&&`/`||` (existing short-circuit), and checked
  arithmetic `+ - * / %` on Int/UInt; parentheses. Type must be Bool.
- Forbidden (compile error with span, OMX-COMP-001 or new OMX-CONTRACT-004):
  any call (user or builtin — no recursion, no non-termination, no effect
  leakage; also no `print`), indexing, field access, list/map/record/enum
  values or literals, string concatenation. Heap values are excluded
  entirely in v1: parameters of heap type may exist on the function, but
  contract clauses may not reference them. This sidesteps aliasing
  (a `requires` over a list the caller mutates mid-call), snapshot/`old`
  semantics, and allocation-in-contract in one move.
- Float: comparisons allowed with IEEE semantics documented (`ensures
  result >= 0.0` is false for NaN, so a NaN return violates it — sound,
  and arguably the desired behaviour). Float arithmetic in contracts:
  allow, same checked/finite rules as body code, or forbid in v1 to keep
  the future solver fragment clean — ADR detail, either is sound at
  runtime.
- Evaluation failure inside a contract (overflow, div-by-zero in the
  clause itself) is a **contract-evaluation trap**, distinct from
  violation: the clause could not be evaluated, so neither "holds" nor
  "violated" may be claimed. Distinct code (proposal OMX-CONTRACT-003)
  so tests and assurance never confuse the two. Short-circuiting means
  `requires x != 0 && 10 / x > 1` is safe and idiomatic.
- Bounded: clause size bounded by existing AST/expr depth limits; no
  loops/calls ⇒ evaluation is O(clause size), total. Step-limit accounting
  in the MIR interpreter must charge contract evaluation like body code.

### 4.3 Semantics

- **Preconditions**: evaluated in source order at callee entry, on *every*
  call including recursion (v1 has no proof, so every boundary is
  "unproven" per VER-03). Failure traps before any body effect executes —
  fail-closed, no partial side effects from the callee. Blame: caller;
  diagnostic names function + clause span.
- **Postconditions**: evaluated in source order on every *normal* return
  path. Implementation must funnel returns: evaluate the return expression
  exactly once into a result local, check ensures against it, then return.
  Fallthrough-Unit and trap paths (overflow/bounds/IO trap in body) do not
  check ensures — VER-03 says normal returns; document that a trapping
  function makes no postcondition promise. Parameters referenced in
  `ensures` are the entry values (params are immutable bindings; scalar
  restriction makes this exact — no aliasing caveat needed in v1).
- **Assert**: evaluated at the statement point; failure traps; no
  continuation. Assert is not removable in any build profile in v1
  (VER-11 direction: enforcement on unless proven/policy exception;
  a `--no-contracts` flag, if ever added, must be reflected in the
  assurance artifact and invalidate `runtime_contract` evidence).
- **Trap identity** (new stable codes, registry update in diagnostics +
  LANGUAGE.md): proposal OMX-CONTRACT-001 precondition violated,
  -002 postcondition violated, -003 contract evaluation trap (overflow/
  div0 inside clause), -004 invalid contract (compile-time: non-Bool,
  impure, heap reference, `result` misuse). Runtime traps exit 101 like
  existing traps, format `line:col: OMX-CONTRACT-00X: <kind> violated in
  <fn>` identically in oracle, MIR interp, and native (span = clause span).
  Contract violation is never a Result/Option value (VER-04).
- **Effects**: contract evaluation adds no effects (pure subset). A
  function whose only "effect" would come from a contract clause is a
  compile error, not an effect. Transitive effect fixpoint unchanged.
- **Assurance**: `--emit assurance` gains per-function `contracts:
  [{kind, span, status: "monitored"}]`; `unverified_assumptions` gains
  "contracts runtime-checked, not proven" when any contract exists.
  Status is MONITORED only — never PROVEN/PROVEN_BOUNDED — so existing
  evidence-kind logic (`runtime_contract` satisfiable by MONITORED)
  becomes truthful for the first time. The emit must not auto-satisfy an
  intent-manifest obligation: manifest evidence still needs its bound
  record (AI-04); the artifact merely makes such a record producible.

### 4.4 Pipeline changes (scope estimate)

| Layer | Change |
|---|---|
| `syntax.rs` | Contextual `requires`/`ensures` in fn parser; `Function.contracts: Vec<ContractClause>`; `StmtKind::Assert(Expr)`; depth-limit accounting for clauses |
| `hir.rs` | Typecheck clauses in param scope (+`result` in ensures); purity/subset enforcement; `HirFunction.contracts`; assert statement checking |
| `mir.rs` | `MirFunction.contracts` (kind, span, Bool operand local) **or** explicit `InstrKind::ContractCheck { kind, cond }` placed at entry / pre-return / assert point. Instruction form preferred: verifier and codegen see placement; metadata form risks placement drift. Return funneling in lowering |
| `verify.rs` | Validate ContractCheck: cond local is Bool, defined/dominating, kind valid; reject contract checks in unreachable blocks (see B4); effects unchanged |
| `ir_serde.rs` | IR version 2 → 3 (new instr kind + clause spans); deserializer bounds + re-verify as today. Old IR rejected by version, not misread |
| `interp.rs` | Execute ContractCheck → OMX-CONTRACT-001/002 trap with clause span; charge step budget |
| codegen `lib.rs` + `runtime.c` | Branch on cond to `omnix_trap` with new codes (extend trap table; function name in message needs a string arg — extend trap ABI or encode kind only and keep name in oracle/interp; parity of *code + span + exit* is the contract, message text parity preferred) |
| `omnix/core.py` (oracle) | Same grammar, subset checks, semantics, codes — independently implemented, not transliterated lowering |
| CLI assurance emit | Contracts list + assumption line (§4.3) |
| Docs | LANGUAGE.md contract section; G4.md matrix/limitations; REQUIREMENTS amendment (§5); ADR for syntax/semantics |
| Tests | §6 matrix in differential corpus + compile-fail corpus + IR fuzz seeds |

That is ~10 files across every layer — a focused milestone chunk, not a
patch. It touches exactly the files the parallel perf work is editing
(`syntax.rs`/`hir.rs`/`mir.rs`/`runtime.c`/codegen), which is the practical
reason to sequence it after perf lands rather than interleave.

Explicitly out of v1 scope: `old(...)` (VER-02), struct/loop invariants
(VER-01/03 invariant part, VER-08), refinement types (VER-05), SMT/proof
(VER-06/07/12), heap-value contracts, contract inheritance (no traits yet),
declared `effects [...]` syntax, contract removal/optimisation.

## 5. GO / NO-GO implication

- **G4 exit: NO-GO** (unchanged, now with contracts as a named blocker
  alongside ownership substitution, arena retention, CI, compile-time
  regression). REQUIREMENTS G4 exit requires "runtime contract
  instrumentation … contract failures verified"; none exists. G2's
  "contract data model" is likewise unmet, so this cannot be waved
  through as a G4-only deferral without amending both gates.
- **Two honest paths, founder's choice:**
  1. **Implement §4 after perf + ADR**, and amend REQUIREMENTS to move
     `old(...)`, invariants, and proof explicitly to G6 (VER-02 and the
     invariant parts of VER-01/03 re-gated), so v1 scope = gate scope.
     G4 then still needs the ownership decision (ADR 0003 substitution)
     ratified in REQUIREMENTS before exit.
  2. **Defer contracts wholesale** to G5/G6 by amending REQUIREMENTS
     (G2 data model, G4 exit, VER-01..03 gates, STD-01 assertions) and
     recording the deferral in G4.md's limitations register (currently
     silent). G4 remains PARTIAL for other reasons; contracts stop being
     a hidden blocker and become a tracked one.
- **Not acceptable:** claiming VER-01..03 or G4 complete on the basis of
  the assurance evidence-kind labels, or shipping a desugar-only
  implementation (§3) and calling it the contract data model.
- Sequencing recommendation: path 1 if AI-assurance differentiation is the
  product bet (PR-07; contracts are the flagship of §8 and currently the
  largest spec-vs-code gap after ownership); path 2 if G4 exit speed
  matters more. Either way, do not start code before the ADR (§2.4) and
  before perf work vacates the shared files.

## 6. Test design — success and failure

All runtime cases run as differential triples (Python oracle = MIR interp
= native): stdout, stderr (code + span), exit code byte-identical.
Compile-fail cases assert diagnostic code + span in both Rust and oracle.

**Success (must pass):**
1. `clamp` from §4.1: in-range, below, above, `low == high`, negative
   range; multiple `requires`/`ensures` clauses all holding.
2. `absolute` from REQUIREMENTS §8.3: `x > 0`, `x < 0`, `x == 0`,
   `x == INT64_MAX`; ensures relational clause holds.
3. Recursion with contracts (e.g. factorial `requires n >= 0`,
   `ensures result >= 1`): precondition checked at every recursive entry.
4. `assert(true);`, assert over locals mutated before the assert (value at
   point), assert inside loop/branch/match arm.
5. Short-circuit guard: `requires x != 0 && 10 / x > 1` called with
   `x == 0` ⇒ precondition *violation* (001), not evaluation trap.
6. UInt/Bool/Float clauses; Float NaN return against
   `ensures result >= 0.0` ⇒ violation (documented IEEE behaviour).
7. Function with heap params + scalar contract (clause references only
   scalars) compiles and runs; contract-free programs byte-identical
   behaviour to today (no regression in existing 425/23 corpora).
8. Assurance emit lists contracts as `monitored`; intent manifest
   requiring `runtime_contract` + MONITORED record validates; bare status
   without bound evidence still blocks (existing G1 behaviour preserved).

**Failure (must trap/reject exactly as specified):**
9. Precondition violated: `clamp(5, 10, 0)` ⇒ OMX-CONTRACT-001, clause
   span, exit 101, *no body side effect* (print in body must not appear).
10. Postcondition violated: deliberately wrong `absolute` returning 0 for
    nonzero input (REQUIREMENTS §8.3 mutation) ⇒ OMX-CONTRACT-002;
    wrong-branch clamp returning `value` out of range ⇒ 002. Every return
    path tested (early return, fallthrough, match-expression return).
11. Assert violated ⇒ 001/002-class trap per final code assignment,
    assert span; assert after a print preserves prior stdout.
12. Contract-evaluation trap: `requires 10 / x > 1` with `x == 0` (no
    short-circuit guard) ⇒ OMX-CONTRACT-003, *not* 001; overflow inside
    ensures (`result + 1 > 0` at INT64_MAX) ⇒ 003.
13. Compile-fail: non-Bool clause; clause calling user/builtin/print;
    clause referencing list/map/record param, indexing, field access,
    string concat; `result` in `requires`; param named `result` with
    ensures; ensures on Unit fn; contracts on `main`; `requires` after
    `ensures`; clause referencing unknown name / body local.
14. Trap-in-body bypass: function with ensures that overflows before
    returning ⇒ OMX-RUNTIME-001, no contract code (documented semantics).
15. Malformed IR (fuzz/serde): ContractCheck with non-Bool cond,
    undefined cond local, invalid kind, in unreachable block, truncated/
    version-2 IR ⇒ verifier/deserializer rejection, no panic, no native
    crash. Byte-flip fuzz seeds include contract-bearing IR.
16. Limits: clause at expr-depth limit accepted, beyond rejected with
    OMX-LIMIT-006 in both parsers (Windows 1 MiB stack regression shape);
    step-limit accounting includes contract evaluation in interp.
17. Mutation strength (ORA-07 preview): flipping `<=` to `<` in clamp
    ensures, dropping a clause, weakening `result >= 0` to `result >= -1`
    in absolute — each mutant must be killed by the corpus above.

## 7. Security defect disposition — A6–A8, B1–B7

Source: `docs/G4-STABILIZATION-ARENA.md` (static audit). A1–A5 were fixed
and probe-verified in `docs/G4-STABILIZATION.md`; A6–A8/B1–B7 were left
open there. Each item below was re-checked against the current tree
(read-only grep, ~12:13 UTC 28 Dec, perf work in flight — line refs may
drift). Disposition key: **FIX-BEFORE-EXIT** = blocks any "G4 stabilized/
complete" claim; **DEFER-G5** = acceptable for PARTIAL/short-lived scope
if documented; **ACCEPT** = documented limitation, no fix planned.

| ID | Defect (current evidence) | Disposition |
|---|---|---|
| A6 | No total allocation budget. `max_string_bytes=100_000` enforced only on concat + literals (`interp.rs:842`, `syntax.rs:363`, oracle `core.py:891`); `str_join`/`str_split`/`read_file`/`read_line` bypass it; arena retention-until-exit unbounded (bump arena now, `runtime.c:33-68` — registry multiplier gone, retention unchanged); `map_remove` still reallocates full slot index per remove (`runtime.c:330`); native has no step limit. | **FIX-BEFORE-EXIT for long-running claim; DEFER-G5 otherwise.** Minimum: enforce `max_string_bytes` on join/read paths + total-arena byte budget trapping OMX-LIMIT-003/005, reuse slot index in place on `map_remove`. Until then ADR 0003 NO-GO for long-running stands and must stay in every report. |
| A7 | IO error fidelity. Hardcoded `"cannot read/write {path}: No such file or directory"` regardless of errno in all three implementations (`runtime.c:499,506,523`, `interp.rs:710,728`, `core.py:808,817`); native `file_exists` is `fopen`-based (unreadable ⇒ false, directory ⇒ true) vs interp `Path::exists` (`interp.rs:731`); 512 B message truncation native only; embedded NUL truncates native paths/env/parse via `str_to_c` (`runtime.c:449`) while interp sees the full string; partial `write_file` non-atomic everywhere. | **FIX-BEFORE-EXIT** (correctness/divergence on ordinary IO, cheap): propagate errno/`io::ErrorKind` into the message identically in all three, `stat`-based `file_exists`, reject embedded NUL in path/env args as Err, differential IO-failure cases (arena doc §7.14–16). Atomic write: DEFER-G5, document. |
| A8 | Hash DoS. Native map hash is deterministic FNV-1a variant, unseeded (`runtime.c:259-264`); adversarial keys can force O(n²) probing. Interp index uses seeded std HashMap. Iteration is insertion-ordered, so a per-process seed would not change observable order — only timing. | **DEFER-G5 / ACCEPT for G4 scope** with explicit threat-model note: safe only if map keys are not attacker-controlled. Fix when networking/server use lands (G5): per-process random seed (getrandom/`rand_s`), keep insertion-order contract, add collision stress test. Do not claim DoS resistance before then. |
| B1 | IR type-parameter truncation. `ir_serde.rs:290-317`: `param ≤ 100_000` accepted, then `param as u16` — `Record(65537)` deserializes as `Record(1)`, `ArrayInt(65536)` as `ArrayInt(0)`; non-zero params on scalar tags ignored. Silent type aliasing in untrusted IR, the exact input the bounded deserializer + re-verify barrier exists for. | **FIX-BEFORE-EXIT, trivial:** reject `param > u16::MAX` for Array/Record/Enum tags and `param != 0` for scalar tags; add round-trip rejection tests (arena §7.8). No design decision needed. |
| B2 | Fixed-array invariant unenforced. Verifier allows Array↔List dest/arg mismatches (`verify.rs:425-463`), so verified MIR can `push` onto `Array<Int,3>` or alias an array as `ListInt` and mutate it. Consistent native vs interp (both list-backed) but violates the `Array<T,N>` contract in LANGUAGE.md/G4.md. | **FIX-BEFORE-EXIT** (contract claim): narrow the exception to index/len-style read builtins only, reject mutating builtins and Array→List copies in verifier; or amend docs to define Array as list alias — not recommended, it deletes the type's meaning. Add verified-MIR negative tests. |
| B3 | Heap constants. In-memory MIR `Const(List/Record/…)` passes verifier; interp clones the same `Rc` per execution (mutation persists across calls), codegen rejects `"heap constant in MIR"` (`codegen lib.rs:373`). Deserializer rejects heap const tags, so reachability is in-memory construction only — but the verifier is the claimed barrier. | **FIX-BEFORE-EXIT, trivial:** verifier rejects non-scalar `Const` (allow Int/UInt/Float/Bool/String/Unit only, matching deserializer). Negative test with hand-built MIR. |
| B4 | Unreachable blocks. `check_use` skips dominance in unreachable blocks (`verify.rs:298-300`); codegen still emits them and may `use_var` undefined locals (CLIF verifier error or panic — NOT_VERIFIED). Interp never executes them. | **FIX-BEFORE-EXIT:** verifier rejects unreachable blocks containing instructions/uses, or codegen skips unreachable blocks entirely (preferred: both — verifier strict, codegen defensive). Test: hand-built MIR with undefined local in unreachable block must reject, never panic. Interacts with §4.4 ContractCheck placement. |
| B5 | Effects not transitive in verifier. **Partially fixed since the arena audit:** source path now computes transitive effects by fixpoint in HIR (`hir.rs` "EFF-01 transitive fixpoint"), so source-compiled assurance is correct. But the MIR verifier still only propagates `output` across calls (`verify.rs:396-398,500-502`); direct builtin effects are checked (`verify.rs:438-443`). Hand-built/deserialized MIR can therefore understate filesystem/input/environment/allocation/mutation, and assurance over untrusted IR can lie. | **FIX-BEFORE-EXIT:** verifier computes transitive closure over the call graph (same fixpoint) and requires summary ⊇ closure for all effects. Test: MIR caller omitting transitive `filesystem` rejected. Until fixed, assurance claims must be scoped to source-compiled programs. |
| B6 | Panic/silent-no-op surface on malformed MIR if verifier is bypassed/regresses: unchecked indexing (`a[0]`/`a[1]` throughout `interp.rs` builtin dispatch, `block.term.unwrap()` `interp.rs:132`), `record_make` zip zero-fill, interp silently no-ops type-mismatched builtins (push on wrong type = Unit, len = 0) where native dereferences garbage — divergence that masks verifier bugs instead of trapping OMX-RUNTIME-003. | **FIX-BEFORE-EXIT for the silent-no-op half** (interp must trap OMX-RUNTIME-003 on type mismatch — masking is worse than crashing); **DEFER-G5 for exhaustive panic-proofing** provided B1/B3/B4/B5 land and IR byte-flip fuzz (arena §7.10) runs in CI with no-panic assertion. Revisit if untrusted IR becomes a supported input surface beyond deserializer+verifier. |
| B7 | Codegen portability + temp-path security. String-literal length little-endian (`codegen lib.rs:101`, wrong on big-endian); heap pointers as i64 across builtin ABI (32-bit targets truncate/fail CLIF); `max_string_bytes as i64` unchecked (`lib.rs:442`, overflow ⇒ negative limit ⇒ "no limit" in runtime); predictable build temp dir `omnix-build-{pid}-{counter}` with `create_dir_all` + `remove_dir_all` (`lib.rs:938-939,1020`) — pre-planted symlink in shared `/tmp` redirects writes/deletes. **Worse since the audit:** the new runtime-object cache defaults to predictable shared-temp `omnix-runtime-cache-v1` (`lib.rs:955-970`) and links a pre-existing `runtime-{hash}.o` without integrity check — a pre-planted object is linked into the user's binary (code execution), not just file redirection. | **FIX-BEFORE-EXIT for temp/cache paths** (real local security, cheap): exclusive-create private temp dir (mkdtemp semantics, 0700), cache under per-user cache dir with 0700 + verify ownership, never link an object the build did not just produce or cannot authenticate; validate `max_string_bytes` fits i64 in `Limits::validate`. **DEFER** endian/32-bit until such targets are claimed (document Tier-1 = 64-bit LE today); reject unsupported targets explicitly instead of miscompiling. |

Net: B1, B3, B5 (verifier half), B7 (temp/cache), A7 are small,
design-free fixes that should land before any stabilization claim; B2/B4
need a verifier decision each; A6 bounds the long-running claim; A8 and
the B6/B7 portability tails are legitimately G5. None of A6–A8/B1–B7 is
fixed by the contracts work in §4, and contracts work must not be used to
defer B1/B3/B5/B7 — they are independent, cheaper, and two of them
(B1, B7-cache) are the only items in this table with a plausible
attacker story today (untrusted IR, shared `/tmp`).

## 8. What was not done

- No compiler/oracle/runtime source edited; no tests run (design/audit
  pass; parallel perf work owns the tree). Dynamic evidence for §6/§7
  test matrices is outstanding by construction — they are specifications
  for the implementation pass, not results.
- Contract syntax/semantics above are a proposal for the ADR REQUIREMENTS
  demands (§2.4, §14), not an approved decision. Founder approval needed
  on: contextual-keyword syntax, scalar-only v1 subset, trap codes,
  `main`/Unit restrictions, and path 1 vs path 2 in §5.
