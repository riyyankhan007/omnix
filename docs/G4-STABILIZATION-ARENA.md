# G4 stabilization audit — arena memory (28 Dec 2026)

> **Status pointer (29 Dec 2026):** historical evidence snapshot. Current per-defect disposition: `docs/G4-DEFECT-DISPOSITION.md` (QA-D10 fixed by alignment + founder conditional approval; several defects below are now FIXED, others PARTIAL — do not read this file as current status).

Scope: `crates/omnix-codegen/src/runtime.c`, `crates/omnix-codegen/src/lib.rs`,
`crates/omnix-compiler/src/interp.rs`, plus the verifier/builtin/IR-serde
barriers they rely on (`verify.rs`, `builtins.rs`, `ir_serde.rs`,
`syntax.rs` Value/OrderedMap), ADR 0003, `docs/G4.md`, `REPORT.md`,
`scripts/differential_g4.py`, `tests/test_g4.py`, `examples/g4/`.

## Execution status: BLOCKED / NOT_RUN (read this first)

No allocation-stress, fuzz, Unicode, nested-collection or IO-failure test
was executed in this audit. The first shell inspection of this tree
returned a system execution-risk notice instructing not to run, build,
test, import or otherwise process the content, and to ask for explicit
go-ahead first. That overrides the task note that the founder approved
running Omnix code, so this audit is **read-only static analysis only**.
Every defect below is therefore labelled by reachability from code
reading, not by a reproduced run, and the exact test matrix in §7 is
ready to execute unchanged once go-ahead is given. Prior evidence quoted
from `REPORT.md` (23/23 differential, benchmarks) is the candidate's own
claim, not re-verified here. No code was changed; this file is the only
write.

Verdict: **NO-GO for long-running use** (already conceded in ADR 0003),
and **not yet stabilization-clean for short-lived use**: at least five
defects are reachable from ordinary safe source or ordinary IO and make
native disagree with the MIR interpreter / Python oracle or invoke UB
(A1–A5). The arena design itself is sound for its stated G4 contract
(no UAF/double-free in safe code); the problems are accumulation
multipliers, unchecked size arithmetic at the edges, incomplete
UTF-8/IO validation in the C runtime, and verifier gaps that leave the
unchecked C casts as the only barrier for malformed MIR.

## 1. Lifetimes, aliasing, invalid references — what is sound

- Native: every heap block is registered in the arena array
  (`runtime.c: omnix_alloc`) and freed once by `atexit(arena_free_all)`;
  safe code has no free, so no UAF/double-free by construction.
  `omnix_trap` exits 101 after flushing, so atexit reclamation still runs.
- List/Map growth goes through a holder cell (`omnix_cell.impl`), so
  aliases observe the new buffer, never a stale one (`list_grow`,
  `map_put`). The abandoned old buffer stays arena-retained (see §2).
- Reference semantics are consistent native vs interp: interp uses
  `Rc<RefCell<…>>` for lists/maps/records, so assignment aliases and
  mutation is visible through aliases in both. Strings are immutable in
  both, so sharing string pointers (map keys, `map_keys` elements,
  deduped string literals in read-only data, codegen `literal()`) is safe.
- Bounds: list index traps OMX-RUNTIME-004, `get`/`pop`/`remove` return
  Option, in both implementations. Verifier enforces dominance,
  defined-before-use, dest/operand types, builtin signatures
  (`builtins.rs` table + `dynamic_signature`), call arity/types, and
  rejects heap equality (so codegen's pointer-`icmp` fallback for
  `==` is unreachable in verified MIR). IR deserializer is bounded
  (16 MB, count caps, trailing-byte rejection) and re-verifies.

## 2. Accumulation / reclamation — quantified (native arena)

Retention until exit is the documented ADR 0003 limitation. The audit
finding is that several ordinary operations retain far more than the
live data, so "short-lived" programs also blow up:

| Pattern | Retained (payload only, excl. malloc overhead + 8 B/alloc registry) |
|---|---|
| Any allocation | +8 B registry slot; registry capacity doubles (up to 2× live slots) |
| List growth to cap C | abandoned buffers sum to ≈8·C bytes (geometric), i.e. ≈1× live buffer again |
| Each `get`/`pop`/`remove`/`map_get`/`map_put`/`map_remove` | one 24 B `omnix_tagged` Option, never reclaimed: 1M gets ≥24 MB payload + 8 MB registry |
| `map_remove` | **allocates a fresh slot index of `slot_cap·8` B on every remove** (`map_reindex`, same cap, never shrinks) and retains all of them. Removing all entries of a 2,000-entry map (slot_cap 4096) retains ≈64 MB; of a 50,000-entry map (slot_cap 131072, 1 MiB/remove) retains ≈52 GB of allocation churn — the single worst multiplier found |
| `map_put` growth | abandoned slot indexes sum geometrically; abandoned entry arrays likewise |
| String concat loop `s = s + "x"` to the 100,000 B limit | every intermediate retained: Σ1..100000 ≈ 5 GB retained before OMX-LIMIT-003 traps. The limit is per-string, not per-arena; there is no total-arena budget |
| Discarded allocations in a loop (strings, lists, records, Options) | unbounded retention; native has no step limit, so a long-running loop is O(total allocated), not O(live) |
| `range(0, 10_000_000)` | materializes 80 MB list per call, retained per call; `for i in range(…)` pays this even for streaming use |
| `read_file` / `read_line` | doubling buffers abandoned (≈1× final size) + final string copy ⇒ ≈3× file size retained; no size limit (see A6) |
| `str_to_c` temporaries (path/env/parse) | retained per call |
| `str_split(s, "")` | one allocation per codepoint, plus `utf8_offset` rescans from start each time ⇒ O(n²) time |

Interp contrast: `Rc` reclaims unreachable values (except cycles, §4),
Vec growth frees old buffers, but (a) `output: Vec<String>` accumulates
all printed output until the run ends — a print loop is O(total output)
in interp vs streaming native; (b) every local read clones the `Value`,
so string locals are deep-copied per use; (c) `OrderedMap` stores each
key twice (entries + index) and `remove` is O(n) shift + O(n) index
rescan; (d) one builtin step can allocate unboundedly (`range` 10M,
`str_join`, `str_split`, `read_file`) — the step limit is not an
allocation limit, and `max_string_bytes` is enforced only on concat,
not on join/split/slice/read_file/literals in either implementation.

## 3. Reachable defects (safe source / ordinary IO)

- **A1 (UB, native + interp): `range` overflow.** `runtime.c`
  `omnix_b_range`: `y - x > 10000000` with `x = INT64_MIN`,
  `y = INT64_MAX` is signed-overflow UB before the limit check.
  `interp.rs` `"range"` has the same `y - x`: panic in debug,
  wrap-then-huge-collect in release. Reachable with extreme literals.
- **A2 (divergence): `string_to_int` overflow saturates native.**
  `strtoll` result used without `errno` check ⇒ `"99999999999999999999"`
  returns `Ok(INT64_MAX)` native, `Err` in interp (`parse::<i64>`).
  Also native accepts leading whitespace/`+` via `strtoll`/`strtod`
  (incl. hex float) where interp `trim().parse()` differs;
  `string_to_float` underflow (ERANGE) is accepted native.
- **A3 (divergence): `read_file` on a directory.** Native `fopen(dir,"rb")`
  succeeds on Linux, `fread` fails, `ferror` is never checked ⇒ returns
  `Ok("")`. Interp `fs::read` returns `Err`. Same missing-`ferror`
  pattern masks any mid-read IO error as a short successful read.
- **A4 (divergence): large-float printing truncates native.**
  `fmt_float` uses a 64 B buffer with `%.6f`; `print(1e308)` is
  truncated to 63 chars native, full ~309-digit expansion in interp
  (`format_float`). Affects `float_to_string` too.
- **A5 (divergence): Unicode trim.** Native `str_trim` strips only
  space/tab/CR/LF; interp `str::trim` strips Unicode whitespace
  (NBSP, U+2003, …). `string_trim("\u{00A0}x\u{00A0}")` differs.
  Case conversion is ASCII-only in both (documented).
- **A6 (limits): no total allocation budget anywhere.** Per-string
  100,000 B concat limit only; `str_join`/`str_split`/`read_file`/
  `read_line`/string literals (IR allows 1,000,000 B) bypass it in both
  implementations; arena total is unbounded; native has no step limit
  (documented deviation). Allocation failure traps OMX-RUNTIME-005
  native; interp allocation failure is host abort/panic, not a
  diagnostic.
- **A7 (IO error fidelity):** native and interp both hardcode
  `"cannot read/write {path}: No such file or directory"` regardless of
  errno (permission, is-a-directory, ENOSPC all misreported);
  `file_exists` native is `fopen` success ⇒ unreadable-but-existing
  file reports `false`, directory reports `true`; interp
  `Path::exists` reports unreadable `true`. Native error messages
  truncate path/input at 512/256 B (`snprintf`), interp does not.
  Embedded NUL (valid in a file read by `read_file`) truncates native
  paths/env names/parse input at the NUL (`str_to_c` + C string APIs);
  interp treats the full string (parse fails, path lookup fails).
  Partial `write_file` leaves a truncated file; no atomicity in either.
- **A8 (hash DoS):** native map hash is unseeded FNV-1a with
  power-of-two masking; adversarial keys can force O(n²) probing.
  Interp uses std `HashMap` (seeded) for its index. Deterministic
  worst case is a native-only exposure if keys are attacker-controlled.

## 4. Unicode / nested collections / cycles

- Strings are codepoint-indexed (`str_len`/`str_get`/`str_slice`) in
  both; grapheme clusters, combining marks and ZWJ sequences split —
  documented codepoint contract, but `unicode_processor.omx` prints
  lengths without asserting them, so the demo would not catch a
  byte/codepoint regression.
- Native UTF-8 validation is incomplete: `read_file`'s validator
  accepts overlong encodings, UTF-16 surrogates (U+D800–DFFF),
  codepoints above U+10FFFF and lead bytes F5–F7 (continuation-byte
  shape only). Interp `String::from_utf8` rejects all of these.
  `read_line`, `arg` and `env` have **no** UTF-8 validation native
  (invalid bytes enter a String; `utf8_count`/`utf8_offset` then guess
  by lead byte), while interp traps OMX-IO-001 on invalid stdin,
  returns `None` for non-Unicode env, and host args are `String`.
  `read_line` also differs on `"a\r\r\n"`: interp strips all trailing
  CR/LF, native strips one LF then one CR.
- Nested collections are intentionally absent (scalar-element lists,
  String→Int/String maps, scalar Option/Result payloads; demos use
  parallel columns). But the MIR type system itself permits
  `Record` fields of any `Ty` (`dynamic_signature` accepts any field
  type; verifier never validates struct/enum declarations: field
  types, `Record(999)` existence, duplicate names, cycles).
  NOT_VERIFIED whether HIR admits a self-referential record from
  source; if admitted (source or malformed MIR), `r.next = r` makes
  native and interp `print` recurse unboundedly (stack overflow, not a
  trap), interp leaks the `Rc` cycle, and native retains it in the
  arena (no worse than baseline). Enum/Option payload kinds are
  trusted from a kind code: codegen `suffix_kind` defaults unknown
  payloads to String, so a heap-payload Option in malformed MIR would
  print a record/list pointer as a string natively.

## 5. Malformed-MIR / invalid-reference barrier gaps

The C runtime casts every `uint64_t` to a pointer unchecked
(`L()`/`M()` macros, `omnix_record_get/set` index, tagged/enum
payload); safety rests entirely on the verifier + codegen. Gaps found
by reading, each needing a fuzz case in §7:

- **B1: IR type-parameter truncation.** `ir_serde::ty` accepts
  `param ≤ 100_000` then casts `as u16`: `Record(65537)` deserializes
  as `Record(1)`, `ArrayInt(65536)` as `ArrayInt(0)` — silent type
  aliasing in untrusted IR. Non-zero params on scalar tags are ignored.
- **B2: fixed-array invariant unenforced.** Verifier explicitly allows
  Array↔List dest/arg mismatches, so verified MIR can `push` onto an
  `Array<Int,3>` (growing it past N) or copy an array into a
  `ListInt` local and mutate through the alias. Consistent native vs
  interp (both list-backed), but violates the `Array<T,N>` contract.
- **B3: heap constants.** In-memory MIR `Const(List/Record/…)` passes
  the verifier (dest type matches); interp clones the same `Rc` on
  every execution (mutation persists across loop iterations/calls),
  codegen rejects with "heap constant in MIR". Deserializer rejects
  heap const tags, so this needs in-memory construction, but the
  verifier is the claimed barrier and does not reject it.
- **B4: unreachable blocks.** `check_use` skips dominance in
  unreachable blocks; codegen still emits them and calls `use_var` on
  possibly-undefined variables (CLIF verifier error or panic path
  NOT_VERIFIED); interp never executes them.
- **B5: effects are not transitive** (except output): a function
  calling a filesystem-effect callee need not declare `filesystem`,
  so the assurance artifact can understate effects. Direct builtin
  effects are checked.
- **B6: codegen/interp panic surface on malformed MIR** if the
  verifier is bypassed or regresses: `bits[0]`/`arg_tys[1]` indexing,
  `record_make` zip silently zero-filling missing fields (null
  string/list field ⇒ later null deref native), `enum_make` with no
  arg, interp `a[0]` arity indexing, `blocks[bi]`/`locals[id]`/
  `term.unwrap()`. Interp also silently no-ops type-mismatched
  builtins (push on wrong type = Unit, len = 0, map ops = None/false)
  where native would dereference garbage — divergence that masks
  verifier bugs instead of trapping OMX-RUNTIME-003.
- **B7: codegen portability assumptions:** string-literal length is
  emitted little-endian (`to_le_bytes`) — wrong on big-endian targets;
  heap pointers cross the builtin ABI as i64 — 32-bit targets would
  fail CLIF verification or truncate; `max_string_bytes as i64`
  overflow would make the concat limit negative, which runtime treats
  as "no limit". `build_executable` uses a predictable temp dir
  (`omnix-build-{pid}-{counter}`) with `create_dir_all`, so a
  pre-planted symlink in shared `/tmp` redirects object/runtime
  writes, and cleanup `remove_dir_all`s that path.

## 6. Long-running assessment

Disqualifying today, as ADR 0003 states, with the multipliers in §2
making it worse than "retains live data": Option-returning reads,
map removes, concat building and discarded temporaries all grow
retention superlinearly in operations, there is no arena budget,
scoped arena, or reclamation of any kind native, and no native step
limit to bound a runaway loop. Interp is better (Rc reclamation,
step limit) but accumulates output and clones strings per use.
G5 ownership/scoped-arena work remains the blocker; interim
mitigations that do not change semantics: reuse slot index on
`map_remove` (reindex in place), add a total-arena byte budget with
OMX-RUNTIME-005/OMX-LIMIT trap, enforce `max_string_bytes` on
join/read_file/read_line, materialize `range` lazily or cap lower.

## 7. Test matrix — ready to run, NOT_RUN

Execute only after explicit go-ahead to run code in this tree.
Existing harnesses: `scripts/differential_g4.py` (10 demos + 13 cases,
oracle=MIR=native), `tests/test_g4.py` (6 tests), fuzz corpus in
`tests/fuzz_corpus/` (23 files, pre-G4 shapes). None of the cases
below exist in those harnesses yet (checked by reading); each should
be added as a differential case (stdout + trap code + exit code)
plus, for stress cases, peak-RSS measurement of the native binary.

Allocation stress / accumulation:
1. Loop 1M × `get_int` on a 1-element list, discard result; record
   native peak RSS (expect ≥32 MB from tagged+registry alone).
2. Build 50k-entry map, remove all keys one by one; native peak RSS
   (expect GB-scale retention from per-remove slot reindex, §2).
   Repeat at 2k entries (expect ≈64 MB retained).
3. `s = s + "x"` loop to the 100k limit; native peak RSS + trap code
   (expect ≈5 GB retained before OMX-LIMIT-003 — run with an RSS cap).
4. Loop discarding 100k-char strings / 10k-element lists / records;
   RSS growth per iteration native vs interp.
5. `for i in range(0,10_000_000)` repeated 10×; RSS per iteration.
6. `read_file` on a 100 MB file; RSS vs file size native vs interp.
7. Long-running: 10M-iteration loop allocating one small string per
   iteration, native (no step limit) vs interp (step trap); confirm
   native RSS grows linearly and never plateaus.

Malformed / fuzz:
8. IR round-trip with `Record(65537)`, `ArrayInt(65536)`, scalar tag
   with non-zero param (B1) — expect rejection, currently aliasing.
9. Verified-MIR `push` on `Array<Int,3>` and array→list copy alias
   mutation (B2); heap `Const` list mutated across two calls (B3);
   unreachable block using an undefined local, native build (B4);
   caller omitting transitive `filesystem` effect, assurance output (B5).
10. Byte-flip/truncation fuzz of serialized IR (existing corpus has
    no G4 IR cases): deserializer must reject or verifier must reject;
    no panic, no native crash. Source fuzz: extreme `range` literals
    (A1), `string_to_int` overflow/whitespace/hex-float inputs (A2).

Unicode:
11. `string_trim` with NBSP/U+2003 (A5); split on empty separator over
    combining/ZWJ/emoji sequences; slice/get at codepoint boundaries
    for Devanagari + astral emoji; ASCII-only case conversion on
    `ß`/`İ` (documented, assert identical both sides).
12. `read_file`/`read_line`/`env`/`arg` with overlong, surrogate,
    >U+10FFFF, F5-lead and truncated UTF-8 bytes (§4) — native vs
    interp accept/reject and resulting `string_len`.

Nested collections / aliasing:
13. Parallel-column demos already cover the supported shape; add:
    record containing list/map mutated through two aliases; map value
    overwritten then read through pre-existing alias; `map_keys`
    snapshot then map mutation; list alias growth across capacity
    boundaries (8→16→…→1M) checking alias sees all elements;
    self-referential record if HIR admits it (print recursion, §4).

IO failure:
14. `read_file` on directory (A3), unreadable file, FIFO, `/dev/null`,
    file with embedded NUL, path with embedded NUL, >512-char path.
15. `write_file`/`append_file` to `/dev/full`, unwritable directory,
    existing directory path; `file_exists` on unreadable file,
    directory, broken symlink (A7). Compare exact Err strings.
16. `read_line` at EOF without newline, `"a\r\r\n"`, invalid UTF-8
    stdin, 10 MB single line (doubling-buffer retention).

## 8. Summary for the founder decision

- Arena contract (no UAF/double-free, alias-correct growth) holds by
  construction in safe code; that part is stabilization-sound.
- Fix before any "stabilized" claim: A1 (UB), A2–A5 (native/interp
  divergence on ordinary inputs), B1 (IR type aliasing), and the
  `map_remove` reindex multiplier. Add an arena budget or explicitly
  keep the long-running NO-GO.
- All dynamic evidence is still outstanding: §7 was not run due to
  the execution-risk notice described at the top. On go-ahead, run
  §7 via `scripts/differential_g4.py` extended with these cases and
  record exact RSS/trap results in this file.
