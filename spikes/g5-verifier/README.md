# Astra G5 experimental ownership checker

Research only. Base [Muse G4 20a5ba597683b8288f6f4e484a2bb7a2c6f0979b](https://github.com/riyyankhan007/omnix/commit/20a5ba597683b8288f6f4e484a2bb7a2c6f0979b). Independent review requested. No production entry point, ABI decision, GC replacement or acceptance authority.

## Run from spikes/g5-verifier

Rust stable, Python 3.11+, standard libraries only. Tested on Windows x64 with Rust 1.101.0 GNU and Python 3.11.4. For that target without GCC, add `-C linker=rust-lld -C link-self-contained=yes` to each rustc invocation. On Unix use ./verify and ./bench. Use a dedicated local build directory or this directory with trusted executables.

~~~sh
rustc --edition 2021 verify.rs
python check.py
python check.py 89012 3000
echo "init x;mut a x.a;read x.b;end a;drop x;ok" | ./verify
python check.py report "init x;drop x;ok" > report.json
python check.py replay "init x;drop x;ok" report.json
rustc --edition 2021 -O bench.rs
python measure.py
~~~

On Windows PowerShell use .\verify.exe for the pipe. The report command also works on rejected IR. Replay checks equality with a fresh run including binary and IR digests. A matching rejection is still a rejection. Consumers must require status accepted separately. Rebuilding can change the binary digest. JSON is unsigned, with no trusted clock, identity, or provenance protection against replacement of the checker itself. G6 would need trusted builds, a versioned schema, bound translation inputs and an independent attestation policy.

## IR contract

Each UTF-8 line is one program. Semicolons separate instructions, whitespace separates tokens. One output record per input, stable diagnostic code then zero-based instruction number. OK 0 denotes acceptance. Exit status alone is insufficient. A framing overflow returns LIMIT and stops the stream. Reject missing records. Maximum 8192 bytes, 256 instructions, 8192 reachable instruction/state pairs and array length 4096. A bounded breadth-first worklist explores both successors of if. Joins retain a set of distinct incoming states. Identical states converge on loop back edges. Dead instructions, out-of-range successors, no reachable exit and unknown instructions fail closed. A reachable exit does not imply termination on every path.

* x and y each own two disjoint resource leaves .a and .b. z is a single resource leaf with collection operations. v and w are trivial copyable values. t is local-only. p is the sole immutable public input. No user-defined layouts.
* init P creates a fresh owner in vacant storage. alloc P does so inside a single open region. open and close delimit that region. close performs abstract cleanup of all its remaining leaves and fails on outstanding borrows. No nested regions. read P, write P and push z require initialization. Writes modify contents without replacing ownership.
* move P Q transfers leaf duties into empty compatible storage, including region provenance. copy P Q duplicates only trivial data. drop P consumes a duty. return P, send P and capture P transfer ownership to a trusted external sink. These are transfer instructions, not terminators. Local-only t cannot be sent. Scope cleanup must be explicit before ok or err. No transfer of arena owners.
* share R P, mut R P, closure R P and view R z create loans in registers a through d. Only mut grants exclusive edit. use R, edit R and end R act on current bindings. escape R rejects a borrowed escape. origin R p checks exported reference provenance against p. It is a declaration check, without a caller model. Rebinding discards a register name's old identity, so translators must preserve reference identity.
* goto N and if N use absolute instruction indices. if also falls through. array N K checks positive declared length against initialization count only. It does not prove G4 array construction or alias safety.

## Evidence and reproducibility

cases.txt contains expected code, invariant and executable input per row. 161 distinct programs, 49 accepted and 112 rejected. check.py enforces distinct inputs and expected codes. observations.txt records both seeds. The 2,206 rejection checks per seed include malformed bytes, CFGs, type and ownership transitions, lengths, registers, frame and state exhaustion. The repeated suite is not additional unique regression coverage.

model.py executes concrete allocation identities with an object table, region identities, references and a reclamation ledger. It never joins states. Differential coverage is limited to straight-line programs over scalar resource slots, explicit loans, regions and transfers. Seeds 50731 and 89012 produced 5,000 comparisons, 2,448 accepted and 2,552 rejected with zero observed acceptance mismatches. Diagnostic equivalence is not tested by the model. The generator favors legal prefixes, then perturbs them. This distribution is biased. Repeat with python check.py SEED COUNT. On disagreement inspect mismatch.json with original, reduced sequence and replay command. Malformed campaigns retain isolated failures in fuzz-failure.json and reduce crashes by deletion. Preserve minimized cases in cases.txt after reviewing the expected result. No panic or differential failure artifact was observed. This harness exercises the experimental checker only.

## Architecture questions for Gemini and independent reviewers

ADR 0004 and ../g5-memory/COMPATIBILITY.md are research inputs. Gemini's revised specification was unavailable. The following are executable witnesses for decisions, not founder-approved semantics.

|Question|Program|Current response|
|---|---|---|
|Can a body silently consume a public borrow?|return p;ok|PUBLIC|
|Can an exported reference claim unrelated input origin?|init x;share a x;origin a p;ok|ORIGIN|
|Can a region be bulk-freed while its captured view lives?|open;alloc z;closure a z;close;ok|ALIAS|
|Can mutation preserve an active collection view without a stability guarantee?|init z;view a z;push z;ok|ALIAS|
|Can migration implicitly copy owned aggregates?|init x;copy x y;ok|NONCOPY|
|Can cleanup ignore one error edge?|init z;if 4;drop z;ok;err|LEAK|

No inference of lifetimes, reborrowing, nested projections, aliasing pointers, destructor bodies, panic during cleanup, cancellation, pinning, weak references, shared graphs, selective GC, FFI, interprocedural checking or actual thread interleavings. Drops are atomic and infallible. A live bit tracks a local cleanup obligation, not physical destructor execution. An external sink assumes responsibility. Region cleanup assumes the runtime performs required drops, unlike a raw bump reset. Unsupported syntax is rejected. A translator that erases effects could invalidate every conclusion.

## Standalone allocation experiments

measure.py overwrites samples.csv and prints the summary captured in summary.txt. Each non-churn variant runs in a fresh process for 100 batches of 1,000 items, including the first batch. p99 is nearest rank over batch durations. Every batch checks a checksum. Times include observation, allocation counters and buffer clear. Clear time excludes earlier temporary cleanup. Allocations include realloc calls, excluding the preallocated result buffer. Explicit copy volume is source-level payload bytes, excluding allocator relocation, scalar stores, implicit moves and optimizer effects. Stored size is the Rust buffer element size, excluding indirect allocations. The stack variant stores only its score, using a 22-byte temporary. RSS is cumulative process peak working set on Win64 or VmHWM on Linux, zero when unavailable. Small process differences are noisy.

* Short nine-byte inputs took 79.45 µs per owned batch versus 20.4 µs inline and 4.2 µs borrowed. Inline storage used 32 bytes versus 24 for String. Long fallback has a smoke assertion only.
* One buffer per eight strings used 1,000 allocation calls versus 8,000 separate. This is a grouped byte arena without general destructor support. Destination construction avoids an explicit 22-byte temporary copy. The clone/elide pair halves allocation calls. Reserving vector capacity reduced calls from 2,000 to 1,000 while p99 rose from 279.3 to 316 µs. Do not infer a tail guarantee.
* churn repeats ../g5-memory/omnix/churn_list.omx arithmetic on two million vectors in five fresh processes. Checksum 4000028000000 matches ../g5-memory/omnix_results.json. Rust median 125.27 ms, 2,000,000 allocation calls. Archived compiler-generated G4 Linux median 399.51 ms and 65.8 MiB, compiler digest prefix 9dd1f7d4cceb3e5e. Different hosts, allocator, safety checks and timing boundaries preclude a speedup claim. Current Windows G4 native comparison remains unverified due to the link failure in job 163135053075. No current G4 allocation count inferred.

## Proposed integration gates

1. Obtain an independently reviewed normative ownership contract, especially public modes, origins, region cleanup and thread transfer. Require founder approval for semantic changes.
2. Implement a separate diagnostic-only adapter with typed place IDs, explicit exceptional edges and source maps. Reject missing effects. Run paired compatibility fixtures and validate translation against the interpreter.
3. Expand the concrete model to CFG exploration and generation-aware handles. Require independent negative tests, platform CI, resource bounds and native drop traces before relying on reports.
4. Compare matched release binaries on one host, including long strings, actual resource drops and allocator pressure. Any production enforcement or representation change needs its own decision. No self-approval.
