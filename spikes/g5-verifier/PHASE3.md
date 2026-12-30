# Phase 3 runtime integration and independent review

## Decision

**NO-GO for production integration.** This experiment is an external consumer of [Gemini PR 6](https://github.com/riyyankhan007/omnix/pull/6). The pinned input is [845f8e2](https://github.com/riyyankhan007/omnix/tree/845f8e212be67146d1b3b9fcee65af182b945995/spikes). Astra's checker and translation remain subject to independent review. The production compiler and GC have no dependency on this code.

## Reproduce from spikes/g5-verifier

~~~sh
git fetch origin gemini/g5-memory-runtime
python ci.py
python phase3.py 7123 1000
echo 'fn main(){let xs=[2,4];print(xs[1]);}' | ./adapter
echo 'v2 let a Resource;let b Resource|open r;alloc a;move a b;share q@1 b;use q@1;end q@1;close r;ok' | ./integrated
~~~

A full clone needs the pinned Git objects. Set GEMINI_GIT to a separate checkout containing them if necessary. gemini.py reads the named Rust modules using git show into a temporary directory, never invokes upstream build scripts and never writes upstream files. ci.py uses only the unmodified runtime. The dedicated workflow runs on pushes to Astra's research branch only. The [baseline matrix](https://github.com/riyyankhan007/omnix/actions/runs/52716016251) at 913562e predates integration. Check the exact Phase 3 head separately. A passing verifier workflow covers the supported subset only. It does not assert the entire runtime or optimizer passed its audit.

The separate audit intentionally exits nonzero on unresolved defects. Run it in a fresh directory of build outputs or stop if any build step fails.

~~~sh
python gemini.py
# At 845f8e2 the upstream optimizer fails E0308. To isolate its semantics:
python gemini.py --bridge --release
rustc --edition 2021 -O -C overflow-checks=yes --test audit.rs --extern runtime=libruntime.rlib --extern optimization=liboptimization.rlib
./audit --test-threads 1 --show-output
~~~

On GNU Windows use the README linker flags and .\audit.exe. The bridge changes only the temporary optimizer passes.rs line 187 from inserting v to inserting *v. No runtime correction. Replace the pin in gemini.py in a disposable copy to reproduce the historical 5edffd57a34399d63062223d1bda0d48a723d443 input. audit-observed.txt records that earlier optimized run, audit-845f8e2.txt records the revised optimized run. Thread IDs and rustc build paths were normalized. The four runtime contract failures on the revised input are independent of the optimizer correction. The two semantic optimizer failures require that correction to compile. No deliberately invalid reference was formed.

## Integration semantics

1. adapter.rs accepts a controlled single-block subset of the production MIR at G4 base 20a5ba5. It emits typed local metadata, source byte/line/column mappings, function effects, constants, copies, observable output and explicit synthetic cleanup at the terminator span. Strings use hex-encoded UTF-8 and owned copies. ListInt uses allocation, append, index and length operations. A list copy may become a move only from a last-use temporary in this block. LAST_USE_COPY records that precondition. Named alias copies, reassignments, unsupported calls, other list types, unsupported control flow and contracts reject. G4 uses GC and alias semantics. Explicit drops here model candidate obligations rather than observed G4 destructor order.
2. integrated.rs verifies all paths before allocation. It admits a smaller operational language than typed.rs. It excludes external ownership sinks and arbitrary calls on every path. Its RuntimeObligation uses a fresh binding identity for each resource, version 1 and conservative drop-order requirements. It allows only the original OwnedHeap or logged Region selection. No optimization pass is enabled in the execution path. Heap payloads use Rust ownership, Sso24 and TypedVec. The measured tickets represent logical resource owners, not underlying allocator calls. Destructors record each ticket once. Borrow handles preserve identity, exclusive edits touch a real resource, and a move transfers the same ticket. The integrated executor does not implement aggregate layout execution or general interprocedural execution.
3. Nested Gemini regions register real Ticket destructors. Explicit reset checks LIFO order, pending drop count and live payload bytes. Runtime faults unwind inner regions first. Early individual region deletion is unsupported. --raise takes the explicit error edge and --deny uses a zero-byte region budget. These are logical budgets, not physical allocator exhaustion. A 512-step fuel limit, 4,096-byte string limit and 128-element list cap bound the operational subset.
4. phase3.py tests eight successful string/list MIR programs, four explicit rejections, nine cleanup paths including a real bounds failure and region denial, four pre-execution ownership rejections, a hidden escape edge and five typed negative cases. The independent layouts.py model generates variable-width nominal trees up to four nested levels beneath the root with mixed leaf types. It explores both sides of branches, joins, bounded loops and unwind paths by cloning concrete heaps. The two seeds produced 2,000 distinct inputs with no observed acceptance differences. Dynamic index loans conservatively lock the container in both specifications. Actual bounds are tested separately at execution. Agreement on a shared conservative rule is not a proof of precision. The generator is bounded and does not cover every possible layout or arbitrary CFG. Failure JSON retains the seed, reduced graph and replay command.

## Independent findings at 845f8e2

|Priority|Scope|Observation and required resolution|
|---|---|---|
|Critical|Region lifetime boundary|Static review of region.rs found alloc_with_drop accepts unrestricted T but erases its lifetime into a deferred drop thunk. The reference returned from allocation does not constrain later deferred destruction. Require an outlives constraint or scoped API with compile-fail tests. Use only self-contained payloads here.|
|Critical|String representation boundary|Sso24 has public enum representations and as_str trusts UTF-8 via unchecked conversion. Constructor validation cannot enforce the invariant on every public value. Encapsulate storage and validate representation invariants before unchecked access. The harness uses validated constructors only.|
|High|Zero-sized region layout|zero_layout_alignment observes address remainder 1 for alignment 64, without dereferencing. The allocator's byte sentinel is unsuitable for typed aligned zero-sized references. Require aligned handling even when size is zero.|
|High|Optimizer build and equivalence|E0308 in bounds_check_elim. With the bridge, join_equivalence changed output 7 to 8 because block iteration was treated as path evidence. bounds_after_store lost a Bounds trap after an explicit store. Require predecessor intersection, invalidation on writes and a well-formed IR checker. If single assignment is required, reject programs that violate it before optimization.|
|High|Storage selection|strategy_requires_proof observed Stack even when non-escape was false and drop ordering required. Reject contradictory requests and unknown contract versions independently of lowering.|
|High|Allocation failure|fallible_capacity observed a panic instead of a controlled capacity error for an impossible byte layout. Real OOM was not attempted. Other infallible reserve, Box and Vec operations remain unverified under allocator failure.|
|Medium|Region reuse|region_reset_reuses_chunks retained 576 bytes after four identical three-chunk rounds instead of plateauing at 192. Reset clears all offsets but subsequent allocations only consult the last chunk. Distinguish live payload budget from committed memory.|
|Resolved for tested paths|Rc, Arc, Weak|5edffd5 dropped the ManuallyDrop wrapper without the payload. 845f8e2 explicitly drops the payload. Both final-release tests now observe one destruction and failed weak upgrade after last release. Races, overflow, panic safety and unsafe aliasing remain unverified.|
|Partial|SSO and collections|Valid strings 0–40 bytes, UTF-8 slicing, builder self-append, TypedVec length failures, FixedArray index checks and 500 map operations passed. Windows x64 object sizes were 24, 32 and 40 bytes for the three SSO names. No ABI assumption. No Miri or exhaustive concurrency claim.|

## Proposed production sequence

1. Gemini resolves the unsafe representation and lifetime issues, capacity contract, region reuse and optimizer invariants. Retest all minimized witnesses without the bridge, including debug, release and Miri where supported. Keep ownership-sensitive optimizations disabled.
2. Gemini independently reviews the verifier, loan generation rules, conservative alias projections and exceptional cleanup. Freeze a versioned contract only after founder approval. Include an explicit allocation identity distinct from a reusable source place and define partial-initialization and panic policy.
3. Extend advisory translation to block parameters, effects, alias-preserving list operations and all normal and exceptional exits. Compare source spans, trap ordering, output, destructor logs and live bytes against an independent oracle. Reject unsupported lowering before side effects.
4. Require reproducible cross-platform results on exact paired SHAs, a clean upstream audit, an agreed rollback strategy, independent acceptance and a separate founder decision before any production compiler or GC change.
