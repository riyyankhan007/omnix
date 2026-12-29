# ADR 0004 — G5 memory architecture: hybrid stack / owned / region / shared / selective-GC

Status: **CONDITIONALLY APPROVED FOR RESEARCH ONLY** (founder,
29 Dec 2026). The research direction — hybrid tiers, escape analysis,
selective-GC study, matched benchmarking — is approved. The breaking
aliasing → value-semantics change (§2, §7) is **explicitly NOT
approved**; it needs its own founder decision with the compatibility
evidence in `spikes/g5-memory/COMPATIBILITY.md`. No phase in §9 is
authorised to land by this status; each still needs its gate.
Date: 29 Dec 2026. Supersedes nothing; ADR 0003 (G4 conservative GC)
remains the implemented model. No G4 code, `runtime.c`, compiler
or workflow change is authorised by this document.
Evidence: isolated spike `spikes/g5-memory/` (bench.c, escape.py,
results.json, RESULTS.md; actual-compiler benchmarks omnix/*.omx +
tiers.c + run_omnix_bench.py → OMNIX_RESULTS.md; executable aliasing
cases aliasing/*.omx + check_aliasing.py; COMPATIBILITY.md).
Requirements touched: MEM-01..MEM-10, PR-03, PR-05, PR-10,
CON-01..CON-04, LANG-10, LANG-15, FFI-01.

Correction 29 Dec 2026: §1's "interior pointers are not roots" is
stale — the GC recovery (`docs/G4-GC-RECOVERY.md`) made interior and
one-past-the-end addresses roots, with fail-closed collection. The
founder conditional approval of QA-D10 step alignment
(`docs/G4-D10.md`) does **not** accept this ADR, start G5, or change
the native deviation it records: interpreter step accounting is not
a native security boundary and native has no step limit
(DEV-NATIVE-STEP), so any G5 design claiming CPU/DoS bounds must
address native fuel explicitly rather than inheriting interpreter
accounting.

## 1. Context: where G4 actually stands

Implemented (ADR 0003 addendum 2): every heap value (String, List,
Map, Record, Enum, Option, Result) is a block with a 32-byte header
in a registry list, reclaimed by a conservative tracing collector.
Roots are callee-saved registers (setjmp) + main-thread stack; heap
words are scanned conservatively; collection triggers when allocation
since last collection exceeds max(32 MiB, 2×live); freed blocks go to
size-class buckets capped at 32 MiB; 1 GiB live budget traps
OMX-RUNTIME-005. Reference semantics: assignment aliases, mutation
through one alias is visible through another. Single-threaded.
No finalizers, no weak refs, interior pointers are not roots.

What this buys: no UAF/double-free in safe code, cycles collected,
bounded heap for bounded-live-data programs (string churn ~5.4 MiB
RSS; 1h stress flat ~57 MiB), zero user annotation, tiny runtime.

What it costs, measured or structural:
1. **Every allocation pays**: malloc + 32B header (50% overhead on a
   64B object) + registry insertion, even for values that die in the
   same expression. No stack allocation, no SSO, no scalar
   replacement for heap types.
2. **Retention floor**: 32 MiB trigger + 32 MiB free-bucket cap means
   a churn program's RSS sits at ~73 MiB in the spike replica
   regardless of live data (live data ≈ 0). Tuning the threshold
   down trades RSS for more frequent full scans; the knob has no
   good setting because scan cost is O(registry + heap words).
3. **Pause ∝ registry**, not live set: hash table is rebuilt and
   every heap word of every marked block is probed per collection.
   With a 200k-node live set + churn, spike: 326 ms vs 17 ms hybrid.
4. **Conservative roots**: false retention (address-shaped integers),
   no moving/compaction ever (interior/ambiguous pointers), no
   precise finalization, and it cannot extend to multiple threads
   without scanning every thread stack + stopping the world or
   adding write barriers — none of which exists.
5. **No deterministic cleanup**: files/sockets/locks cannot be
   released at scope end (MEM-03 unmet); there is no drop concept.
6. **Aliasing semantics block optimisation**: because any alias may
   mutate, the compiler cannot prove non-escape/non-aliasing, so
   escape analysis, COW and stack promotion are unsound to apply
   silently. This is the deepest cost: it caps all future perf work.

G5 adds modules, generics, closures, concurrency/async and FFI
(REQUIREMENTS gates). Each interacts with memory: closures capture,
async state machines store locals across suspension, threads share,
FFI hands pointers to code the collector cannot scan. Deciding the
model *after* those land would bake conservative-GC assumptions into
every one of them. Hence this ADR now, implementation phased later.

## 2. Decision proposed: five tiers, one default path

The programmer writes ordinary code. The compiler assigns each
allocation site a tier by escape/alias/cycle analysis; explicit
types exist only where inference cannot or should not decide.
Tiers, cheapest first:

| Tier | When | Reclamation | Header | User syntax |
|---|---|---|---|---|
| 0 Stack/inline | non-escaping, bounded size | scope exit, free | none | none (inferred) |
| 1 Owned | single owner, escapes by move/return | deterministic drop at scope end | none (debug builds may add) | none default; `Box<T>` explicit for recursive/large |
| 2 Region | common death point (request/task/parse) | bulk reset/free of arena | none per object | `region` block or inferred from task/request scope |
| 3 Shared (RC) | ≥2 owners, acyclic | last release drops, deterministic | strong+weak counts | `Shared<T>`, `Weak<T>` |
| 4 Gc (selective) | cycle-capable graph | precise tracing, only Gc nodes scanned | mark + type descriptor | `Gc<T>` explicit, or inferred only with opt-in |

Rules that make it one model rather than five:
- **Value semantics by default.** Records/enums/Option/Result are
  values; String/List/Map are values with copy-on-write storage
  (Swift-style). Assignment copies logically; sharing is an
  optimisation the compiler must prove invisible (unique check
  before mutation). This *replaces* G4 aliasing semantics — a
  breaking change, see §7.
- **Borrowing is inferred, lifetimes are mostly invisible.**
  Function parameters borrow by default (`fn f(xs: List<Int>)`
  reads, does not consume) unless the body stores/returns/moves the
  value, in which case the signature is inferred consuming and
  shown in docs/LSP. Explicit lifetime names are required only for
  stored references in public types — proposed to be rare and
  linted. No `&`/`&mut` in ordinary code; exclusivity (many readers
  XOR one writer) is checked by the compiler, diagnostics name the
  two conflicting uses.
- **Escape analysis is an optimisation, never semantics** (MEM-07):
  tier 0 vs 1 vs 2 must be unobservable except through the
  allocation profiler / `no-alloc` effect. If analysis is unsure,
  it falls to a more general tier, never to unsoundness.
- **Shared/Gc are visible in types** because they change semantics
  (identity, aliasing mutation, cycle behaviour, thread rules).
  Inference may *suggest* them via diagnostic; it may not silently
  introduce them.
- **Deterministic cleanup**: `drop` runs at scope end, reverse
  declaration order, fields in declaration order; also on panic
  unwind and async cancellation (§5). Gc-tier objects get no
  guaranteed drop timing — resources (files, locks) are therefore
  forbidden inside `Gc<T>` without an explicit close, enforced by
  type rule, not convention.
- **Allocation failure** keeps trapping OMX-RUNTIME-005 with span;
  fallible allocation is available as `try_alloc` returning Result
  in the stdlib, not a second language mode.

Illustrative surface (sketch, not committed syntax):
```omnix
fn total(xs: List<Int>) -> Int { ... }        // borrows xs, inferred
let cfg = Shared(Config.load());              // aliased, acyclic
let cache: Gc<Graph> = Gc(Graph.new());       // may cycle
region request { let ast = parse(body); ... } // bulk-freed
let weak = Weak(cfg);                         // breaks back-edge
```

## 3. Comparison with existing models

| | Rust ownership | Java GC (G1/ZGC) | Go GC | Swift ARC | Omnix G4 conservative GC | Proposed hybrid |
|---|---|---|---|---|---|---|
| Reclamation | deterministic drop, borrow checker | generational, mostly/fully concurrent, evacuating (G1) or load-barrier (ZGC) | concurrent tri-colour mark-sweep, non-moving, non-generational, write barrier + pacer | deterministic RC, value types + COW | STW conservative mark-sweep, registry scan | tiered: stack/owned/region/shared, tracing only for Gc |
| Cycles | leak via Rc, Weak to break | collected | collected | leak, weak/unowned to break | collected | collected only in Gc tier; Weak elsewhere |
| Pause | none (drop cost at scope) | sub-ms–ms goals, throughput cost | short STW phases, ~25% CPU marking target | none, but release cascades can spike | O(registry+heap words), grows with heap | none outside Gc tier; Gc pause ∝ Gc subgraph only |
| Per-object cost | 0 | header + barriers + remembered sets | header + write barrier on pointer stores | retain/release traffic, atomic for classes crossing threads | 32B header + registry + malloc | 0 tiers 0–2; counts tier 3; descriptor tier 4 |
| Safety proof | compile-time, incl. data-race freedom | runtime + verifier | runtime + race detector (dynamic) | compile-time exclusivity + ARC | construction (no free) | compile-time tiers 0–3; precise tracing tier 4 |
| Usability cost | lifetimes, move errors, `Rc<RefCell>`/`Arc<Mutex>` composition | tuning, heap sizing, finalizer hazards | escape analysis surprises, GC tuning knobs | retain cycles are user's bug, capture lists | none today; aliasing surprises | move/borrow errors possible; Shared/Gc explicit |
| Concurrency | Send/Sync checked | shared heap, locks/atomics | goroutines + channels, shared heap | actors, Sendable checks | single thread only | Send/Sync-equivalent by tier (§5) |
| FFI | raw pointers in unsafe, pinning manual | JNI pinning/copying | cgo pointer rules, non-moving helps | C interop, unmanaged refs | unscanned C pointers retain/leak | owned/region buffers pin-free; Shared/Gc need handles (§6) |
| Runtime size | minimal | large VM | scheduler+GC runtime | moderate runtime | tiny (current strength) | small; Gc tier optional per binary |
| Determinism | high | low (GC timing) | low-medium | high except cycles | medium (collection timing visible in RSS) | high tiers 0–3 |

Reading of the table: Java/Go prove tracing GC can be excellent —
with decades of engineering, precise stack maps, write barriers,
concurrent marking and large runtimes. Omnix cannot replicate ZGC
in G5 and should not try; PR-04 (no mandatory managed runtime) and
the footprint scorecard (<10 MiB RSS, <1 MiB binary) forbid it.
Rust proves compile-time ownership gives determinism + race freedom,
at a learning-curve cost Omnix wants to soften via inference and
value semantics. Swift is the closest precedent for the proposed
default path (values + COW + deterministic RC + explicit weak),
and its known failure — silent retain-cycle leaks — is exactly what
the selective Gc tier and cycle diagnostics are meant to cover.

## 4. Spike evidence (spikes/g5-memory, median of 5, this machine)

Hand-specialised C upper bounds; analysis not implemented; current
replica favours current (explicit roots). Full table in RESULTS.md.

| workload | current GC | best hybrid tier | other tiers (honest losses) |
|---|---:|---:|---|
| churn 2M non-escaping 64B | 142 ms, 73.6 MiB | stack 2.5 ms, 1.6 MiB (57×) | owned 28 ms, region 12 ms, RC 35 ms |
| tree 200k nodes ×20 | 287 ms, 73.6 MiB | region 50 ms, 13.8 MiB (5.7×) | owned 214 ms — only 1.3×, malloc/free per node is real |
| request 20k×200 allocs | 200 ms, 73.7 MiB | region 15 ms, 1.6 MiB (13×) | owned 73 ms, RC 80 ms |
| share handle ×5M | **2.7 ms (pointer copy wins)** | RC 24 ms | atomic RC 108 ms (40×), clone 58 ms |
| cycles 20k 2-cycles ×10 | 13.1 ms, 6.9 MiB | region 3.0 ms | selective GC 14.9 ms — *slower* than current here; RC leaks 32,000,000 B, RSS 38.2 MiB |
| 200k live + 2M churn | 326 ms, 98.1 MiB | hybrid 17 ms, 18.4 MiB (19×) | region-live 11 ms, 15.3 MiB |

Advantages demonstrated: non-escaping and common-death-point
allocation — the common case in parsers, request handlers, string
processing — avoids allocator, header, registry and scan entirely;
RSS floor collapses from ~73 MiB to ~1.6 MiB; large-live-set churn
no longer rescans the live heap.
Disadvantages demonstrated, not hidden:
- **Sharing is where GC wins.** A bare pointer copy (2.7 ms) beats
  RC retain/release (24 ms) and crushes atomic RC (108 ms). Any
  workload that passes handles through unknown code pays this;
  only compiler elision of local retain/release pairs (Swift does
  this aggressively) narrows it, and elision is unproven here.
- **Owned ≠ free.** Per-node malloc/free tree drop is barely faster
  than the GC it replaces; without region/stack promotion,
  ownership alone is a determinism win, not a speed win.
- **Selective GC is not magic.** On pure cycles it was slower than
  the current collector (per-node malloc, no free buckets). Its
  value is confining scan cost to the cyclic subgraph, which only
  pays when the rest of the heap is large (live workload).
- **RC leaks cycles silently** (32 MB in 10 reps) — the Swift
  failure mode, reproduced. Without cycle diagnostics or the Gc
  tier, tier 3 alone is a regression in safety vs G4.
- Numbers assume the compiler *knows* the tier. Misclassification
  (false escape) silently demotes stack→owned→shared; the spike
  measures none of that risk.

### 4.1 Actual Omnix compiler benchmarks (not only hand C)

`spikes/g5-memory/omnix/*.omx` compiled with `omnix-rs build` and run
natively, vs matched prototype tiers (`tiers.c`, same counts/work,
checksums asserted identical; median of 5, shared machine, full table
+ build times/binary sizes in OMNIX_RESULTS.md). Headline shape:
non-escaping churn (list/record/string), request-shaped allocation and
live-set churn are where the real G4 runtime pays most against
stack/region/hybrid tiers and carries a tens-of-MiB RSS floor at
~zero live data; `share` is the counter-case where G4 aliasing (bare
pointer copy) beats atomic-RC and clone tiers, and value semantics
only matches it if borrow inference elides the copy (unproven).
`request_map` is an Omnix-only baseline (no honest matched C tier).
Tier rows remain upper bounds: one C block vs Omnix container+impl,
no bounds checks, exact GC roots favouring the gc replica.

## 5. Concurrency, async, races, cleanup

- **Threads**: values move between threads if their type is
  `Send` (owned/stack/region-external data); `Shared<T>` is the
  cross-thread handle and uses atomic counts only when it actually
  crosses (compiler-proven thread-local Shared uses non-atomic
  counts — the 24 ms vs 108 ms gap is why). Mutable shared state
  requires `Shared<Mutex<T>>`/`Shared<RwLock<T>>` or actor-style
  isolation; `Sync` means `&T` may be shared. Borrowed references
  never cross threads unless scoped-thread rules prove join.
  This is Rust's Send/Sync discipline with inferred defaults.
- **Data races**: impossible in safe code by exclusivity + Send/Sync
  checking (PR-03, CON-02). Interior mutability (`Cell`/`RefCell`
  equivalents) is single-thread, runtime-checked, panic on conflict
  with stable diagnostic — never UB.
- **Async**: futures are owned state machines; locals live across
  suspension points are fields of the future (tier 1), so no GC
  root scanning of suspended stacks and no pinning surprises except
  self-referential futures, which require `Pin`-equivalent explicit
  marking. Cancellation runs drops of live locals in reverse order
  (CON-01 deterministic cleanup). A borrow across an `await` is
  rejected unless the borrowed value is owned by the future —
  diagnostic must say so plainly; this is the most likely
  usability cliff and needs its own compile-fail corpus.
- **Regions + concurrency**: a region is single-threaded by
  default; task-per-request regions are the cloud pattern (§6).
  Sharing region data across threads requires moving it out
  (copy/owned promotion) — checked, not copied silently.
- **Panic/unwind**: drops run during unwind; a drop that panics
  during unwind aborts with stable trap (no double-unwind UB).
  Gc-tier and region-tier bulk free run no user drop code, hence
  the resource-in-Gc ban in §2 and a lint for resources in regions
  (region exit must close them explicitly or via owned wrapper).

## 6. Interop and targets

- **C FFI (FFI-01)**: owned buffers and region buffers are stable,
  non-moving, passable as `(ptr,len)` with a documented lifetime;
  C must not retain beyond the call unless ownership transfers via
  explicit `into_raw`/`from_raw` pair in unsafe scope. `Shared<T>`
  crosses as an opaque handle with retain/release C functions.
  `Gc<T>` never crosses as a raw pointer (collector may move in
  future; today it must not be retained unscanned) — handle table
  only. Callbacks into Omnix carry an explicit context handle;
  panic never crosses the boundary (trap converted to error code).
- **Rust interop**: via C ABI only in G5; ownership mapping is
  documented (Omnix owned ≈ Box, Shared ≈ Arc, Weak ≈ Weak,
  region ≈ arena crate pattern, borrow ≈ &/&mut). No direct
  Rust-ABI promise.
- **Python/JVM/JS (FFI-03, research)**: adapters sit on the C ABI +
  handle table; Python's own RC/GC means Omnix handles held by
  Python objects need finalizer-registered release, and cycles
  spanning both heaps are *not* collected — documented limitation,
  same as every embedding story.
- **GPU (research)**: device buffers are owned resources with
  deterministic drop; host↔device copies are explicit effects.
  No GC/RC on device; region = command-buffer lifetime. Kernel
  code, if ever, is a restricted subset (no Shared/Gc/alloc).
- **Cloud/serverless**: region-per-request + stack promotion is
  the cold-start story: no GC warmup, RSS floor ~1.6 MiB in spike
  vs ~73 MiB, deterministic teardown between invocations. This is
  the strongest product argument for the hybrid.
- **WASM**: tiers 0–3 map directly onto linear memory (stack,
  malloc/free, bump region, counts) with no host GC required —
  unlike a tracing-GC-first design, which would need WasmGC and
  lose portability to non-GC hosts. Gc tier on WASM is either
  compiled-in precise collector over linear memory or mapped to
  host WasmGC where available; semantics identical, profile-gated.

## 7. Migration from G4 semantics (breaking, NOT approved)

Executable evidence: `spikes/g5-memory/aliasing/*.omx` +
`check_aliasing.py` (10 cases, G4 outputs verified natively;
full analysis in COMPATIBILITY.md §1–2). Findings that sharpen
this section beyond the original sketch:

- The dominant breakage mode is **silent**: list/record/map alias
  mutation, nested list-in-record, sort-through-alias, returned
  alias and the two-names-one-buffer pattern (6–8 of 10 cases)
  compile unchanged and print different answers. Only callee
  mutation of a parameter is reliably loud (borrow-by-default
  diagnostic), and `let`-alias mutation is loud only if `let` is
  made deeply immutable — a decision in itself (§11).
- Corpus dependence is concrete, not hypothetical:
  `examples/g4/stress_bounded.omx` relies on aliasing by design with
  an externally recomputed checksum contract, and
  `aliasing_and_bounds` in the compiler tests asserts it.
- Two non-breaks matter: String is already value-like, and identity
  is unobservable in G4 (`==` on collections is rejected), so no
  identity-comparison code exists to break. Cycles are also not
  constructible in the G4 surface (`List<ListInt>`,
  `Option<Record>` rejected), so cycle collection is insurance for
  future types, not load-bearing today.

1. Aliasing → value semantics changes observable behaviour:
   `let b = a; b.push(x)` no longer mutates `a` for List/Map/Record.
   G4 tests/examples relying on aliasing must be migrated;
   a `--compat=g4-aliasing` profile keeps the conservative GC and
   old semantics for one milestone, then is removed or kept as a
   documented legacy profile — founder decision, not yet taken.
   Required before any flip (COMPATIBILITY.md §5.3): aliasing lint
   with suggested fixes run over the corpus, dual-semantics
   differential oracle, per-package edition marker.
2. Move errors become possible where G4 always aliased. Mitigation:
   COW makes most copies cheap, borrow-by-default parameters avoid
   most moves, diagnostics suggest `.clone()`/`Shared` explicitly.
3. Deterministic drop makes cleanup timing observable (new
   guarantee, MEM-03); code that relied on process-exit cleanup
   still works.
4. Conservative GC remains as fallback profile until hybrid passes
   differential + stress parity (§9); it is not deleted on spec.

## 8. Generics, closures, contracts, AI verification

- **Generics (LANG-10)**: monomorphised; tier is a property of the
  instantiation's allocation sites, not the generic definition.
  Bounds may require `Send`/`Sync`/`Copy`; a generic container
  stores elements owned unless parameterised `Shared<T>`/`Gc<T>`.
  Monomorphisation budget includes per-tier code duplication.
- **Closures (LANG-15)**: capture modes inferred — borrow (non-
  escaping closure), move (escaping), Shared (shared capture).
  Escaping closure capturing a borrow is rejected with the same
  diagnostic as async borrow-across-await. Capture of `self`-like
  owner by stored closure = cycle risk: diagnostic suggests Weak
  capture, mirroring Swift capture lists but compiler-prompted.
- **Contracts/effects**: allocation is an effect. `effects []`
  (pure) implies no heap allocation beyond tier 0; `no-alloc`
  annotation is machine-checked against tier assignment, so a
  contract can *prove* a hot path allocates nothing. Resource
  bounds in intent manifests (AI-01) can state peak-live-bytes per
  region; the compiler emits tier assignment as evidence, and a
  tier demotion (stack→shared) in a diff is a reviewable event,
  not a silent perf regression. Ownership/borrow checking is
  itself AI-verification surface: generated code that aliases
  mutably or leaks cycles fails compilation with a named rule,
  which is stronger evidence than tests. UNKNOWN analysis results
  demote tier; they never pass a `no-alloc` obligation (§8.5 rule).
- **Verification of the checker**: compile-fail corpus for
  use-after-move, borrow-outlives-owner, double mutable borrow,
  borrow-across-await, Send violations, cycle-without-Gc/Weak;
  differential oracle (Python) implements value semantics;
  MIR verifier checks tier assignment is consistent with
  ownership state before/after each pass (COMP-06). The borrow
  checker is trusted computing base (MEM-12) and must be fuzzed.

## 9. Phased plan with gates (each phase independently shippable)

| Phase | Deliverable | Gate evidence |
|---|---|---|
| G5.0 | Precise type descriptors + escape analysis in *diagnostic-only* mode over MIR; report tier each site *would* get | analysis agrees with hand-labelled corpus; zero semantic change; differential unchanged |
| G5.1 | Value semantics + COW + stack/SSO promotion (tier 0), compat profile for G4 aliasing | differential vs Python oracle on migrated corpus; churn/request benchmarks vs G4 baseline; aliasing migration list complete |
| G5.2 | Owned/move/borrow inference (tier 1), deterministic drop, compile-fail corpus | MEM-01..03 evidence; drop-order tests incl. panic; no-alloc effect checking |
| G5.3 | Regions (tier 2), request/task scope integration | region escape compile-fail tests; request benchmark; RSS floor measured |
| G5.4 | Shared/Weak (tier 3), Send/Sync, atomic-only-when-crossing | cycle-leak diagnostic tests; thread stress; share benchmark incl. elision rate |
| G5.5 | Selective Gc (tier 4) **only if** G5.4 data shows real cyclic-graph demand | precise collector fuzz + stress; pause ∝ Gc subgraph measured; else defer to research |
| G5.6 | Retire or freeze conservative GC profile | hybrid passes 1h stress + differential parity; founder sign-off |

Estimated complexity, honestly: G5.0–G5.1 moderate (analysis +
COW); G5.2 is the large one (borrow checker is the hardest
component Omnix will have built; Rust took years to make its
diagnostics good); G5.3 small once lifetimes exist; G5.4 moderate;
G5.5 moderate but optional. Total is a multi-milestone programme,
not a G5 checkbox. Scorecard impact if completed: safety/memory
3→4 and performance headroom, *claimed only with evidence* per
OMNIX-QUALITY-STANDARD; concurrency remains 0 until CON work lands
on top of Send/Sync.

## 10. Alternatives rejected

- **Keep conservative GC, tune it** (lower threshold, precise stack
  maps): fixes RSS floor partially, never fixes determinism,
  threads, FFI scanning, or aliasing-blocked optimisation. Retained
  only as compat/fallback profile.
- **Full Rust model with explicit lifetimes everywhere**: proven,
  but contradicts Omnix usability goals and AI-generated-code
  ergonomics; inference-first keeps the safety, hides the syntax
  until stored references force it.
- **Precise generational/concurrent GC (Java/Go path)**: best
  usability, worst fit: runtime size, pause/tuning surface,
  WASM/embedded/cloud footprint, years of collector engineering,
  violates PR-04 spirit.
- **Pure RC (Swift without Gc tier)**: deterministic and simple,
  but silent cycle leaks are a safety regression vs G4 (spike:
  32 MB leaked); acceptable only with cycle diagnostics + Weak,
  which is tier 3 of the hybrid anyway.
- **Pure regions**: superb for request/parse workloads, unusable
  for long-lived graphs with heterogeneous lifetimes; retained as
  tier 2.
- **Generational references / Vale-style, Hylo mutable value
  semantics**: promising research directions, insufficiently
  proven at Omnix's scale; revisit at G6 with G5.0 analysis data.

## 11. Risks and open founder decisions

1. Approve breaking aliasing→value semantics + compat-profile
   lifetime? (Blocks G5.1.) **Status 29 Dec 2026: NOT approved.**
   Research direction conditionally approved; this decision is
   explicitly reserved, with COMPATIBILITY.md as the evidence base.
   Includes the deep-`let` (loud) vs COW-`let` (silent) sub-decision
   and whether threading may ship before this decision (proposal:
   only over owned/`Shared` values, COMPATIBILITY.md §3.1).
2. Explicit `Shared<T>`/`Gc<T>` in types, or inference with
   diagnostics only? Proposal: explicit, inference suggests.
3. Is selective Gc in G5 scope, or research until demand is shown?
   Proposal: G5.5 conditional, default defer.
4. Borrow-error UX budget: accept Rust-like friction in exchange
   for determinism/race-freedom, mitigated by inference + COW?
5. Drop/panic semantics and resource-in-Gc ban as proposed?
6. Risk: borrow checker scope creep delays modules/tooling (G5's
   other goals). Mitigation: G5.0/G5.1 deliver value without it.
7. Risk: tier misclassification silently demotes performance.
   Mitigation: tier report in build output + no-alloc contracts.
8. Risk: COW uniqueness checks + RC traffic make shared-heavy
   code slower than G4 GC (spike share workload). Accepted,
   measured, documented — not hidden.

## 12. Conditional approval scope (29 Dec 2026)

Approved: research and prototyping in `spikes/g5-memory/` and this
ADR — escape/tier analysis design, matched actual-compiler
benchmarks, compatibility/concurrency/FFI constraint analysis, and
the stable-and-explicit ownership proposal (COMPATIBILITY.md §5:
observable semantics explicit in types/signatures and frozen; tier
assignment unobservable and free to improve per release).
Not approved: breaking aliasing/value-semantics change, any G4
code/runtime/compiler change, any §9 phase landing, merge or
release. G5.0 (diagnostic-only escape analysis) is the first phase
that would need separate authorisation, precisely because it is the
last one with zero semantic risk.

## References
ADR 0003 (G4 memory model + addenda); REQUIREMENTS.md MEM/CON/FFI;
OMNIX-QUALITY-STANDARD.md; spikes/g5-memory/{README,RESULTS,OMNIX_RESULTS,COMPATIBILITY}.md,
results.json, omnix_results.json, check_aliasing.py. External models per primary documentation: Rust
ownership/borrowing and Rc/Arc/Weak; Oracle HotSpot GC Tuning Guide
(G1 generational mostly-concurrent evacuating, ZGC concurrent
low-latency at throughput cost); Go GC (concurrent tri-colour
mark-sweep, hybrid write barrier, pacer/GOGC/GOMEMLIMIT); Swift ARC
(strong/weak/unowned, value types + COW, retain cycles). No
cross-language benchmark is claimed: no Java/Go/Swift toolchain was
verified in this environment.
