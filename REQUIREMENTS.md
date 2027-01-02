# Omnix — Master Product and Engineering Requirements

**Document revision:** 1.0-draft | **Baseline:** Omnix 0.1.0  
**Mission:** One language. Every possibility.  
**Product category:** Statically typed, safety-first, native-capable, AI-verifiable general-purpose language and integrated toolchain.  
**Status:** Proposed normative development requirements; not a claim that the features are implemented. Owner approval is required for material semantic, licensing, and scope changes.

## 0. Authority, terminology and current state

> Gate numbering update (30 Dec 2026): planning gates are now G1-G12 in `docs/ROADMAP.md` (G5 ownership/GC-optional, G6 assurance, G7 concurrency, G8 interop, G9 tooling, G10 self-hosting, G11 hardening, G12 ecosystem). Original G1-G7 text below is preserved history; ROADMAP wins for planning. No requirement is weakened by renumbering.

- This document is the implementation backlog and acceptance contract. The existing constitution governs principles; the published versioned language reference governs already released semantics. If any conflict exists, preserve released behavior until an approved ADR (architecture decision record) documents the change and migration.
- MUST / SHALL = mandatory for the specified milestone; SHOULD = preferred unless an ADR explains a deviation; MAY = optional. Every requirement is assigned an ID and a delivery gate.
- Gates: G1 = reference baseline hardening; G2 = Rust frontend and IR; G3 = native MVP; G4 = ownership and core types; G5 = modules, tooling, interoperability and concurrency; G6 = AI assurance and ecosystem hardening; G7 = production 1.0; R = experimental research, not a 1.0 promise. AI assurance starts at G1, not G6.
- Requirements are satisfied only by implementation, documented semantics and reproducible verification. A stub, README claim, ignored test, demo-only mock or unmeasured aspiration is not completion.
- At authoring: Python reference interpreter with 30 passing local tests, signed 64-bit checked Int, Bool/String/Unit, functions, lexical scope, simple static checking, arithmetic, loops, conditions and print. CI configuration exists; remote result not established. Native compiler, Rust implementation, memory ownership, dependency system, AI assurance and concurrency do not yet exist in the baseline.
- Out of scope for initial stable release: automatic conversion of arbitrary Python/Java/C++ programs, universal performance superiority, proven correctness of every arbitrary program, unrestricted GPU/embedded profiles, self-hosting, replacing every existing language or OS, arbitrary C++ ABI compatibility, automatic verification of arbitrary natural language intent.

## 1. Product requirements and design invariants

| ID | Requirement | Gate | Acceptance |
|---|---|---|---|
| PR-01 | One core language with stable semantics across permitted targets; target limitations explicit | G3 | Differential conformance succeeds for supported features |
| PR-02 | Statically typed, local type inference; no implicit dynamic fallback | G2 | Invalid types rejected before execution |
| PR-03 | Memory and thread safety in the safe subset; unsafe is explicit, scoped and auditable | G4/G5 | Compile-fail corpus plus runtime sanitizer/fuzz tests |
| PR-04 | High-performance native backend, not mandatory managed runtime | G3 | Real object/executable produced and executed without interpreter |
| PR-05 | Predictable allocations, arithmetic and evaluation order | G4 | Spec and observable tests for each rule |
| PR-06 | Consumer-quality errors, formatting, testing, packaging and editor support | G5 | CLI/LSP end-to-end developer journey passes |
| PR-07 | Verifiable AI-generated code through contracts, effects, provenance, independent oracles and evidence | G1–G7 | Sections 8–10 acceptance gates |
| PR-08 | Benchmark honesty; no unqualified fastest-language claims | G1+ | Raw data, environment and comparisons versioned |
| PR-09 | Offline-capable core tooling; no telemetry, network access or AI service required | G3 | Offline build/test with locked dependencies |
| PR-10 | Native ecosystem interoperation behind explicit trust boundaries | G5 | C ABI roundtrip with audited ownership |
| PR-11 | Stable migration and reproducible builds | G7 | Upgrade fixture, clean rebuild, release artifacts verified |

Non-negotiables: safe defaults, explicit mutation, no silent nulls, no unchecked signed integer overflow by default, no undefined behavior in safe code, no implicit effects in a declared pure context, no untrusted package execution during resolution, no falsified verification. Optimisation may not change observable semantics. All design changes must be traceable.

## 2. Language reference and proposed syntax

### 2.1 Source and grammar (LANG-01, G2)

- UTF-8 source, .omx extension, normalized line endings; invalid UTF-8 and invalid Unicode scalar escapes rejected.
- Retain ASCII identifiers in 0.x; Unicode identifiers require confusable/security ADR. Source spans contain byte offsets and line/column; tooling handles UTF-16 LSP positions correctly.
- Preserve 0.1 grammar: fn declarations, typed parameters, optional -> return type, braces, semicolon-terminated simple statements, // comments, let/var, if/else/while/return, function calls, parentheses, operator precedence. Parser must handle malformed syntax without hanging or uncontrolled recursion.
- Extend by approved grammar revision: module/import, pub, struct/enum, match, generic type parameters, trait/interface, impl, for/break/continue, closures, async/await, effect annotations, contracts. No feature becomes part of stable syntax until grammar, formatter, parser, diagnostics and conformance tests agree.
- Machine-readable grammar plus human-readable EBNF; precedence and associativity tables; parse recovery at statement/block boundaries; no ambiguous constructs without documented resolution.
- Keep reserved keyword list and compatibility tests; avoid context-dependent parsing without justification.

Baseline grammar sketch (normative 0.1 details remain in docs/LANGUAGE.md):

```ebnf
program    = { function } ;
function   = "fn" identifier "(" [ parameters ] ")" [ "->" type ] block ;
parameters = parameter { "," parameter } ;
parameter  = identifier ":" type ;
block      = "{" { statement } "}" ;
statement  = binding ";" | assignment ";" | returnStmt ";"
           | expression ";" | ifStmt | whileStmt ;
binding    = ("let" | "var") identifier [ ":" type ] "=" expression ;
assignment = identifier "=" expression ;
returnStmt = "return" [ expression ] ;
ifStmt     = "if" expression block [ "else" block ] ;
whileStmt  = "while" expression block ;
```

Expression precedence low to high: ||, &&, equality, comparisons, additive, multiplicative, unary, calls/primary. Left associative binary operators, short circuit logical operations. Every expression has a source span.

### 2.2 Types and values

| ID | Requirement | Gate |
|---|---|---|
| LANG-02 | Int = signed 64-bit across targets; checked arithmetic, truncating division, consistent modulo, overflow/divide-by-zero trap. Add I8/I16/I32/I64/U8/U16/U32/U64 and explicit checked/wrapping/saturating operations | G3/G4 |
| LANG-03 | Bool only; no truthiness or implicit numeric coercion; Unit is no value | G2 |
| LANG-04 | String immutable UTF-8; distinguish byte, scalar and grapheme operations; no invalid safe string; specify equality (exact scalar sequence, not normalization) | G4 |
| LANG-05 | F32/F64 IEEE-style semantics; document NaNs, rounding, -0, FMA and fast-math restrictions. No silent fast-math in normal build | G4 |
| LANG-06 | Generic Option<T> and Result<T,E>; no nullable references in safe code. Exhaustive match; propagation operator for compatible Result/Option types | G4 |
| LANG-07 | Arrays, slices, tuples, records, enums, vectors and maps; bounds checks, initialization, equality rules and iteration order documented | G4/G5 |
| LANG-08 | Explicit casts distinguish fallible narrowing and checked conversions; no implicit mixed numeric arithmetic except approved literal-fitting rules | G4 |
| LANG-09 | Fixed or arbitrary precision Decimal proposal for financial calculations: explicit precision, rounding, overflow and serialization; never alias binary float | R |
| LANG-10 | Generics with constraints, deterministic type inference, trait coherence, no ambiguous resolution; monomorphization budget and diagnostics | G5 |
| LANG-11 | Nominal public records/enums, structural tuples, explicit visibility; design layout stability and representation attributes | G5 |

### 2.3 Scope, functions and control flow

- LANG-12 (G2): lexical scope, same-scope duplicate rejection, shadowing with diagnostics where confusing, definite initialization, immutable let and parameters, mutable var, no use before declaration. No implicit globals.
- LANG-13 (G2): exact entry-point signature; forward calls and recursion; typed signatures; arity checking; evaluation order left-to-right and exactly once; no overloads until a deterministic resolution spec exists.
- LANG-14 (G4): exhaustive pattern matching; guard evaluation order; loop break/continue; unreachable code handling; definite return on all required paths; prevent non-exhaustive matches and invalid return values.
- LANG-15 (G5): lexical closures with explicit ownership capture modes; typed function values; module-level constants evaluated only in pure deterministic compile-time evaluation; bounded evaluation with diagnostics.
- LANG-16 (G5): modules with explicit imports, public API boundary, no cyclic initialization, separate compilation, acyclic package dependencies except explicitly verified rules; forbid surprising implicit I/O on import.
- LANG-17 (G4): expected errors expressed via Result; programmer invariant failures trap or panic as documented. Panic strategy is explicit per build target; no hidden exceptions crossing FFI or effect boundaries.
- LANG-18 (G5): interfaces/traits and composition rather than mandatory inheritance; traits with effect upper bounds; stable module API signatures and signature-diff tooling.

### 2.4 Syntax illustration — proposed, not executable in 0.1

```omnix
fn clamp(value: Int, low: Int, high: Int) -> Int
    requires low <= high
    ensures result >= low && result <= high
    effects []
{
    if value < low { return low; }
    if value > high { return high; }
    return value;
}
```

Syntax shown is a design target; phase-specific grammar and verification semantics must be accepted before implementation. Contracts are not comments.

## 3. Compiler architecture

### 3.1 Repository and workspace

Proposed Rust workspace (preserve Python reference until replacement is conformance-compatible):

```
Omnix/
  Cargo.toml                 # workspace; checked-in Cargo.lock for applications
  rust-toolchain.toml         # explicitly tested toolchain
  crates/
    omnix-source/            # source map, spans, interning
    omnix-diagnostics/       # human + machine diagnostics
    omnix-lexer/
    omnix-parser/
    omnix-ast/
    omnix-resolve/           # name resolution
    omnix-types/             # type checker + inference
    omnix-hir/               # typed semantic IR
    omnix-mir/               # CFG, ownership, effects, contracts
    omnix-verify/            # IR verification, contracts, evidence
    omnix-opt/               # transformations and analysis
    omnix-backend/           # target-independent interface
    omnix-codegen/           # first native backend
    omnix-runtime/
    omnix-cli/
    omnix-fmt/
    omnix-lsp/
    omnix-pkg/
  omnix/                     # Python oracle until parity is established
  std/                       # language standard library
  tests/{conformance,compile-fail,ui,fixtures,security}/
  benchmarks/{workloads,baselines,results}/
  examples/
  docs/{adr,spec,assurance}/
  .github/workflows/
```

Directory naming is guidance; ADR required where a different separation is better. Avoid gratuitous crates that make builds slower. Compiler and runtime should be usable independently.

### 3.2 Pipeline requirements

| ID | Stage | Requirement | Gate |
|---|---|---|---|
| COMP-01 | Source manager | Interned files, UTF-8, spans, stable diagnostic identities | G2 |
| COMP-02 | Lexer/parser | Tokenize faithfully; recover with bounded diagnostics; deterministic AST | G2 |
| COMP-03 | Resolve | Scope graph, symbol resolution, duplicate/unknown name errors | G2 |
| COMP-04 | Type checker | Constraint solving, local inference, definite return/init; typed HIR | G2 |
| COMP-05 | MIR | Explicit control-flow blocks, terminators, typed operands, explicit conversions/checks; no implicit effect | G2 |
| COMP-06 | Verification | Verify CFG, definitions/uses, types, dominance where SSA applies, ownership/effects/contracts before/after passes; reject malformed IR | G2+ |
| COMP-07 | Lowering | Semantics-preserving HIR->MIR->backend IR; differential tests against independent reference | G2/G3 |
| COMP-08 | Native backend | Produce executable or native object for declared targets; no Python runtime in native binaries | G3 |
| COMP-09 | Optimization | Const folding, dead code, CFG simplification, inlining, escape/alias analysis when proven sound; no removed observable traps/effects | G3+ |
| COMP-10 | Debugging | Source positions, native debug symbols, tracebacks, inspectable IR dumps | G3/G5 |
| COMP-11 | Incremental compilation | Module dependency fingerprints, content-addressed cache, invalidation for flags/compiler/target/deps; clean vs incremental equivalence | G5 |
| COMP-12 | Resource control | Recursion/AST/type solver limits, cancel flag, memory budgets, no runaway compile-time evaluation; deterministic failures | G2+ |
| COMP-13 | Extensibility | Stable internal backend interface with target capabilities, runtime ABI version, backend-specific diagnostics | G3 |
| COMP-14 | Reproducibility | Stable output given same locked inputs/toolchain/flags, normalized paths/timestamps as supported | G5/G7 |

Backend decision: prototype Cranelift or LLVM through a short spike; select one first on correctness, supported targets, build complexity, startup, optimizer quality and licensing. Do not build both simultaneously before stable native MVP. LLVM/Cranelift alternatives are candidate designs, not existing integration. No external release numbers are asserted. Pin selected toolchain/dependency versions after testing. Use target triples and explicit architecture/OS/ABI matrix.

IR contract: versioned serialization for debugging, typed values, explicit memory operations, block parameters or phi nodes with consistent representation, explicit checked arithmetic and exceptional exits. IR verifier cannot alone prove source semantics; differential and translation-validation research complement it. Compiler may emit backend-generated code only after successful checks. Internal failures produce actionable bug diagnostics, never pretend success.

## 4. Memory model, runtime and safety

| ID | Requirement | Gate |
|---|---|---|
| MEM-01 | Safe values own resources or have borrows with compiler-validated lifetimes; ownership moves invalidate source; Copy only eligible types | G4 |
| MEM-02 | Shared immutable borrows or exclusive mutable borrow; no use-after-free, double free, dangling pointers or aliasing violations in safe subset | G4 |
| MEM-03 | Deterministic destruction at scope/resource end; explicit RAII drop ordering; specify unwind/panic behavior and partial initialization | G4 |
| MEM-04 | Safe allocation failure behavior documented; allocator interface and ownership transfer; no silent arbitrary memory access | G4 |
| MEM-05 | Bounds checks on arrays/slices/indexing; elimination only with proof; checked alignment and layout; no reading uninitialized values | G4 |
| MEM-06 | Raw pointers, unchecked operations, FFI and intrinsics isolated in explicit unsafe scopes with safety precondition docs and audit inventory | G4/G5 |
| MEM-07 | Distinguish stack, heap, arena allocation; make heap use observable via allocation profiler and no-alloc effect; escape analysis optional, never semantic | G5 |
| MEM-08 | Zero-cost abstractions are a goal measured by optimized code, not a guarantee; prevent accidental large copies through diagnostics | G5 |
| MEM-09 | Optional reference-counted shared ownership with weak references; define Send/Sync-equivalent rules, cycle behavior and atomic/non-atomic distinction | G5 |
| MEM-10 | Optional GC/managed profile only after sound cross-domain ownership, pinning, FFI and deterministic semantics study; never silently change ownership model | R |
| MEM-11 | Runtime traps use stable error classification and source location where supported; native runtime independent of Python | G3 |
| MEM-12 | No claim of security against compiler bugs or unsafe dependencies; publish trusted computing base and limitations | G4+ |

Runtime layers: minimal startup/exit/traps, allocator, strings/collections, platform I/O adapters, scheduler (later), observability adapters (later). Minimal native hello-world must not require a background scheduler/GC/network runtime. Debug and release share safety semantics. A user may explicitly select wrapping arithmetic; never disable default safety checks just for benchmarks.

## 5. Concurrency, async and effects

- CON-01 (G5): structured task groups / async scopes; parent waits for children, cancellation policy explicit, deterministic cleanup, exceptions/errors propagated according to spec.
- CON-02 (G5): typed transfer/share eligibility; no mutable data race in safe code; thread-confined values cannot silently cross tasks.
- CON-03 (G5): channels, bounded queues, backpressure, timeouts, cancellation, joins, task result types, nonblocking APIs distinct from blocking APIs.
- CON-04 (G5): document memory ordering for atomics; default safe synchronization primitives; unsafe low-level atomics require documented contract.
- CON-05 (G5): scheduler choice pluggable only with preserved language semantics; deterministic test scheduler and injectable clock; production scheduler stress-tested.
- CON-06 (G5): never promise deadlock freedom or deterministic scheduling for arbitrary code; provide race, deadlock and stalled-task diagnostics where feasible.
- CON-07 (R): actor supervision/distributed execution, automatic parallelization and GPU execution need separate failure and consistency models; not a baseline promise.
- EFF-01 (G2/G5): typed HIR/MIR must represent effect summaries per function early. Begin with pure arithmetic and print's output effect, then extend to allocation, filesystem, network, clock, randomness, process, environment, foreign/unsafe, blocking, and application-specific capabilities.
- EFF-02 (G5): effect annotations are upper bounds checked transitively; higher-order functions and trait implementations cannot silently widen declared effects. Importing native code requires explicit effect summary or conservative unknown/unsafe treatment.
- EFF-03 (G6): runtime capabilities restrict actual resource use (not merely source annotations). Filesystem paths, network destinations, process privileges and secrets use explicit handles; policy denies absent capabilities. Compiler effect correctness is not an OS sandbox.
- EFF-04 (G6): deterministic verification environment with mocked time/random/IO; no unapproved live external writes during checks. Replay recorded non-secret inputs where possible.

## 6. Standard library, FFI and platform support

| ID | Requirement | Gate |
|---|---|---|
| STD-01 | Core primitives, Option/Result, alloc, strings, slices, collections, iterators, formatting, assertions | G4 |
| STD-02 | Math, byte buffers, Unicode operations, encoding, serialization (JSON with explicit malformed-input rules), hashing | G5 |
| STD-03 | Filesystem, paths, buffered streams, environment, time, random (secure vs deterministic APIs), process execution using capabilities | G5/G6 |
| STD-04 | HTTP/TLS, networking and timers via vetted dependencies/platform APIs; no home-grown cryptographic protocols | G5/G6 |
| STD-05 | Build DB, web, CLI and scientific packages as reference applications rather than bloating core; documented dependency policy | G6 |
| STD-06 | Stable error taxonomy, no silent exception swallowing, bounded parsing and explicit resource cleanup | G5 |
| FFI-01 | C ABI explicit types/layout, extern declarations, ownership/free rules, calling convention, callback lifetime, panic barrier | G5 |
| FFI-02 | Generate validated C headers/bindings; audit unsafe operations; external functions not proven by an unverified declaration | G5 |
| FFI-03 | Python/JVM/JS adapters only after stable C/WASM contracts; interoperability tests both directions; no unrestricted C++ ABI promises | R |
| PLAT-01 | Initial native Tier 1 Linux x86_64; add Windows x86_64 and macOS arm64 through tested CI runners before 1.0; distinguish host/target | G3/G7 |
| PLAT-02 | Tier 2 candidates Linux arm64, WASM/WASI; document system capability differences; never claim targets without fixtures | G5/R |
| PLAT-03 | Embedded/no_std, GPU and managed profiles gated by separate RFCs and measured feasibility; one semantic core | R |

## 7. Developer tooling and package ecosystem

- TOOL-01 (G3): CLI commands version, check, run, build, test, fmt, doc, emit-ir; professional help, exit codes, stable JSON diagnostics. Unsupported commands fail clearly. Build supports explicit target, profile, output path and offline mode; no hidden source downloads.
- TOOL-02 (G5): omnix new/init scaffolds deterministic project. Proposed omnix.toml manifest with package identity, version, compiler compatibility, entrypoint, targets, required capabilities and typed dependencies. Lockfile records exact versions and integrity hashes.
- TOOL-03 (G5): resolver deterministic, conflicts explained, cycle detection, source pinning, no dependency confusion (registry/source explicit), offline cache, no implicit package scripts during resolution. Build-time scripts require explicit policy and sandbox.
- TOOL-04 (G5): formatter idempotent, AST-preserving, stable line endings and comments; check mode exits nonzero on mismatch.
- TOOL-05 (G5): LSP diagnostics, go-to-definition, references, autocomplete, hover type/effects, rename, semantic tokens, incremental edits, cancellation; editor integration tests and protocol compatibility.
- TOOL-06 (G5): unit/integration/doctests, parameterized tests, property tests, seeded random reproduction, fixtures, timeout, structured output (JUnit/JSON), failure minimization.
- TOOL-07 (G5): debugger symbols, native debugger integration, profiler, allocation statistics, compiler timings, flame graph interoperability; no invented performance values.
- TOOL-08 (G5): generate API docs from compiler metadata, include type signatures, effects, contracts, examples and availability tier; docs examples checked in CI.
- TOOL-09 (G6): versioned package registry/index protocol, checksum validation, optional signing, vulnerability advisories, revocation, license/SBOM metadata; no public publishing without owner authorization and package name check.
- TOOL-10 (G7): installation instructions and verified release binaries per supported platform; upgrade/uninstall, checksums, signatures, provenance and release notes. No paid services required for core development.

## 8. AI-safe code assurance — first-class product pillar

### 8.1 Objective and limits

Omnix shall make it difficult for AI-generated code to silently produce a plausible but wrong result or perform an unintended operation. The implementation must be checked against an explicit, independently reviewable specification of intent. Correct compilation, passing selected examples, model confidence, generated tests, or a second AI agreeing are not sufficient proof of intended behavior. Arbitrary natural-language intent cannot be mechanically inferred with certainty, and full correctness is undecidable in general. Omnix shall distinguish proven properties, bounded checks, empirical evidence, runtime monitoring, trusted assumptions and unknowns.

Assurance is available for code written by humans and AI. Do not require a branded AI provider, external inference, prompt submission, or proprietary service. AI authorship detection is not the trust mechanism. Verification checks actual source, artifacts and policy regardless of authorship.

### 8.2 Intent manifest and traceability

| ID | Requirement | Gate | Acceptance |
|---|---|---|---|
| AI-01 | Versioned machine-readable intent manifest per protected component, linking requirement IDs to typed contracts, tests, allowed effects, output schema, invariants and resource bounds | G2/G6 | Invalid/dangling references rejected |
| AI-02 | Human/owner-approved intent snapshot before evaluating generated changes; separately version code, intent, oracle and contract changes; no silent simultaneous changes to weaken gates | G2/G6 | Modification of protected assertion requires explicit approval |
| AI-03 | Capture input domain, expected output relation, edge cases, error behavior, side effects, non-goals, threat assumptions, tolerance and success criteria | G2/G6 | Manifest coverage report identifies missing fields |
| AI-04 | Evidence report binds source tree, compiler/runtime versions, dependencies, target, flags, intent digest and test/solver inputs to exact artifact hash | G3/G6 | Changing any bound input invalidates stale report |
| AI-05 | AI agents may propose code/contracts/tests but cannot mark their own evidence independently approved or bypass policy; review identity and approval enforcement rely on trusted CI/owner policy | G6 | Self-approval and evidence tampering test |
| AI-06 | Expose ambiguity, underspecification, unverifiable properties and counterexamples directly to author/agent; ask for explicit decision rather than fabricating behavior | G6 | Unknown statuses survive CLI, CI and agent outputs |
| AI-07 | Provenance may record generator metadata when available, but no AI authorship detection claim; no secret prompt logging and no mandatory remote model calls | G6 | Offline verifier works without AI |
| AI-08 | Explicit safety profile for released modules; protected outputs requiring assurance must not silently fall back to unchecked execution | G6 | Release policy rejects insufficient evidence |

Proposed intent manifest illustration (schema to be versioned and validated; illustrative, not current CLI):

```toml
schema_version = 1
component = "payments.transfer"
intent_id = "PAY-TRANSFER-001"
risk_class = "high"
allowed_effects = ["db.transaction"]
forbidden_effects = ["network", "process", "fs.write"]
oracle = "tests/oracles/transfer_model.omx"

[[properties]]
id = "PAY-01"
kind = "postcondition"
description = "Total balance is conserved"
required_evidence = ["proof", "property_test"]

[[properties]]
id = "PAY-02"
kind = "invariant"
description = "Neither account becomes negative"
required_evidence = ["runtime_contract", "property_test"]

[[properties]]
id = "PAY-03"
kind = "effect"
description = "Both balance changes commit atomically or neither commits"
required_evidence = ["integration_test", "fault_injection"]
```

A description is explanatory, not an executable predicate. Every protected property must also resolve to a contract, independent oracle, or well-defined test assertion. The manifest cannot confer real-world transactional guarantees without a trusted database model and integration evidence. Risk classes and effect names must use defined schemas; exact policy approved by the owner.

### 8.3 Contracts, refinement types and verification

| ID | Requirement | Gate |
|---|---|---|
| VER-01 | Typed executable preconditions, postconditions, assertions and invariants. Conditions are Bool; pure, total/bounded, deterministic; no hidden effect or mutation; explicit scope and checked failure | G2/G4 |
| VER-02 | Postconditions can reference result and selected pre-state through explicit old(...) snapshot semantics; snapshot borrowing/copy cost documented; no access to destroyed state | G4 |
| VER-03 | Preconditions checked at unproven call boundaries, postconditions checked on normal returns unless proven; invariant rules define construction, mutation and public boundary behavior | G4/G6 |
| VER-04 | Contract violation distinguishable from normal Result error; fail closed before externally committing a postcondition-dependent operation where transactional staging exists; never claim arbitrary effects are rolled back | G6 |
| VER-05 | Refinement types (e.g., NonNegative or bounded integers) express validated domain constraints; check constructors and conversions, track proof obligations across calls | G6 |
| VER-06 | Translation to solver-friendly IR for supported decidable fragments: booleans, checked bounded integers, linear arithmetic, selected arrays/records. Exact overflow semantics modeled; no mathematical-int substitution without range proofs | G6 |
| VER-07 | Optional SMT backend with version/limits; negated obligation SAT gives counterexample, UNSAT yields supported proof result subject to encoding/solver trust, timeout/unsupported is UNKNOWN. Never treat UNKNOWN as pass | G6 |
| VER-08 | Check loop invariants and termination variants when supplied; report unproved termination; bounded model checking explicitly reports bound and assumptions | G6 |
| VER-09 | Separate functional correctness, memory safety, effect safety and termination obligations; proof of one is not proof of another | G6 |
| VER-10 | Trusted assumptions, unsafe FFI contracts and external models must be explicit; unverifiable trust boundaries visible in reports | G6 |
| VER-11 | Contract enforcement enabled in release for unproven critical obligations; removing check requires verified equivalent proof or explicit policy exception with audit trail | G6/G7 |
| VER-12 | Proof-carrying artifacts and independently checkable proof certificates where backend supports them; if not, identify solver as trusted component and do not claim independent proof | R/G7 |

Contract example (proposed syntax):

```omnix
fn absolute(x: Int) -> Int
    requires x != -9223372036854775808
    ensures result >= 0
    ensures (x >= 0 && result == x) || (x < 0 && result == -x)
    effects []
{
    if x < 0 { return -x; }
    return x;
}
```

The verifier must model checked Int arithmetic, not pretend abs(minimum) is representable. A deliberately incorrect implementation returning 0 must fail the contract for permitted nonzero inputs. A faulty implementation and a faulty specification can agree, so independent domain validation remains necessary.

### 8.4 Output correctness and semantic testing

- ORA-01 (G2): conformance tests are derived from the language specification and must include valid/invalid examples, boundary values, expected diagnostics, evaluation order, overflow and state. Maintain independent reference evaluator; do not generate both solely from same lowering logic.
- ORA-02 (G5/G6): property-based generators cover declared domains, boundary/empty/max values, invalid input, duplicate/order-sensitive data and state transitions. Publish seed, number of cases, minimal counterexample. Finite tests are not proofs.
- ORA-03 (G6): differential testing compares against a separately specified oracle/reference, not two implementations sharing the same faulty logic. Normalize non-semantic output only as explicitly specified.
- ORA-04 (G6): golden fixtures with independently sourced or human-reviewed expected values; fixtures locked separately from generated code. AI must not rewrite expected values to accommodate incorrect output.
- ORA-05 (G6): output validation supports typed return schema, exact value or relational postcondition, numeric precision/tolerance, cardinality, ordering constraints, conservation laws, idempotency and error contract. Validate semantics beyond JSON/schema shape.
- ORA-06 (G6): metamorphic tests for properties such as permutation invariance where specified, round-trip encoding, inverse relationships and monotonicity; no assumption such properties apply to all algorithms.
- ORA-07 (G6): mutation testing verifies test/contract strength, including deliberately wrong comparison operators, off-by-one, missing branches, removed validations, dropped effects, weakened contracts and overflow checks. Report surviving mutants; no arbitrary mutations that change the spec.
- ORA-08 (G6): integration oracles and fault injection for transactional/staged effects, rollback, external error cases, retries, concurrency; never perform production writes during verification without authorization.
- ORA-09 (G6): test selection, coverage and mutation score are diagnostics, not correctness claims. Report unreachable or untested domains and limitations.
- ORA-10 (G6): AI-generated tests are allowed but tagged as same-origin evidence when applicable; higher risk policies require independent evidence and reviewed intent.

### 8.5 Assurance statuses and policy

Each obligation receives an independently interpretable status:

| Status | Meaning | Release behavior |
|---|---|---|
| PROVEN | Supported formal obligation discharged under recorded assumptions | Accept only if assumptions and method allowed |
| PROVEN_BOUNDED | Exhaustive checks within explicit finite domain/bound | Accept only for policy requiring that bound |
| TESTED | Specified tests executed successfully; finite evidence | Accept for obligations explicitly permitting tests |
| MONITORED | Runtime contract enabled but not universally proven | Accept only where runtime enforcement is sufficient |
| FAILED | Counterexample, violation, or test failure | Reject |
| UNKNOWN | Timeout, unsupported, missing evidence, unresolved assumption | Reject when obligation required |
| NOT_APPLICABLE | Explicit reviewed rationale that requirement does not apply | Accept only if allowed and justified |
| WAIVED | Human-authorized exception with scope, owner, expiry and rationale | Never count as proof; strict profiles may prohibit waivers |

No single overall green badge hides unresolved high-risk obligations. Policy evaluation records per-obligation status and reason. A proof timeout cannot turn into TESTED unless an actual distinct test was executed and the property policy permits that evidence. Reports distinguish solver UNSAT under assumptions, unsupported, bounded, runtime monitored and purely empirical facts.

### 8.6 AI agent interface and secure execution

- AGENT-01 (G3/G6): emit machine-readable diagnostics with stable codes, source ranges, severity, expected/actual types, violated property, counterexample and remediation hints. Return nonzero CLI exit on required unknown/failure.
- AGENT-02 (G6): propose CLI commands: omnix verify --intent, omnix test --properties, omnix audit --effects, omnix explain <diagnostic-code>, omnix evidence verify. Commands may not silently change source or trust policy.
- AGENT-03 (G6): use versioned JSON output for deterministic agent loops; include actionable failures and explicit UNKNOWN. Distinguish compiler internal fault from invalid user code. Do not invent suggested patches as applied.
- AGENT-04 (G6): verifier evaluates untrusted/generated code in an isolated low-privilege environment with bounded CPU, memory, file descriptors, output, wall-clock, subprocess and network; default-deny external effects. OS isolation mandatory for untrusted execution; language limits alone insufficient.
- AGENT-05 (G6): ensure protected artifact is exactly what was checked: hash inputs/output binaries and bind evidence to dependency lock, target/flags; reject stale attestations and changed binaries.
- AGENT-06 (G6): generated code cannot alter CI policy, golden oracles, evidence store, intent manifest approvals or runtime capabilities without separate review and invalidation. Treat code/comments/tool output as untrusted data, not authority.
- AGENT-07 (G6): verification runs without secrets, production tokens or user credentials unless specifically approved; redact diagnostics and reports, avoid uploading source by default.
- AGENT-08 (G6): proposed patch workflow: establish intent -> generate code -> parse/type/effect checks -> verify contracts -> run independent tests in isolation -> review evidence and diff -> authorize release. Failure returns counterexample and reruns affected obligations after patch.
- AGENT-09 (G6): runtime guarded effect handling supports validate/stage/authorize/commit where external adapter enables it; protect against TOCTOU, idempotency/replay issues and concurrent races; if atomic commit impossible, expose limits and require policy decision.
- AGENT-10 (G7): test adversarial attempts to satisfy tests dishonestly: hardcoded answers, hidden side effects, tampered goldens, stale reports, disabled checks, nondeterministic output and dependency bypass. Test assurance policy itself.

## 9. Security, correctness and privacy requirements

- SEC-01 (G1+): threat model compiler input, untrusted packages, source code execution, native code, build scripts, solver inputs, IDE/LSP, verification service if any, external capabilities and CI supply chain. Publish trusted computing base.
- SEC-02 (G2+): fuzz lexer/parser/type checker/IR deserializer; malformed input should yield controlled diagnostic. Impose explicit resource limits and graceful fail behavior. Prevent command injection by argv-based subprocess execution.
- SEC-03 (G3+): native runtime sanitize supported C/Rust/FFI boundary tests and audit unsafe blocks; use memory safety tools appropriate to selected backend; sanitizer pass not proof of soundness.
- SEC-04 (G5): dependency checksums, pinned CI actions/dependencies, least-privilege CI permissions, signed or verifiable release provenance, SBOM and reproducibility. Document registry trust roots and revocation.
- SEC-05 (G5/G6): capability-secure I/O, protect secrets, no silent phone-home. Logging off or minimal by default; no collection of source/content/paths without user consent. Network disabled in isolated verification unless explicit allowlist.
- SEC-06 (G6): sandbox tests for filesystem traversal/symlink escape, environment leakage, network attempts, process spawning, resource exhaustion and forged evidence. Document platform-specific sandbox limitations.
- SEC-07 (G7): vulnerability disclosure policy, patch policy, security contact, periodic dependency review, no unresolved critical known defects in stable baseline. License inventory and legal review before distributable stable release.
- SEC-08 (G7): public claims must specify safe subset, backend assumptions, trust boundaries and known limitations. Never market it as guaranteeing arbitrary AI code or eliminating bugs.

## 10. Test, verification and acceptance architecture

| ID | Suite | Mandatory evidence |
|---|---|---|
| QA-01 | Unit | Lexer spans, grammar, parser recovery, resolver, type algebra, IR and VM |
| QA-02 | Compile-fail | Invalid syntax/types, use after move, aliasing, effects, invalid contracts, diagnostics + spans |
| QA-03 | Conformance | Versioned spec cases, exact expected result/trap, target-specific exclusions justified |
| QA-04 | Differential | Python reference vs Rust frontend/native execution; generated and curated cases |
| QA-05 | IR validation | Broken CFG/type/dominance/effect invariants rejected; every pass tested |
| QA-06 | Fuzz | Parser/IR/typechecker/manifest inputs, seeded regression corpus, crash minimization |
| QA-07 | Runtime | Integer limits, allocation/bounds, ownership cleanup, stack limits, error reporting |
| QA-08 | Concurrency | Deterministic scheduler tests, stress, cancellation, data race and resource cleanup checks |
| QA-09 | Integration | Build/link/run, C ABI, packages, LSP, formatter idempotence, multi-platform |
| QA-10 | AI assurance | Incorrect output rejected, effect spoofing denied, unknown surfaced, evidence tampering detected |
| QA-11 | Property/mutation | Independently defined constraints, edge domains, mutation survival, seeds/counterexamples |
| QA-12 | Security | Sandbox negative tests, dependency/CI hardening, privilege boundaries |
| QA-13 | Performance | Reproducible harness, raw measurements, equivalence gates, baseline comparisons |
| QA-14 | Release | Install, upgrade, offline, reproducibility, signatures and clean project smoke test |

Every PR must pass affected tests plus required baseline suites. New feature requires positive, negative and boundary cases; regression requires reproducer test. Compiler crash is a defect even for invalid source. Flaky tests must be fixed or quarantined with tracked issue and explicit release impact; never convert failure to pass. Report actual suite counts and skips, not inflated totals. Test fixtures should be portable and deterministic where possible.

AI assurance minimum acceptance examples before G6 exit:
1. Intent says output is sorted AND preserves multiset. Incorrect output containing repeated minimum passes sortedness but fails multiset oracle.
2. Balance transfer with insufficient funds returns typed error and performs no mutation; fault injection demonstrates transaction adapter behavior and conservation.
3. A pure numerical function attempting network access fails effect analysis or conservative unsafe restriction; sandbox blocks runtime attempt even if compiler has a defect.
4. Solver timeout produces UNKNOWN and release command returns nonzero under proof-required policy.
5. Mutating source, contract, compiler flags, dependency lock or binary invalidates old evidence. Changing expected output or proof policy requires separately authorized review.
6. Correct-shaped but incorrect JSON response fails semantic property; a test that only checks schema is insufficient.
7. Old-state snapshot, integer overflow and external failure assumptions tested. Report counterexample with exact source and deterministic reproduction.
8. AI generated hardcoded output passes one example but independent randomized oracle exposes violation.

## 11. Performance requirements and benchmark methodology

Targets are engineering hypotheses and release measurements, not present-day performance claims. Compare like-for-like correctness and safety; report differences if baseline has unchecked arithmetic or differing GC/warmup. Never optimize only the scoreboard.

| ID | Workload | Measures | Competitors |
|---|---|---|---|
| PERF-01 | CLI startup, hello, cold compile, incremental edit | Wall time, RSS, artifact bytes | Go, Rust, C |
| PERF-02 | Integer/float kernels, sorting, parsing | ns/op, throughput, allocation, correctness | C/C++, Rust, Go, Java |
| PERF-03 | Data collections and text manipulation | Peak RSS, throughput, allocations | Rust, Go, Java, Python |
| PERF-04 | HTTP APIs with fixed payload + DB workload | p50/p95/p99, RPS, errors, RSS, CPU | Go, Java, Rust |
| PERF-05 | 10k+ task concurrency (after G5) | Task throughput, tail latency, memory/task, cancellation | Go, JVM, Erlang where comparable |
| PERF-06 | Numerical array kernels (when available) | Throughput, precision, hardware utilization | C++, Rust, Julia |
| PERF-07 | Compiler scaling (10/100/1k files) | Clean/incremental wall time, peak RSS, cache hit | Rust, Go (context) |
| PERF-08 | Verification overhead | Proof time, solver unknowns, test time, runtime contract cost, false-positive/negative corpus | Omnix verified vs baseline, comparable tools where available |

Benchmark protocol:
- Record CPU model/cores, RAM, OS, power profile, virtualization, compiler versions and flags, runtime/GC, dependency versions, dataset hashes, seed and commit. Use dedicated runner where possible; disclose noisy shared runners.
- Separate build time, cold startup and warmed throughput. At least 5 independent samples for initial baselines, more for noisy workloads; report median and variability, p95/p99 only with sufficient samples. Include failed runs and errors.
- Same algorithm, dataset, external service configuration, output checksum, safety guarantees and thread budget. Distinguish baseline optimized implementations from naive examples. Do not compare an interpreter against native code as evidence of competitive native performance.
- Record raw data (CSV/JSON), environment, commands, harness and results; make workloads reproducible offline. Correctness violations disqualify a result.
- Initial *hypotheses* for native MVP on selected supported microbenchmarks: execution within 2x of a comparably safe optimized native baseline, startup in same order of magnitude as lightweight native competitors. Narrow toward parity only after measured evidence. No release statement that these targets are met until tests supply data.
- Regression gate after sufficient stable baselines: investigate >10% median slowdown or >15% peak RSS increase against same-run baseline for stable workload, with variability/noise safeguards. Owner-approved exceptions documented. No hard gate on noisy exploratory benchmarks.
- AI-safe build profile reports assurance cost separately; cannot remove required checks for competitive timing. Report checked and explicitly equivalent-proven optimized variants distinctly.

## 12. Delivery plan and dependencies

| Gate | Deliverables and dependencies | Exit criteria |
|---|---|---|
| G1 baseline | Freeze existing reference semantics; audit parser/runtime limits; requirements/ADRs; CI; initial independent conformance fixtures; intent manifest design ADR | Baseline actual tests green; docs match implementation; known gaps recorded; remote CI verified |
| G2 frontend | Rust workspace, lexer/parser/diagnostics, names/type checker, typed HIR/MIR, IR verifier, independent interpreter or MIR execution, effect/contract data model, intent validation | 0.1 equivalence across full corpus; malformed IR rejected; no native claim yet; tests and evidence linked |
| G3 native MVP | Backend spike + selected native backend; checked arithmetic/control flow/functions/strings or explicit supported subset; runtime/traps/CLI; initial artifact hashing and differential tests | Real native binary executes on Tier 1; unsupported features rejected, no interpreter fallback; baseline benchmarks measured |
| G4 language safety | Formal ownership/borrow design, safe arrays/records/enums/Option/Result, runtime contract instrumentation, resource cleanup | Compile-fail ownership suite, runtime tests, explicit unsafe audit, contract failures verified |
| G5 productive systems | Generics/traits/modules; stdlib; C ABI; effect typing/capabilities base; concurrency; packages/formatter/LSP/docs; incremental builds | End-to-end reference CLI/API apps with reproducible builds; cross-platform smoke; race/FFI tests |
| G6 AI-safe ecosystem | Intent manifest, independent oracles/property tests, proof fragment/solver, guarded runtime, sandbox, evidence and review policy, mutation/adversarial tests | Section 10 AI acceptance passes; required UNKNOWN blocks release; independent evidence and sandbox checks verified |
| G7 production 1.0 | Stable spec, Tier 1 matrix, signed/reproducible release, security review, performance baselines, upgrade policy, docs, ecosystem readiness; legal/branding review | Owner release approval; no critical blockers; exact artifact verified; limitations public |
| R experiments | GPU, embedded, managed memory, alternate backends, self-hosting, actor/distributed, broad FFI | Separate RFC, prototype, threat/performance evaluation; no stable promise without accepted gate |

Suggested issue order: freeze 0.1 conformance -> native Rust toolchain/CI -> lexer/source spans -> parser/AST -> resolve/types -> HIR/MIR -> verifier and differential executor -> backend spike -> native code -> runtime traps -> ownership RFC and compile-fail suite -> containers/records/Option/Result -> contracts/effects -> core library/modules -> FFI and tooling -> structured concurrency -> evidence/solver/intent/isolated verifier -> release hardening. Work that can proceed independently may overlap, but integration gates remain mandatory.

## 13. CI/CD, release and project governance

- OPS-01: main stays buildable. Use topic branches/PRs for significant changes, protect main with required checks and owner-approved reviews where repository settings support it. Do not force-push, self-approve restricted changes or merge without assigned authority. Initial requirements file may be committed directly when authorized.
- OPS-02: CI matrix for supported host/target and pinned compiler/dependencies; tests, formatter, lint, build, docs, conformance, security checks, artifact smoke; benchmarks nightly or explicitly triggered. Gate definitions versioned with review.
- OPS-03: version releases with SemVer-style conventions; before 1.0 breaking changes still documented. Stable language edition/version, compiler version, IR schema and ABI separate; migration notes and compatibility tests.
- OPS-04: ADR template: problem, options, evidence, decision, assumptions, alternatives rejected, migration, safety impact, risks, rollback. Avoid locking an immature architecture without evidence.
- OPS-05: every issue links IDs, scope/non-goals, dependencies, expected artifacts, acceptance tests and evidence. Status NOT_STARTED / IN_PROGRESS / BLOCKED / VERIFIED, not claimed complete upon coding.
- OPS-06: keep README honest, distinguish implemented/planned/research features, include measured numbers with commit/target links. No placeholders, fake benchmark data, fake proof, or unnecessary AI branding.
- OPS-07: license and trademark selection require owner decision; no implied grant to redistribute. Verify naming on relevant language/package ecosystems and legal/trademark contexts before public commercial launch. Public repo already exists; no license selected in baseline.
- OPS-08: budget discipline: use available local/free CI tools within permitted quotas; no paid infrastructure, marketplace publication, external credentials or production deployments without owner authorization. Report blockers with exact dependency/tool/error and viable alternatives.
- OPS-09: publish release notes, known limitations, reproducible build instructions, security advisories and docs. Tag only verified commit; no production release based on local test alone.

## 14. Required documentation and developer handoff

Deliver: approved constitution/requirements; versioned grammar and language reference (each type/operator/concurrency/effect/contract with semantics); compiler architecture and IR invariant reference; memory model and unsafe guide; target support/ABI; standard library API; CLI/manifests/lockfile; LSP documentation; AI intent/evidence schema and policy, proof fragment limitations, independent oracle methodology and threat model; conformance guide; benchmark harness and results; contribution instructions, license decision, security policy and release checklist.

Each implementation handoff states commit SHA, requirements IDs completed, exact commands/test counts, tests skipped/failures, actual measured metrics, known risks, pending gates and owner decisions. Do not claim that a feature is done when only documentation exists.

## 15. Definition of done and design decisions still open

**A feature is done only when:** approved semantics + implemented code + positive/negative tests + cross-component integration where applicable + docs + observed green required CI + evidence tied to exact commit. For proof-required behavior, policy must additionally confirm proof obligations under recorded assumptions. Missing evidence is UNKNOWN. Performance numbers are reported only from reproducible runs. For security-sensitive paths use appropriate review and threat/misuse tests.

Open decisions needing ADRs: Rust toolchain version and minimum supported version; first backend and target ABI; ownership syntax/lifetime inference approach; string lowering and allocator; effect vocabulary and capability model; contract syntax and precise semantics; proof fragment/solver/certificate strategy; manifest schema and trust/approval mechanism; sandbox portability; registry design and license; stable release target matrix; name collision clearance. Proposed default choices in this document guide experiments but are not pre-approved irreversible decisions.

**Primary success metric:** Developers and AI agents can implement a nontrivial program, state its intended behavior independently, compile it to native code, test it against a trustworthy specification, inspect proof/effect/assumption evidence, and ship the exact verified artifact without silently approving unknown behavior. Omnix must be honest about what it can prove, what it checked, and what still requires human judgment.
