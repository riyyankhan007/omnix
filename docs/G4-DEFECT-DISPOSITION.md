# G4 defect disposition — audited 29 Dec 2026

Candidate: `b19ebed` content, uncommitted local tree
`~/workspace/omnix-build`. No push/merge/G5/release. This file is the
authoritative per-defect record; where older docs
(`G4-FINAL-BLOCKERS.md`, `G4-PERF-QA.md`, `G4-CONTRACTS.md` §7,
`G4-QA-EVIDENCE.md`, `G4-STABILIZATION*.md`, `G4-ACCEPTANCE.md`)
disagree, this file wins and the disagreement is noted. Historical
docs are evidence snapshots, not current status.

Method (this pass, docs/defects only — `runtime.c` and
`benchmarks/g4` stress files not edited): every defect ID in the G4
docs was re-checked by code reading/grep against the current tree,
plus cheap executable probes where noted. Claims that could not be
cheaply re-verified are labelled with their prior evidence and are
**not** upgraded. Statuses:

- **FIXED** — fix present in current tree, evidence cited.
- **PARTIAL** — part fixed, named residual remains; reason, risk and
  owner gate given. PARTIAL is not PASS.
- **DEFERRED** — formally not done; reason, risk and owner gate given.
  No silent deferral: every ID below has a row.

Owner gates: **G4-EXIT** (before unconditional G4 exit/merge),
**UNTRUSTED** (before any untrusted-code execution surface or
DoS-resistance claim), **G5** (founder-approved G5 phase),
**RELEASE** (before any public release). Founder conditional
approval 29 Dec 2026 covers QA-D10 alignment only (see
`docs/G4-D10.md`); it does not accept any PARTIAL/DEFERRED row below.

Verification run in this pass: `python3 -m unittest
tests.test_g4_d10 -v` → 2 tests OK (26-case exact-stdout-before-trap
table + positive-budget validation; `tests/test_g4_d10.py` exists and
is reproducible, mirrored by `crates/omnix-compiler/tests/g4_d10.rs`).
Oracle probes (this pass): QA-D2 index assignment `[9, 2]`, QA-D3
snapshot `15`/`0`, QA-D5 `1_000`/overflow → Err, QA-D6 blank → Err /
`5\n` → 5 / NBSP-prefixed → Err, QA-D7 `0x1p4` → Err, QA-D8 aliases
`true/true/b/0`, QA-D9 U+001D → `OMX-LEX-001`, QA-D4 oracle argv
surrogate pair reaches `arg(0)` with `string_len` 2 (residual, below).

## Cross-cutting deviation

| ID | Status | Evidence / residual, risk, owner gate |
|---|---|---|
| DEV-NATIVE-STEP (native has no step limit; G3 deviation, `G4.md` item 6) | **DEFERRED** | Interpreter step accounting is aligned (QA-D10 FIXED) but exists only in the Python oracle and Rust MIR interpreter. It is explicitly **not a native security boundary** (`docs/G4-D10.md`, `docs/LANGUAGE.md`, ADR 0003 addendum 3, ADR 0004 correction): native CPU time and output volume are unbounded; only live heap is bounded (1 GiB live-byte budget, `runtime.c:149`). Reason deferred: native fuel/step instrumentation is a codegen+runtime design change, out of scope for the D10 alignment. Risk: anyone treating `--steps` as bounding native execution, or running untrusted native programs expecting termination. Owner gate: **UNTRUSTED** — must be closed (native fuel) or formally accepted as permanent by the founder before any untrusted-code surface or DoS claim; does not by itself block G4 exit. |

## Stabilization arena audit A1–A8 (`G4-STABILIZATION-ARENA.md` §3)

| ID | Status | Evidence / residual, risk, owner gate |
|---|---|---|
| A1 `range` signed-overflow UB | **FIXED** | Unsigned span check native (`runtime.c` `B(range)`: `(uint64_t)y-(uint64_t)x`, trap over 10M); interp i128 span (`interp.rs:415`); oracle Python int (`core.py:812`). Probe-verified in `G4-STABILIZATION.md`. |
| A2 `string_to_int` overflow saturation | **FIXED** | Native `errno==ERANGE` → Err (`runtime.c:1074` region); oracle regex+range (`core.py:851-855`, probed); MIR `parse::<i64>` (`interp.rs:822`). Whitespace tail is QA-D6. |
| A3 `read_file` directory → Ok("") | **FIXED** | Native checks `ferror` (`runtime.c:1144` region) and returns Err; interp/oracle Err on directory. Error-message text is A7. |
| A4 large-float print truncation | **FIXED** | 512 B float buffer native (`runtime.c` `fmt_float` callers, `float_to_string`); probe-verified byte-identical in `G4-STABILIZATION.md`. |
| A5 Unicode trim divergence | **FIXED** | Native `is_unicode_ws` = Rust `char::is_whitespace` set (`runtime.c:1015`); interp `str::trim`. Oracle trim set not re-probed this pass — prior probe evidence in `G4-STABILIZATION.md` only. |
| A6 no total allocation budget | **PARTIAL** | Fixed half: native 1 GiB **live-byte** budget trapping `OMX-RUNTIME-005` (`runtime.c:149,501-570`), checked size arithmetic (`G4-GC-RECOVERY.md`), `map_remove` reindex-in-place, GC reclamation superseding arena retention. Residual: interpreters have **no total allocation budget**; `max_string_bytes` (100k) is enforced only on concat + literals (`interp.rs:1034`, `syntax.rs:363`, `core.py:976`) — `str_join`/`str_split`/`read_file`/`read_line` bypass it in all engines (grep-verified); interp allocation failure is host abort/panic, not a diagnostic. Reason: budget design for interpreters not yet specified. Risk: memory exhaustion by ordinary source in interp/oracle; native bounded-live-heap only. Owner gate: **G4-EXIT** for any long-running/resource-bound claim; otherwise explicit founder acceptance of interp-unbounded. (Older `G4-FINAL-BLOCKERS.md` "FIXED" overstated this; corrected.) |
| A7 IO error fidelity | **PARTIAL** | Fixed half: embedded-NUL path rejection in all engines (`runtime.c:1150`, `interp.rs:894`, `core.py:888`; `file_exists` NUL → false). Residual: hardcoded `"cannot read/write {path}: No such file or directory"` regardless of errno in all three engines (grep-verified); native `file_exists` is `fopen`-based (unreadable ⇒ false, directory ⇒ true) vs interp `Path::exists` / oracle `os.path.exists` (unreadable ⇒ true) — observable divergence; native 512 B message truncation; `write_file` non-atomic everywhere. Reason: errno propagation + atomic write not implemented. Risk: wrong diagnostics, `file_exists` divergence on ordinary IO, truncated-file corruption on partial write. Owner gate: **G4-EXIT** for error-fidelity/`file_exists` parity; atomic write **DEFERRED to G5** (documented, no atomicity claim may be made). |
| A8 hash DoS (unseeded FNV) | **PARTIAL** | Fixed half: native per-process seed (`runtime.c:853` `map_seed`, seeded FNV-1a at `:863`), insertion-order iteration makes seeding semantically unobservable; MIR std HashMap (SipHash), oracle dict. Residual: seed is derived from ASLR addresses (`&seed`, `gc_head`), **not a CSPRNG** (`getrandom`/`rand_s`); entropy quality platform-dependent and unmeasured; no adversarial collision stress test exists. Reason: CSPRNG seeding + stress evidence not done. Risk: adversarial keys may still force O(n²) probing if seed is guessable/low-entropy. Owner gate: **UNTRUSTED** (before attacker-controlled keys / server use); no DoS-resistance claim before then. (Older "FIXED seeded hash" overstated; corrected.) |

## Malformed-MIR barrier B1–B7 (`G4-STABILIZATION-ARENA.md` §5)

| ID | Status | Evidence / residual, risk, owner gate |
|---|---|---|
| B1 IR type-parameter truncation | **FIXED** | Deserializer rejects `param > u16::MAX` on Array/Record/Enum tags and non-zero param on scalar tags (`ir_serde.rs:293-299`). Residual test gap: no dedicated regression test located by grep this pass (prior 16k-mutation IR fuzz, `G4-QA-EVIDENCE.md`). Owner gate: add named regression test before **G4-EXIT**; code fix itself is in. |
| B2 fixed-array invariant | **PARTIAL** | Fixed half: verifier rejects zero-length arrays (`verify.rs:96`). Residual: verifier still allows Array↔List dest mismatches both directions (`verify.rs:523-526`) and Array-as-List builtin arguments generally (not narrowed to index/len reads), so verified MIR can `push` onto `Array<T,N>` or alias it as a list and mutate; length-vs-list-backing is runtime-only. Reason: verifier narrowing decision not taken. Risk: `Array<T,N>` contract in `LANGUAGE.md`/`G4.md` is not enforced for hand-built/deserialized MIR (source path is consistent native vs interp, both list-backed). Owner gate: **G4-EXIT** — narrow verifier or formally amend the Array contract; do not silently keep both. |
| B3 heap constants in MIR | **FIXED** | Verifier rejects non-scalar `Const` (`verify.rs:363-374`, "heap constant in MIR"), matching deserializer. Residual test gap as B1: no dedicated hand-built-MIR negative test located this pass. Owner gate: named test before **G4-EXIT**. |
| B4 unreachable blocks | **PARTIAL** | Fixed half: terminator targets, branch-condition type and return type validated in **all** blocks (`verify.rs:154-180`). Residual: `check_use` still skips dominance/definedness in unreachable blocks (`verify.rs:335-338`); whether codegen emits such blocks and can `use_var` an undefined local is NOT_VERIFIED this pass. Reason: verifier-strict + codegen-defensive change not completed. Risk: malformed MIR reaching codegen panic/CLIF error instead of a clean verifier rejection. Owner gate: **G4-EXIT**. (Older "FIXED" overstated; corrected.) |
| B5 non-transitive effects | **FIXED** | HIR transitive fixpoint (`hir.rs` EFF-01) and MIR verifier requires caller summary ⊇ every callee effect, not just `output` (`verify.rs:458-468`); direct builtin effects checked. Assurance over deserialized MIR therefore cannot understate via calls, assuming each function's own summary is verified (it is, per-function). |
| B6 panic / silent-no-op on malformed MIR | **PARTIAL** | Fixed half: verifier hardened (B1/B3/B4-half/B5), several interp paths trap `OMX-RUNTIME-003` (unknown function, uninitialized local, unary/branch/binary type errors), prior fuzz: 16k IR mutations + 3k verifier mutations, 0 panics (`G4-QA-EVIDENCE.md`). Residual: interp still silently no-ops/defaults type-mismatched builtins (push/len/contains/map ops on wrong type → Unit/0/false/None; `uint_to_float` non-UInt → 0.0 — grep-verified), `block.term.unwrap()` (`interp.rs:147`) and unchecked `a[0]`/`a[1]` builtin indexing remain. Reason: exhaustive panic-proofing deferred in `G4-CONTRACTS.md` §7. Risk: verifier regression is masked by interp divergence instead of trapping; panic (not diagnostic) on malformed MIR. Owner gate: silent-no-op half **G4-EXIT**; exhaustive panic-proofing **DEFERRED to G5** conditional on IR byte-flip fuzz running in CI with no-panic assertion — if untrusted IR becomes a supported surface, gate becomes **UNTRUSTED**. |
| B7 codegen portability / temp-path security | **PARTIAL** | Fixed half: build dir unpredictable + exclusive `create_dir` (`lib.rs:939-946`), runtime cache under per-user `~/.cache/omnix-runtime-v1` when `HOME` is set. Residual: cache falls back to predictable shared-temp `omnix-runtime-cache-v1` when `HOME` unset (`lib.rs:979`), `create_dir_all` with no ownership/0700 check, and a pre-existing `runtime-{hash}.o` is linked **without integrity verification** (pre-planted object ⇒ code in user binary); string-literal length little-endian (`lib.rs:101`, wrong on big-endian); heap pointers as i64 across builtin ABI (32-bit targets unsupported, not explicitly rejected); `max_string_bytes as i64` unchecked (`lib.rs:442`; `Limits::validate` checks positivity only). Reason: cache authentication + target gating not implemented. Risk: local cache-poisoning code execution in shared-temp/no-HOME environments; silent miscompilation on BE/32-bit if claimed. Owner gate: cache/temp half **G4-EXIT** (or **RELEASE** at latest); endian/32-bit **DEFERRED** until such targets are claimed, with Tier-1 = 64-bit LE stated and unsupported targets rejected explicitly. (Older "FIXED secure cache/temp" overstated; corrected.) |

## QA defects QA-D1–QA-D10 (`G4-QA-EVIDENCE.md`)

| ID | Status | Evidence / residual, risk, owner gate |
|---|---|---|
| QA-D1 native build broken (`program.o` never written) | **FIXED** | Fixed during QA; cargo 38/38 twice + native differential 425/425 at the time (`G4-QA-EVIDENCE.md`). Keep g3 native tests in CI (exact-SHA CI still outstanding, below). |
| QA-D2 index assignment missing in Rust frontend | **FIXED** | `IndexAssign` in parser (`syntax.rs:661,1435`), HIR (`hir.rs:340,435`), oracle (`core.py:358,529`); oracle probe this pass: `xs[0]=9` → `[9, 2]`. Documented limit: Int/String lists only. |
| QA-D3 for-in mutation semantics | **FIXED** | Snapshot semantics specified (`LANGUAGE.md`) and implemented all engines: MIR lowering emits `snapshot_*` (`mir.rs:806-812`), interp `interp.rs:420-441`, oracle `core.py:873`; regression test `for_in_snapshot_semantics_qa_d3` (`crates/omnix-compiler/tests/g4.rs:81`); oracle probe this pass `15`/`0`. |
| QA-D4 invalid UTF-8 at input boundaries | **PARTIAL** | Fixed half: native `arg`/`env`/`read_line` validate UTF-8 → `None` (`runtime.c` `utf8_valid` callers, strict validator rejecting overlong/surrogate/>U+10FFFF); MIR `arg`/`env`/`read_line` → `None` (`interp.rs:876-890`), CLI `args_os` + `OMX-CLI-001`, no panic (`crates/omnix-cli/src/main.rs:19-34`); oracle `env`/`read_line`/`read_file` → `None`/Err (`core.py:881-895`). Residual (probed this pass): oracle program argv — Python surrogateescape strings reach `arg(0)` (`string_len` 2 for a 2-byte invalid sequence) instead of `None`, and printing such a value is untested. Reason: oracle CLI does not sanitize `prog_args`. Risk: oracle/native/MIR divergence on invalid-UTF-8 argv; invalid String invariant in oracle. Owner gate: **G4-EXIT**. (Older "FIXED … all engines" overstated; corrected.) |
| QA-D5 oracle conversions accept Python-isms | **FIXED** | Strict regex + Int-range check (`core.py:851-860`); probed this pass: `1_000`, `9223372036854775808`, hex float all Err. |
| QA-D6 conversion whitespace handling | **PARTIAL** | Fixed half: native and oracle strip exactly space/tab/LF/CR (`runtime.c` conversion guards; `core.py:852,857`); probed: blank → Err, `5\n` → 5. Residual: MIR uses `trim()` (full Unicode whitespace, `interp.rs:822,829`), so e.g. NBSP-prefixed input is accepted by MIR and rejected by oracle/native (oracle probed Err; MIR by code reading, not re-run this pass). Reason: MIR strip set not aligned. Risk: observable conversion divergence on Unicode-whitespace input. Owner gate: **G4-EXIT**. (Older "FIXED strip set aligned" overstated; corrected.) |
| QA-D7 native hex-float acceptance | **FIXED** | Native rejects `0x` prefix in `string_to_float` guard (`runtime.c` conversion section); oracle regex rejects (probed); MIR `parse::<f64>` rejects hex. |
| QA-D8 generic alias tables diverge | **FIXED** | `map_remove`/`map_contains`/`map_len`/`contains` aliases in oracle (`core.py:96-116` ALIASES) and Rust (`builtins.rs:296-316`); regression test `map_aliases_qa_d8` (`g4.rs:110`); oracle probe this pass `true/true/b/0`. |
| QA-D9 oracle lexer whitespace / diagnostic precedence | **PARTIAL** | Fixed half: oracle explicit ASCII whitespace set `[ \t\n\r\f\v]` (`core.py:27` PATTERN); probed: U+001D → `OMX-LEX-001`. Residual: diagnostic-code precedence (control char in string + earlier parse error: Rust `OMX-LEX-002` vs oracle `OMX-COMP-001`) not re-verified this pass; Rust lexer tests bytes via `c.is_whitespace()` on `byte as char` (`syntax.rs:328`), whose non-ASCII behaviour is by code reading only. Reason: precedence alignment not done/verified. Risk: diagnostic-code divergence on malformed source (no semantic divergence known). Owner gate: **G4-EXIT** if diagnostic parity is claimed; otherwise founder-accepted documented divergence. |
| QA-D10 step-limit counting divergence | **FIXED** | Aligned step unit (call entry / while test / for test) in oracle + MIR, identical stdout-before-`OMX-LIMIT-007` for every budget; founder conditional approval 29 Dec 2026 (`docs/G4-D10.md`). Evidence: `tests/test_g4_d10.py` (26 cases) re-run this pass, 2 tests OK; `crates/omnix-compiler/tests/g4_d10.rs` same table; cross-engine sweeps recorded in `G4-D10.md`. Residuals are separate rows: DEV-NATIVE-STEP (native unbounded) and the stale `scripts/differential.py` docstring exclusion (owner gate: next code-touching candidate). |

## Stabilization arena — remaining sections

| Item (source) | Status | Evidence / residual, risk, owner gate |
|---|---|---|
| §2 accumulation multipliers (registry, growth buffers, Option-per-read, `map_remove` reindex, concat retention, `range` materialization, read doubling, `str_to_c` temporaries, split O(n²)) | **PARTIAL** | Largely superseded by GC: reclamation + free lists + slab chunks + 1 GiB live budget (`G4-GC-RECOVERY.md`, ADR 0003 addendum 2/3); `map_remove` reindexes in place; empty-concat identity. Residual by code reading: `range` still materializes up to 10M-element list per call in all engines; read paths still double buffers; split-on-empty-separator cost not re-measured; interp accumulates all output and clones strings per use. Reason: lazy range / interp streaming not implemented. Risk: transient memory/time spikes on ordinary programs, bounded native live heap but not interp. Owner gate: **G5** for lazy range/streaming; no claim that §2 numbers still apply — they are historical arena measurements. |
| §4 Unicode: grapheme/combining/ZWJ splitting; demo prints without asserting | **DEFERRED** | Codepoint contract documented (`LANGUAGE.md`); grapheme ops out of G4 scope. Risk: user-visible splitting of clusters, demo would not catch byte/codepoint regression. Owner gate: **G5** (grapheme API); add asserting unicode differential case before **G4-EXIT** if unicode correctness is claimed beyond codepoints. |
| §4 native UTF-8 validation incomplete (overlong/surrogate/>U+10FFFF, `read_line`/`arg`/`env` unvalidated, CR stripping) | **FIXED** (validation) / **PARTIAL** (CR) | Strict `utf8_valid` in native read/arg/env paths (see QA-D4). Residual: `read_line` trailing-CR stripping differs by code reading (native strips one CR after LF; interp/oracle strip all trailing CR/LF) — not re-probed this pass. Owner gate: **G4-EXIT** parity case. |
| §4 nested collections / self-referential record / heap-payload Option via malformed MIR | **PARTIAL** | Supported subset is scalar-element lists, String→Int/String maps, scalar payloads (documented). Residual NOT_VERIFIED: verifier does not validate struct/enum declarations (field types, existence, duplicates, cycles); print recursion on a self-referential record, if constructible, is unbounded. Reason: declaration validation not implemented. Risk: stack overflow instead of trap on malformed MIR / admitted cyclic record. Owner gate: **G4-EXIT** for verifier declaration validation or a proof of non-constructibility; nested generics themselves **DEFERRED to G5**. |
| §6 long-running NO-GO (arena) | **PARTIAL** | Superseded in part: bounded-live-data native programs now have bounded heap (GC + live budget; stress evidence in `G4-GC-RECOVERY.md`/`G4-RECOVERY-PERF.md`). Residual: 1-hour checksum-verified stress not reconciled (records conflict: `G4-FINAL-BLOCKERS.md` claims a 3900 s run, `G4-RECOVERY-PERF.md` states >10 min and explicitly not 1 hour — this docs pass did not re-run stress and does not resolve the conflict); interp unbounded (A6); native CPU unbounded (DEV-NATIVE-STEP). Owner gate: **G4-EXIT** — reconcile/produce 1 h evidence before any long-running claim. |
| §7 test matrix (allocation stress, IR fuzz, unicode, IO failure) | **PARTIAL** | Much executed since: QA fuzz/property/sanitizers (`G4-QA-EVIDENCE.md`), GC harness (`tests/gc_runtime_test.c`, 7554 checks × 4 configs recorded in `G4-GC-RECOVERY.md`), D10 table. Residual: matrix items tied to PARTIAL rows above (A6 interp budget, A7 IO strings, A8 collision stress, B2/B4/B6 negative MIR tests, QA-D4 oracle argv, QA-D6 NBSP) have no committed regression cases located this pass. Owner gate: **G4-EXIT** for cases covering claimed fixes. |
| Windows stack overflow (`G4-STABILIZATION.md`) | **FIXED** | Lexer unary-run pre-check, iterative prefix parsing, frame-size reduction, depth guards; regression `deep_nesting_stack_safe` (`crates/omnix-compiler/tests/g2.rs:297`). Exact-SHA Windows CI still outstanding (below). |
| GC recovery defects 1–10 (`G4-GC-RECOVERY.md`) | **FIXED** (Linux-verified) | Interval index, interior/one-past-end roots, fail-closed metadata/stack-bounds handling, capacity accounting, checked arithmetic; harness evidence recorded there. Residual: Windows/macOS code paths implemented/reviewed but **not compiled or run** in that environment. Owner gate: exact-SHA CI incl. macOS/Windows before **G4-EXIT**. |
| Compile-time regression / binary size (`G4-ACCEPTANCE.md` blockers 1–2) | **FIXED** | Runtime-object cache + gc-sections (`G4-PERF-QA.md`: warm build ~35 ms, hello 16,824 B); cache-security residual is B7. Performance score remains 3/5 (string/map vs C/Rust, `G4-RECOVERY-PERF.md`) — not a defect row, no score inflation. |
| Contracts MISSING (`G4-ACCEPTANCE.md`) | **FIXED** (runtime-checked) | `requires`/`ensures`/`assert`/`old`/`result`, typed obligations preserved AST→HIR→MIR, MONITORED assurance (`G4-CONTRACTS.md`, `G4-FINAL-BLOCKERS.md`). Proof/SMT remains **DEFERRED to G6**; no proof claim. |
| Ownership/borrowing substituted by arena/GC (REQUIREMENTS G4 exit) | **DEFERRED** | ADR 0003 hybrid conservative GC; ADR 0004 G5 hybrid **PROPOSED, not accepted**. Reason: founder decision required; D10 conditional approval does not decide this. Risk: REQUIREMENTS.md and implemented G4 silently diverge. Owner gate: **G4-EXIT** founder decision (accept substitution in REQUIREMENTS or keep G4 open); implementation **G5**. |
| Exact-SHA CI 9/9 incl. macOS + `differential_g4` in active workflow | **PARTIAL** (outstanding) | Queued/cancelled is not pass; workflow upload needs founder Chrome (integration lacks Workflows permission). This docs pass ran only `tests.test_g4_d10` locally; no CI result is claimed. Owner gate: **G4-EXIT**. |

## Net position

FIXED: A1–A5, B1, B3, B5, QA-D1, QA-D2, QA-D3, QA-D5, QA-D7, QA-D8,
QA-D10, Windows stack overflow, GC defects 1–10 (Linux), compile-time
regression, contracts (runtime-checked).
PARTIAL: A6, A7, A8, B2, B4, B6, B7, QA-D4, QA-D6, QA-D9, arena
§2/§4/§6/§7 residuals, exact-SHA CI.
DEFERRED: DEV-NATIVE-STEP (UNTRUSTED gate), atomic write (G5),
grapheme ops (G5), ownership implementation (G5, decision at
G4-EXIT), proof engine (G6), BE/32-bit targets (until claimed).

Unconditional G4 exit remains **NO-GO**: exact-SHA CI, PARTIAL rows
at their owner gates, 1 h stress reconciliation, and founder review
are outstanding. QA-D10 is closed; DEV-NATIVE-STEP blocks only
untrusted-code/DoS claims, which must not be made.

## Finalization addendum — 30 Dec 2026 (post-G3-merge candidate)

G3 merged to main (`0e59cac`, founder-authorized exception: macOS
Python 3.12 check cancelled, 8/9 — verification requirement not
waived, still to monitor). PR #4 retargeted to main; branch already
contains G3, no conflict integration needed. This candidate changes
code, so prior exact-SHA CI 9/9 (`3a7b2db`) does **not** carry over;
fresh exact-SHA CI required.

Fixed in this candidate (regressions: `crates/omnix-compiler/tests/g4_defects.rs`,
`tests/test_g4_defects.py`):

- **A6 FIXED (bounded claim)**: interp + oracle cumulative 256 MiB
  allocation budget (`OMX-LIMIT-003` diagnostic, not host abort);
  `max_string_bytes` enforced on every string-producing builtin
  (join/split/read_file/read_line/...) in interp/oracle, and native
  join/read_file (default 100k; configured limit honored by concat).
  Native live heap remains 1 GiB budget. Residual: native configured
  string limit not propagated to join/read; allocation charging is
  approximate in interpreters.
- **A7 FIXED (fidelity/parity)**: real errno text in all engines
  (canonical mapping interp/oracle, `strerror` native), dynamic
  native messages (no 512 B truncation), native `file_exists` via
  `stat`/`_stat` (unreadable/directory = true, parity), write NUL
  rejection interp. Atomic write remains **DEFERRED G5**, no
  atomicity claim.
- **A8 FIXED (seeding)**: CSPRNG seed getrandom/arc4random_buf/
  BCryptGenRandom, ASLR only fallback. Adversarial collision stress
  still not run; no DoS-resistance claim (UNTRUSTED gate).
- **B2 FIXED**: List→Array only via `array_from_list_*_<n>` conversion
  (fresh copy, runtime exact-length trap `OMX-RUNTIME-003`, canonical
  decimal n>0); verifier dest types match exactly (no Copy retyping
  either direction) and Array-as-List arguments only for read-only
  index/len/contains/get/snapshot/str_join via the shared
  `arg_compatible` predicate (HIR + verifier + interp, interp also
  checks backing length); push/index_set/index-assign on Array
  rejected. Record/enum Array fields, for-over-Array and array
  literal call arguments work in interp and native.
- **B4 FIXED**: unreachable-block uses must be param or defined
  earlier in same block.
- **B6 FIXED (silent-no-op)**: interp central builtin arity/type
  validation traps `OMX-RUNTIME-003`; missing terminator/block/local
  guarded, no unwrap/index panics on those paths. Exhaustive
  panic-proofing remains conditional on CI IR fuzz (see row).
- **B7 FIXED (cache/temp)**: no shared-temp cache fallback; cache
  requires absolute non-empty `HOME`/`OMNIX_CACHE_DIR`, unix cache dir
  and files must have mode & 0o077 == 0 and owner uid matching the
  parent directory, digest sidecar verified before reuse, publish via
  temp file inside the cache dir + rename (no copy fallback, cache
  errors fall back to the fresh build-dir object), cache key includes
  target os/arch and cc version. Windows cache is disabled (fresh
  build every time) until an ACL check exists. Native-endian string
  length, 64-bit LE host explicitly required, `max_string_bytes`
  i64-range validated. BE/32-bit remain unsupported by design.
- **QA-D4 FIXED**: oracle argv sanitized, invalid UTF-8 → `None`.
- **QA-D6 FIXED**: MIR conversion trim set = space/tab/LF/CR.
- **QA-D9 FIXED**: Rust lexer explicit ASCII whitespace; oracle
  string validation at lex time (LEX-002 precedence parity).
- Declaration validation: verifier rejects duplicate/empty type
  names, duplicate fields/variants, Unit fields/payloads,
  out-of-range Record/Enum ids, arity caps, self-referential
  declarations.
- `read_line` CR parity: strip one LF then one CR, all engines.

Still open / not claimed: DEV-NATIVE-STEP (native CPU/output
unbounded; **native execution is not safe for untrusted programs**),
performance 3/5, atomic write G5, adversarial hash stress,
exact-SHA CI for this candidate, G3 macOS check monitoring.

## CI disposition 2027-01-02 (founder-approved push)

- `21e2e14` (tree identical to local `fb8d378`): CI run 53292349232
  8/9. Only failure `rust (windows-latest)` at clippy
  `-D warnings`: `clippy::needless_bool` in `trusted_cache_file`,
  because the `#[cfg(unix)]` permission/uid block vanishes on
  non-unix. Reproduced locally with
  `--target x86_64-pc-windows-msvc`.
- `d3a1d8f` fix: `trusted_cache_file` trusts nothing on non-unix
  (cache already disabled on Windows until an ACL check exists);
  unix semantics unchanged. Clippy `-D warnings` clean locally on
  linux, windows-msvc and apple-darwin targets. CI run 53293055036:
  8 success (rust ubuntu/windows/macos, Python 3.11/3.12
  ubuntu/windows, Python 3.12 macos), `test (macos-latest, 3.11)`
  cancelled after 15 min queued with no steps run — runner queue,
  not a test failure. Exact-SHA 9/9 still required; this
  documentation commit re-triggers CI on identical code.
- Fresh continuous 1h checksum stress on the `d3a1d8f` code tree
  started 2027-01-02; results recorded outside the repo so the
  candidate SHA does not move. G4 remains NO-GO pending exact-SHA
  9/9, completed stress, and Astra independent review. No merge.
