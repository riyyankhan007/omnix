# G5 memory: compatibility, concurrency/async/FFI constraints, ownership proposal

Status: **research under conditional approval** (ADR 0004). The founder
has conditionally approved the *research direction* (hybrid tiers,
escape analysis, selective GC study). The breaking aliasing →
value-semantics change is **not approved**. Nothing here authorises
changing G4 semantics, compiler, or runtime. Evidence:
`check_aliasing.py` (executable cases, G4 outputs verified natively),
`run_omnix_bench.py` / `OMNIX_RESULTS.md` (actual compiler vs tiers).

## 1. What G4 semantics actually are today (verified, not assumed)

- List/Map/Record assignment aliases; mutation through one alias is
  visible through every other (`docs/LANGUAGE.md`: "collections/records
  alias with observable mutation"; ADR 0003: "documented semantics,
  tested"). Confirmed natively for list push, record field assignment,
  map put, nested list-in-record, sort through alias, callee mutating a
  parameter, and a returned value aliasing its argument
  (`aliasing/01`–`08`, `10`).
- `let` is binding-immutable only: `let b = a; push_int(b, 2)` mutates
  `a` (`aliasing/10`). There is currently **no way to write a deeply
  immutable or uniquely-owned collection**.
- String is already value-like (immutable; rebinding never aliases,
  `aliasing/09`). String semantics need no breaking change; only its
  storage (SSO/COW) is a G5 question.
- Identity is not observable: `a == b` on lists is rejected
  (OMX-COMP-001, equality is scalar/String only). So value semantics
  would not break any identity-comparison code, because none can exist.
- Cycles are not constructible in the G4 surface: `List<ListInt>` and
  `Option<Record>` are rejected (OMX-TYPE-001), so no program today can
  build a cyclic graph. The conservative GC's cycle collection is
  currently insurance for future types, not load-bearing for existing
  programs. This cuts both ways: selective-Gc/RC cycle risk is a G5
  *new-types* question, and dropping tracing GC today would break no
  existing program's cycle behaviour.

## 2. Breakage if value semantics replaced aliasing (the unapproved change)

Executable evidence: `python3 check_aliasing.py` — 10 cases compiled
with `omnix-rs build` and run natively; G4 column is measured, value
column is predicted under the ADR 0004 proposal.

| case | G4 actual | value semantics (predicted) | class |
|---|---|---|---|
| 01 list alias push | 4 | 3 | **SILENT** |
| 02 callee mutates param | 4 | compile error unless `inout` | LOUD |
| 03 record alias field | 42 | 1 | **SILENT** |
| 04 map alias put | 1 | 0 | **SILENT** |
| 05 nested list in record | 3 | 2 | **SILENT** |
| 06 sort through alias | 1 | 3 | **SILENT** |
| 07 returned alias | 3 | 2 or diagnostic | SILENT/LOUD |
| 08 two names, one buffer | 7, 5, 32 | 0, 0, 31 | **SILENT** |
| 09 string rebind | hello | hello | NO BREAK |
| 10 `let` alias mutates | 2 | 1 (COW) or error (deep `let`) | SILENT/LOUD |

The dominant failure mode is the worst kind: **the same program
compiles and prints a different answer**. 6 of 10 cases are unambiguously
silent; only parameter mutation is reliably loud, and only if
borrow-by-default makes mutating a borrowed parameter an error.

Corpus impact, concretely:

- `examples/g4/stress_bounded.omx` *depends* on aliasing by design
  (push through alias, pop through original, overwrite through alias;
  checksum is an externally recomputed contract in
  `scripts/stress_memory.py`). Under value semantics its checksum and
  `final_state` change silently — the exact pattern of case 08.
- `crates/omnix-compiler/tests/g4.rs::aliasing_and_bounds` asserts
  aliasing (`var b=a; push_int(a,2); print(len(b))` → 2). The test
  suite itself encodes the semantics.
- Helper-function style: `collection_churn(i, shared, table)` mutates
  both collections through parameters. Every such API needs `inout`
  (loud, mechanical) or a redesign to return-and-rebind.
- Read-only parameter passing (`binary_search(xs)`, `count_of(counts)`,
  `describe(student)`) is **unaffected**: borrow-by-default preserves
  both meaning and cost. This is most parameter passing in the corpus.

Conclusion: aliasing→value is not a refactor, it is a language edition
change with silent-breakage risk. It requires its own founder decision,
a compat profile, and a migration lint (§5) — none of which the
conditional research approval grants.

## 3. Concurrency / async design constraints (decide before G5 types land)

These constrain the memory model regardless of the aliasing decision;
getting them wrong is also silent-breakage territory.

1. **Sharing must be visible in types before threads exist.** If G5
   adds threads over G4 aliasing, every aliased list/map/record becomes
   implicitly shared mutable state: data races by construction, and no
   later `Shared<T>` introduction can retract that. Constraint: thread
   spawn accepts only values whose type proves safe transfer
   (owned/value/`Shared<T>` with synchronisation); plain aliased
   collections must not cross threads until the aliasing question is
   decided. This alone may force the aliasing decision before
   concurrency ships.
2. **RC count atomicity is a type-level fact, not a runtime flag.**
   Measured (OMNIX_RESULTS.md): share workload arc ~171 ms vs rc
   ~24 ms vs actual Omnix aliasing ~67 ms (incl. loop/call overhead) — atomic counts on every share are
   a real tax. Constraint: `Shared<T>` is atomic only if it can cross
   threads (compiler-proven thread-local ⇒ non-atomic), and that proof
   must be part of the type/effect system, not an optimisation that
   can silently flip.
3. **Async locals are owned state-machine fields.** Locals live across
   `await` cannot be stack-tier or borrowed from a caller frame; they
   are fields of the future (tier 1) or region-allocated per task.
   Constraint: borrow-across-await is rejected with a named diagnostic
   unless the borrowed value is owned by the future; cancellation runs
   drops in reverse declaration order. Self-referential futures need
   explicit pinning — decide the surface before async syntax freezes.
4. **Regions are single-threaded and non-escaping.** A region value
   crossing a thread or `await` boundary must be promoted (copy to
   owned) explicitly; silent promotion would make allocation cost
   unobservable and break `no-alloc` contracts.
5. **Interior mutability is runtime-checked, never UB.** Cell/RefCell
   equivalents panic with a stable diagnostic on conflicting borrow.
   Under aliasing semantics this is the *only* race defence, which is
   another reason aliasing + threads is untenable.
6. **Panic/unwind and drop:** drops run during unwind; drop-panicking
   during unwind aborts with a stable trap. Gc/region bulk free runs no
   user code ⇒ resources (files, locks, sockets) are forbidden inside
   `Gc<T>` and linted inside regions. MEM-03 (deterministic cleanup)
   is unmet in G4 and cannot be retrofitted onto aliasing: with
   aliases, "scope end" does not imply "last use".

## 4. FFI design constraints

1. **No raw pointer to a GC-managed or aliased value crosses FFI.**
   The conservative collector cannot scan C-held pointers; today such
   a pointer would be falsely retained or collected while C holds it.
   Constraint: `Gc<T>` and (until decided) aliased collections cross
   only as opaque handles with retain/release entry points.
2. **Owned/region buffers are the FFI fast path:** stable, non-moving,
   passable as `(ptr, len)` with a documented lifetime; C must not
   retain past the call unless ownership transfers via an explicit
   `into_raw`/`from_raw` pair inside an unsafe scope.
3. **`Shared<T>` crosses as a handle** with C-callable retain/release;
   weak handles upgrade-or-null, never dangle.
4. **Callbacks** carry an explicit context handle; panic never crosses
   the boundary (converted to error code); re-entrant callbacks into
   Omnix must not trigger collection while C holds unscanned pointers
   (collection points are defined, not arbitrary).
5. **Cross-heap cycles are not collected** (Python/JVM embedding):
   documented limitation, same as every embedding story; finalizer-
   registered release for handles held by foreign objects.
6. **WASM:** tiers 0–3 map onto linear memory with no host GC;
   a tracing-GC-first design would require WasmGC. Keeping the Gc tier
   optional per binary preserves non-GC hosts.

## 5. Ownership semantics proposal: stable and explicit

Design goal: the parts a programmer can observe are **explicit in
types/signatures and frozen**; the parts that may improve between
compiler versions are **unobservable except through tooling**.

### 5.1 Frozen (semantic, breaking to change)

- Value semantics for records/enums/Option/Result; String/List/Map are
  values with COW storage *if and only if* the founder approves the
  edition change in §2. Until then G4 aliasing remains the semantics.
- `Shared<T>`, `Weak<T>`, `Gc<T>` appear in types wherever aliasing
  identity, shared mutation, or cycles are possible. The compiler may
  *suggest* them via diagnostic; it may never silently introduce them.
- Identity (`ptr_eq`) exists only on `Shared`/`Gc`; value equality is
  structural. (No G4 code can break: identity is unobservable today.)
- Drop order: reverse declaration, fields in declaration order, also
  on panic unwind and async cancellation. Resources forbidden in
  `Gc<T>` by type rule.
- Parameter modes are part of a public signature: `borrow` (default,
  read-only), `inout` (mutate caller's value), `move` (consume).
  Inferred modes are shown in docs/LSP; for `pub` functions the mode
  must be written or explicitly accepted, because an inference change
  across compiler versions would otherwise silently change an API.
- `let` means deeply immutable under value semantics (case 10 becomes
  a compile error, LOUD) — proposed, needs founder confirmation
  precisely because COW-copy is the silent alternative.

### 5.2 Unfrozen (optimisation, may change per release)

- Tier assignment (stack/owned/region) for value-semantics allocations:
  unobservable except via allocation profiler and `no-alloc` effect
  checking. A tier demotion in a diff is a reviewable perf event
  (tier report in build output), never a semantic change.
- COW uniqueness-check elision, RC retain/release elision, SSO
  thresholds, region inference from task/request scope.
- Escape-analysis precision: UNKNOWN demotes to a more general tier,
  never to unsoundness, and never satisfies a `no-alloc` obligation.

### 5.3 Migration machinery required before any semantics flip

1. `--compat=g4-aliasing` profile keeping conservative GC + aliasing,
   for at least one milestone, with a published removal/retention
   decision.
2. Aliasing lint over the G4 corpus: flag mutation through a name
   while another live alias exists (cases 01/03–08 pattern), mutation
   of a parameter (02), and `let`-alias mutation (10), each with a
   suggested fix (`Shared`, `inout`, `.clone()`, or restructure).
   The lint must run on `stress_bounded.omx` and report its deliberate
   aliasing before any flip is contemplated.
3. Differential oracle (Python interpreter) implements both semantics;
   migrated corpus must match G4 output under compat and value output
   under the new edition, with every diff reviewed — silent diffs are
   the point of the exercise.
4. Edition marker per file/package so mixed-semantics dependencies are
   explicit, not inferred.

## 6. What the actual-compiler benchmarks add (OMNIX_RESULTS.md)

Hand-C spike numbers (RESULTS.md) showed tier headroom in the abstract.
Compiling real `.omx` programs shows where G4 actually spends:

- Non-escaping churn (list/record/string) and request-shaped work are
  where the actual compiler pays most vs stack/region tiers, and its
  RSS floor (tens of MiB on churn workloads with ~zero live data) is
  the retention cost made concrete on real programs, not replicas.
- `share` is the honest counter-case: actual G4 aliasing (pointer copy)
  beats arc and clone tiers; value semantics only matches it if
  borrow inference elides the copy — unproven, and the reason §5.1
  freezes borrow as the default parameter mode.
- `live_churn` shows churn cost against a large live set in the real
  runtime; hybrid/region tiers confine that cost, the gc replica
  (exact roots, favouring GC) still pays registry scans.
- `request_map` has no matched C tier on purpose: a hand hash map
  would measure the spike, not a memory tier. It stands as an
  Omnix-only baseline for future G5.1 comparison.

Exact numbers, checksums, build times and binary sizes:
`OMNIX_RESULTS.md` / `omnix_results.json` (regenerate with
`run_omnix_bench.py`; shared-machine noise applies, medians of 5).

## 7. Decisions still required (not granted by conditional approval)

1. Breaking aliasing → value semantics + edition/compat lifetime (§2, §5.3).
2. Deep `let` (loud) vs COW `let` (silent) for case 10.
3. Explicit `Shared`/`Gc` in types vs inference-with-diagnostics (proposal: explicit).
4. Selective Gc in G5 scope vs research-until-demand (proposal: conditional).
5. Threading before or after the aliasing decision (§3.1 — proposal: after,
   or threads restricted to owned/`Shared` values only).
6. Borrow-error UX budget: Rust-like friction mitigated by inference + COW.
