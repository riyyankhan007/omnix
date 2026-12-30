# Omnix architecture (consolidated)

Single entry point; detail lives in ADRs and gate docs, not duplicated
here. Roadmap: `docs/ROADMAP.md`. Requirements: `REQUIREMENTS.md`.
Quality: `OMNIX-QUALITY-STANDARD.md`. Constitution:
`docs/CONSTITUTION.md`.

## Pipeline (implemented G1–G4)

Source (.omx, UTF-8) → lexer (ASCII whitespace, stable OMX diagnostics)
→ parser/recovery → HIR (types, effects, contracts) → MIR CFG →
verifier (types, dominance incl. unreachable blocks, effects
transitive, declaration validation, Array contract) → Cranelift native
object → link embedded C runtime (conservative tracing GC, checked
arithmetic/bounds traps, IO) → standalone executable.
Python oracle + Rust MIR interpreter are differential references;
step accounting aligned (QA-D10) and is **not** a native security
boundary. Native CPU/output unbounded: not safe for untrusted code.

## Decisions

- ADR 0001 intent manifest (TOML), ADR 0002 Cranelift backend,
  ADR 0003 memory model (conservative GC + addenda: interior pointers
  are roots, metadata failure fail-closed), ADR 0004 G5 hybrid memory
  (conditionally approved research, not breaking implementation).
- Tier-1: 64-bit little-endian Linux/Windows/macOS. BE/32-bit rejected
  explicitly.
- Contracts runtime-checked, assurance MONITORED not PROVEN (G6).
- Effects summarized and verifier-checked; capability security G6.

## Future (planned, approval-gated)

G5 ownership/borrow/escape/region/selective GC+RC, alloc-free strings;
G6 SMT/intent/capabilities/native fuel; G7 structured concurrency/
async/races; G8 FFI/WASM; G9 modules/generics/tooling/incremental;
G10 self-hosting; G11 hardening; G12 ecosystem. See ROADMAP gates,
dependencies and approval flags. No stage bypasses G4 exit.
