# Omnix 0.1 semantics freeze

Status: FROZEN for 0.1, pending founder sign-off (sign-off is a gate;
this document does not claim it). Any change to frozen semantics requires
a dated founder-approved amendment, conformance-fixture updates, and a
version bump — never a silent change. G2 must preserve these semantics
exactly or amend them explicitly.

## Frozen language semantics (reference: docs/LANGUAGE.md, omnix/core.py)

- Programs are named functions; exactly one `fn main() -> Unit`
  (omitted return = Unit). No overloading; declaration order free.
  Parameters immutable; `print` takes one non-Unit value.
- Statements end with `;` except if/while blocks. Conditions are Bool,
  parentheses not required. `let` immutable, `var` mutable; every binding
  initialized, type inferred unless annotated. Lexical block scopes;
  same-scope duplicates rejected. Non-Unit functions return on all
  statically recognized paths (loops not guaranteed-return); unreachable
  code after guaranteed return rejected.
- Types: Int = signed 64-bit, Bool, String (immutable Unicode), Unit.
  No implicit conversions, no null. Unit bindings/parameters unsupported.
- Precedence low→high: `||`, `&&`, `== !=`, `< <= > >=`, `+ -`,
  `* / %`, unary `! -`. Binary left-associative; `&&`/`||` short-circuit.
- Checked arithmetic: overflow, division/modulo by zero trap
  (OMX-RUNTIME-*). Division truncates toward zero; modulo follows
  dividend sign. String: concatenation + equality. Bool: equality +
  logic. Int: arithmetic + comparison. Unit not comparable.
- String literals: JSON escapes, Unicode scalar values only. `//` line
  comments. Identifiers ASCII `[A-Za-z_][A-Za-z_0-9]*`. Decimal integer
  literals only; out-of-i64-range literals rejected at compile time.
- Whole-program type-check before any execution. Evaluation order and
  short-circuit behaviour are conformance-fixture pinned
  (tests/conformance/).

## Frozen resource/diagnostic semantics (G1)

- SEC-02/COMP-12 limits with stable OMX-LIMIT-*/OMX-SRC-* diagnostics:
  source 1,000,000 bytes, 200,000 tokens, nesting 200, string 100,000
  bytes, 10,000 functions, AST/expr depth 100 (defaults; CLI-overridable
  positive integers only). Invalid UTF-8/NUL/lone surrogates rejected.
- Execution safeguards: step limit default 1,000,000, call depth 64.
  Development safeguards, NOT a secure sandbox.
- AGENT-01/03: every compiler/runtime/IO/CLI error carries a stable
  OMX-* code; `--json` emits machine-readable diagnostic JSON for all.

## Frozen assurance semantics (G1 foundation, not G6)

- Evidence schema v2 canonical typed length-prefixed binding (AI-04);
  per-input hash metadata integrity verified; tampered/stale rejects.
- §8.5 policy: required evidence kinds are conjunctive — each kind needs
  its own independently validated record; bare status labels never
  satisfy evidence-required obligations; TESTED never satisfies proof;
  UNKNOWN/missing/FAILED/WAIVED/NOT_APPLICABLE/stale/tampered blocks.
- Intent manifest TOML: ADR 0001 technically recommended, founder
  approval pending — NOT accepted by this freeze.
- Oracle existence/containment/identity ≠ independence.

## Explicitly not frozen / not in 0.1

Native compilation, ownership/borrowing, concurrency, stdlib beyond
print, modules/imports, generics, floats, arrays/structs, FFI, package
manager, proof engine (G6). EFF-01 effect summary remains lexical-partial
pending typed HIR.

## Sign-off

- [ ] Founder semantics-freeze sign-off (name/date)
- [ ] Founder ADR 0001 / TOML acceptance (name/date)
