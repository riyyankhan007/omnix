# G2 Rust frontend/IR — architecture & execution plan (PLAN ONLY)

Status: prepared in parallel per founder directive. G2 implementation NOT
started; begins only after G1 gates pass (evidence-policy defects closed,
0.1 semantics freeze + ADR 0001 founder sign-off, macOS CI green on final
exact G1 SHA) and founder G2 approval. PR #1 stays draft until then.

## Goal

Replace the Python reference frontend with a Rust implementation that
preserves frozen 0.1 semantics (docs/SEMANTICS-FREEZE-0.1.md) exactly,
producing a typed HIR/IR suitable for G3 native codegen. Python reference
remains the conformance oracle during G2 (differential testing).

## Architecture (proposed workspace)

- `crates/omnix-syntax`: lexer/parser, span-carrying AST, SEC-02 limits
  enforced during lexing/parsing (no unbounded allocation; iterative
  depth checks mirroring G1 OMX-LIMIT-* codes).
- `crates/omnix-diagnostics`: stable OMX-* codes, human + JSON rendering
  (AGENT-01/03 parity with G1 schema v1 diagnostics).
- `crates/omnix-hir`: name resolution, type checking, typed HIR;
  EFF-01 effect summary becomes HIR-based (replacing lexical-partial).
- `crates/omnix-ir`: lowered IR (explicit control flow, checked i64 ops,
  traps as terminators) — design only in G2, codegen is G3.
- `crates/omnix-cli`: check/run parity with Python CLI incl. --json,
  limit flags validation.
- `crates/omnix-assurance`: port of G1 evidence/policy/manifest
  validation (canonical v2 bytes must be byte-identical; cross-language
  golden vectors from Python implementation).
- No unsafe in core crates (`#![forbid(unsafe_code)]`); zero mandatory
  runtime deps beyond std for syntax/hir; pinned toolchain file.

## Execution order

1. Golden-vector extraction: diagnostics, canonical evidence bytes,
   conformance fixtures exported from Python reference.
2. Syntax crate + differential parser tests vs Python on corpus+fuzz.
3. Diagnostics parity (codes/spans/JSON schema).
4. HIR/type-check parity; whole-program check before execution preserved.
5. IR design doc + lowering for frozen 0.1 subset; interpreter over IR
   for differential execution vs Python (same outputs/traps/order).
6. Assurance port with byte-identical evidence vectors; policy tests
   ported 1:1 (conjunctive kinds, bare-label rejection, tamper checks).
7. CI matrix ubuntu/windows/macos (macOS kept per founder decision;
   dedupe push/PR triggers + concurrency cancel-in-progress proposed to
   cut runner queue — workflow change needs founder Chrome upload, the
   GitHub integration lacks Workflows permission).
8. G2 exit review: differential conformance 100% on frozen corpus,
   fuzz parity, exact-SHA CI green incl. macOS, founder approval.

## Non-goals for G2

Native codegen (G3), ownership (G4), concurrency/tooling beyond CLI
parity (G5), proof engine (G6), semantics changes of any kind.
