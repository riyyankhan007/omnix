# Omnix master roadmap G1–G12

Status: founder update 30 Dec 2026. This file is the single gate map.
History is preserved in `docs/G1.md`…`docs/G4*.md`, ADRs and
`REQUIREMENTS.md` (original G1–G7 numbering); where numbering differs,
this file wins for planning and the old text remains as history.
Approval flags: **[F]** founder approval required before merge/release/
breaking change; **[R]** research/prototype only until approved.

## Verified baseline (30 Dec 2026)

- G1 merged (`a70e9b0`, merge `88b87e4`), G2 merged (`5778058`,
  merge `5ba5593`), G3 merged to main `0e59cac` (candidate `25a6e2f`,
  CI 8/9, macOS Python 3.12 cancelled — founder-authorized merge
  exception, verification not waived, still monitored).
- G4 PR #4 draft, retargeted to main. Prior candidate `3a7b2db`
  exact-SHA CI 9/9; any new candidate needs fresh exact-SHA CI.
- Evidence: differential 419/419, native 425/425, G4 28/28, GC harness
  7,554 checks ASan/UBSan, 1h checksum stress flat 48.6MiB bounded.
- Performance **3/5**: scalar near C/Blood, allocation/collections
  2–10x behind (see competitive benchmark). Native execution is
  **not safe for untrusted programs** (no native step/fuel limit).
- Priority: **finish G4 first.** Later gates are planning, not
  permission to start implementation that bypasses G4 exit.

## Gates

| Gate | Theme | Exit criteria (evidence, exact SHA) | Depends |
|---|---|---|---|
| G1 | Reference baseline hardening | semantics freeze, limits, conformance, CI — **done/merged** | — |
| G2 | Rust frontend + verified MIR | differential vs oracle, malformed IR rejected — **done/merged** | G1 |
| G3 | Cranelift native MVP | standalone executables, native differential — **done/merged (exception noted)** | G2 |
| G4 | Language completeness + memory safety | types/collections/records/enums/match/IO, GC correctness, defect register closed or formally dispositioned, exact-SHA CI 9/9, 1h checksum stress, founder merge approval **[F]** | G3 |
| G5 | Ownership-first, GC-optional memory | escape analysis, origin-inferred borrowing, stack/SSO/views, region, deterministic drop, explicit Shared RC, selective Gc only on demand **[R→F for breaking semantics]**; alloc-free strings/collections; performance ≥4/5 evidence | G4 |
| G6 | AI assurance + verification | contracts MONITORED→PROVEN fragment, SMT integration, intent verification, capability security, native fuel, UNKNOWN blocks release | G4, G5 semantics |
| G7 | Concurrency | structured concurrency, async, data-race prevention by construction, multicore stress, deterministic tests | G5 ownership, G6 effects |
| G8 | Interoperability | C/Rust/Python FFI handles-not-pointers, WASM, GPU research **[R]**, ABI stability | G5, G7 |
| G9 | Tooling + stdlib depth | modules/packages, generics/closures complete, formatter/LSP/debugger, incremental compilation, foundational stdlib production-grade | G5 |
| G10 | Self-hosting | compiler in Omnix staged A–D, bootstrap reproducibility, oracle retained for differential | G7–G9 |
| G11 | Hardening / 1.0 readiness | security review, fuzz/sanitizer CI, signed reproducible releases, migration/edition policy, license/trademark **[F]** | G6, G9 |
| G12 | Ecosystem | registry, packages, integrations, community — adoption tracked separately from intrinsic quality | G11 |

## Architecture direction

Ownership-first, GC-optional hybrid (ADR 0004, conditionally approved
research): stack/SSO/views → owned → region → explicit `Shared` RC
(atomic only when provably crossing threads) → selective precise `Gc`
for cyclic graphs on demonstrated demand. Observable semantics frozen;
tier assignment unobservable; UNKNOWN demotes, never passes. No
breaking aliasing/value-semantic change without compatibility evidence
+ founder approval **[F]**.

## Competitor: Blood

Blood (anomalyco/blood, pre-alpha) is the benchmark to match: ownership
without GC/lifetimes, typed effects, incremental check, structured
concurrency, self-hosting, agent-first tooling. Measured: Blood wins
runtime allocation/collections/string/map; Omnix wins assurance
artifacts, binary size, verified differential. Adopt ideas
independently (SSO, headerless collections, view borrows, effects,
incremental MIR) — do not copy or rewrite. Blood checker gaps and
unaudited crypto mean speed ≠ safety equivalence.

## Targets (aspirational, not claims)

≥4/5 every intrinsic category (OMNIX-QUALITY-STANDARD.md), 5/5 where
independently justified; within 1.5x C representative suite checks-on;
startup <5ms, RSS <10MiB, binary <1MiB hello-class. Targets never
justify weakening safety or inflating scores.

## Benchmark discipline

Equivalent workloads/inputs/optimization/correctness, identical stdout
asserted, median interleaved rounds, raw JSON + commands published,
compile/startup/RSS/binary reported, safety-guarantee differences
stated, failed runs included. No constant-folded or synthetic result
presented as general performance.

## Governance

No self-merge, no release, no constitution/requirements weakening, no
irreversible semantic change without founder approval. PARTIAL is not
PASS. Missing evidence is UNKNOWN. Every gate exit: exact SHA, CI
link, test counts, defects, benchmarks, GO/NO-GO.
