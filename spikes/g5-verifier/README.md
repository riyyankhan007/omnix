# Astra G5 experimental ownership checker, Phase 2

[Draft PR 5](https://github.com/riyyankhan007/omnix/pull/5) builds on research commit ee98b1c and G4 base 20a5ba597683b8288f6f4e484a2bb7a2c6f0979b. No production entry point or workflow is changed. The semantics below are working hypotheses for independent review.

## Reproduce

Use a trusted checkout, Python 3.11 and stable Rust with a working linker. No package installation is required. Run from spikes/g5-verifier.

~~~sh
python ci.py
python phase2.py 51731 1200
python check.py report "v2 let file Resource|init file;drop file;ok" > report.json
python check.py replay "v2 let file Resource|init file;drop file;ok" report.json
rustc --edition 2021 -O bench.rs
python measure.py
~~~

On Windows x64 GNU without GCC, set `$env:ASTRA_RUSTFLAGS="-C linker=rust-lld -C link-self-contained=yes"` before ci.py. Add those two -C flags directly to the benchmark build too. The proposed Windows hosted runner uses its default MSVC toolchain. ci.py builds verify.rs, lifecycle.rs, a read-only production compiler rlib and adapter.rs, then executes all checks including command-line replay. Look for the final lifecycle trace summary and exit status zero. To run a single program, pipe one line into ./verify or .\verify.exe. To inspect an advisory projection, pipe Omnix source into ./adapter or .\adapter.exe.

g5-proposed.yml is an **inactive proposal** for .github/workflows/g5-verification.yml. It checks out the exact PR head on Linux, Windows and macOS, disables persisted credentials and runs ci.py independently of G4. A separate approval and Muse coordination are pending before activation. The inherited workflow provides no G5 result. Windows x64 GNU is the only locally observed host. Linux, macOS and hosted Windows execution are unverified.

## Typed input

One bounded UTF-8 record per line. Start with `v2 `, separate declarations with semicolons, add a vertical bar, then separate instructions with semicolons. Success is exactly `OK 0`. Failures have a stable code and zero-based instruction index. Header errors use index zero. Reject missing output, malformed records and any non-OK status. Framing overflow terminates the stream.

~~~text
v2 type Pair left:Resource right:Resource;let p Pair|init p;share view@1 p.left;write p.right;end view@1;drop p;ok
v2 let f Resource;let out Resource;fn transfer own Resource Resource|init f;invoke transfer f out 2 4;drop out;ok;err
v2 let entries ListInt;arg index Int|init entries;share item@1 entries[index];push entries;end item@1;drop entries;ok
~~~

The last example fails ALIAS at instruction 2. See typed_cases.txt for all named positive and negative examples.

* Identifiers begin with an ASCII letter or underscore, followed by ASCII alphanumeric characters or underscores, at most 32 bytes. Declare nominal aggregates before use with type Name field:Type ... . Recursive by-value definitions fail. let introduces empty storage. arg introduces an immutable caller-owned public input. Int, UInt, Float, Unit and Bool are trivial. Resource, Local, ListInt and ListBool carry cleanup duties. Local cannot cross send. Nested aggregates are copyable only when all leaves are trivial. Transfers require exact nominal type identity.
* init constructs a fresh value. alloc constructs in the innermost open region. open NAME and close NAME nest strictly. Each live leaf has its own allocation generation and region token. move A B transfers those identities to vacant storage. copy A B creates fresh independent trivial leaves. drop consumes, read observes, write changes contents, push grows a list. send and return transfer to trusted sinks and are instructions, not terminators. A regional owner cannot escape. close checks outstanding loans and discharges all remaining regional leaves, including moved ones.
* Dot paths select fields. An initialized Int place supplies a dynamic index in xs[i]. Reads, writes and loans on elements conservatively alias the entire list. Index evaluation happens at loan creation. The verifier assumes runtime bounds checks. It cannot prove index range or element disjointness. Element moves are unsupported.
* share name@1 P and mut name@1 P bind shared and exclusive loans. use, edit and end take a versioned handle. Rebinding requires the previous loan to end and the generation to advance by one. Loan targets include allocation generations. origin HANDLE PUBLIC_PLACE requires the exact public leaf set and excludes indexed views. No inferred lifetime, reborrow or caller analysis.
* goto N jumps. if N and raise N explore fallthrough and an alternate or exceptional edge respectively. repeat K N takes K additional back edges to N. ok and err both require closed regions, ended loans and no outstanding nontrivial local owner. Branch and exception conditions are nondeterministic. A reachable exit does not prove termination.
* fn NAME own T T describes a consuming transfer that returns the same owner on success and cleans up on failure. fn NAME own T Unit consumes on either outcome. fn NAME borrow T Unit observes without retention. invoke NAME SOURCE DEST SUCCESS ERROR uses absolute successor indices and _ for a Unit result. These are trusted one-parameter effect summaries. They do not check arbitrary callee bodies. const and output preserve supported MIR scalar literals and output effects.
* The worklist retains the union of distinct incoming states including loan and region identities. Limits are 8,192 bytes, 256 operations, 64 leaves, 128 expanded places, eight nested field levels, 64 loan names, 12 active regions, 256 allocation/region identities, 16 extra repeat iterations and 2,048 reachable states. Unknown operations, dead code, malformed edges and budget exhaustion reject. Unbounded loops with fresh identities may conservatively hit LIMIT.

## Compatibility and counterexamples

Unprefixed Phase 1 programs still use verify.rs and cases.txt. The fixed x/y pair leaves and z are now one legacy collection-capable resource type. Original ee98b1c accepted a move from z into x.a but rejected push on x.a. Legacy loan registers a–d can be rebound **after end**. A later use names the latest binding. That grammar cannot identify a stale handle. Typed handles solve the distinction explicitly. counterexamples.json records original replay results and minimized semantic witnesses. These are separate from generated model disagreements. No generated disagreement was observed.

check.py executes the original concrete allocation model, malformed IR campaign and report replay. cfg_model.py independently enumerates bounded paths by cloning concrete heaps and call frames. It models actual object identities, scope membership, partial field construction, borrows, transfers and cleanup. It does not use the verifier's fixed point. Generated CFGs combine joins, optional unwind edges, loop-carried loans and owner restoration, nested regions, and three concrete callee behaviors. This is a structured subset of the typed IR. It excludes arbitrary layouts, unrestricted cycles, index projections and concurrent execution. phase2.py archives the first mismatch with seed, original, reduced IR and replay command. Reduction removes data operations and repairs branch offsets. It is not a globally minimal graph search.

### Observations

See observations.txt for Windows results. Phase 1 ran 161 cases, two seeds of 2,206 malformed and budget checks each, and 5,000 straight-line comparisons. Phase 2 added 55 named cases including one compatibility case, nine boundary checks and six archived witnesses. Do not sum overlapping examples as independent coverage. Seeds 51731 and 89512 each ran 1,200 CFG comparisons, with 2,387 distinct serialized programs across seeds. Zero observed acceptance mismatches. Diagnostic equivalence and formal soundness remain unverified.

Reports bind IR bytes, dialect, checker binary digest and version. Replay recomputes the full report. A matching rejection is still a rejection. Reports are unsigned. A compromised checker, translator or build environment is outside the assurance boundary. No theorem, external timestamp or runtime attestation is supplied.

## Actual cleanup and MIR advisory boundary

lifecycle.rs owns heap buffers and records real Rust Drop calls. Nine traces cover declaration order, single destruction, partial construction, partial move, replacement, early and normal return, propagation, nested LIFO regions and a caught panic with remaining field cleanup. The runner expects the panic hook on stderr and verifies the exact trace. Panic during another unwind, cancellation, abort mode, OS resource failure and actual Omnix destructor lowering are unverified. The abstract checker assumes infallible cleanup, so the panic trace exposes a specification decision.

adapter.rs invokes the unmodified Omnix compiler, then examines its typed MIR by shared reference. The supported subset is a single main block with immutable Int, Bool and Unit locals, constants, copies, print and a void return. Each operation keeps its original line, column and byte offset in a parallel source map. The block span supplies the terminator location. Effects beyond output, mutable or unsupported locals, arithmetic, calls, extra CFG blocks and nontrivial contracts are rejected. No production ownership decision depends on this tool. phase2.py interprets the projected operations separately and compares output with G4 for four programs, checks span offsets, and expects rejection on five other inputs. Advisory success for this subset says nothing about G4 aliasing containers. Use only trusted bounded source fixtures.

## Allocation measurements

measure.py replaces samples.csv and prints the summary in summary.txt. Windows x64 Rust 1.101.0 GNU, same host and optimized toolchain for each pair. One fresh process per variant, 100 batches of 1,000 items including the first batch, checksum on every batch. p99 is nearest rank by batch. Peak working set includes the process. Non-Windows peak uses Linux VmHWM if available, otherwise zero indicates unavailable. Clear time excludes early temporaries. Allocations include realloc calls, excluding the preallocated result buffer. Explicit bytes count source-level payload movements, excluding hidden compiler moves, scalar stores and allocator relocation. Stored size is the buffer element size excluding indirect storage.

|Pair|Median µs per batch|Observation|
|---|---|---|
|Inline fallback / owned, 64 bytes|118.05 / 109.10|Both made 1,000 allocation calls|
|Mixed inline / owned, alternating 9 and 64 bytes|45.80 / 95.15|500 / 1,000 calls|
|Direct field writes / temporary record|115.55 / 114.90|18,000 / 62,000 explicit bytes. No median win|
|Rc / Arc|6.10 / 14.35|Single-thread clone and release of an existing owner, no contention|
|Growing / reserved with view epoch checks|286.85 / 128.80|Capacity change invalidated the captured epoch, reserved case kept it|
|Resource group / separate array|1,108.35 / 675.30|Group includes an extra Vec, LIFO cleanup and optimization barriers|

Field construction writes directly into two fields of an initialized boxed record. It does not demonstrate compiler placement or eliminate zero initialization. Capacity epochs are experimental observations. The verifier forbids all growth while borrowed, even if storage was reserved. churn uses five fresh processes and matches the historical G4 checksum 4000028000000. No production performance ratio is inferred from standalone Rust.

## Decisions for independent review

ADR 0004 and ../g5-memory/COMPATIBILITY.md remain research inputs. No separately identifiable revised Gemini specification was available. Resolve public ownership inference versus explicit borrow declarations, origin subtyping, write and growth stability, whether error edges consume arguments, and whether region reset runs resource drops. Review counterexamples.json and typed_cases.txt before approving any semantics. Production integration would need a versioned effects contract, broader translator with exceptional CFG coverage, independent check of lowering and runtime traces, adversarial model coverage, and founder authorization. Neither this PR nor a green matrix grants those approvals.
