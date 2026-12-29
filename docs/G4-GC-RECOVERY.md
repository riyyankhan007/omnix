# G4 GC recovery — conservative collector P0 fix (29 Dec 2026)

Status: implemented in `crates/omnix-codegen/src/runtime.c`, with a
deterministic forced-GC harness in `tests/gc_runtime_test.c` (runner:
`tests/run_gc_runtime_tests.sh`). This document supersedes the ADR 0003
addendum-2 line "interior pointers are not roots": interior pointers
and one-past-the-end addresses are roots now. No workflow files were
touched, nothing was pushed, and the collector is not disabled or
bypassed anywhere.

## Audit defects fixed

| # | Defect (pre-fix) | Consequence |
|---|---|---|
| 1 | `gc_table_build` hashed only each block's base address; `gc_mark_ptr` probed the hash of the candidate word | An interior pointer almost never probed the slot holding its block: interior roots recognised at only 0/31 sampled offsets. A block referenced only by an interior pointer could be swept while live (premature free). |
| 2 | `gc_mark_ptr` rejected any word with `v & 7` | Unaligned interior pointers (e.g. `base+1`) could never mark. |
| 3 | Range check was `v < lo + size` with no one-past-the-end case | A sole one-past-the-end reference did not retain its block. |
| 4 | Metadata `calloc` failure left `gc_table == NULL`, marking found nothing, and sweep still ran | Every reachable block was swept on metadata allocation failure. |
| 5 | Worklist `realloc` failure dropped pushes (`if (gc_work) gc_work[...]`) and also lost the old buffer pointer | Transitive marking silently incomplete; reachable blocks swept. |
| 6 | Live-byte accounting added the *requested* size on allocation but sweep recomputed the sum of block *capacities* | Reusing a larger free block undercounted live bytes until the next sweep; budget checks used the wrong number. |
| 7 | Allocation sizes computed with unchecked multiplication/addition/doubling at call sites (`cap * sizeof`, `2 * n * sizeof`, `cap *= 2`, string totals, …) | Overflow could wrap to a small allocation that later code writes past. |
| 8 | Stack scan bounds unaligned; Windows bounds from `VirtualQuery` region (not the thread stack limits); guessed `probe + 1 MiB` fallback when bounds were unknown | Scanning could read outside the stack or sweep with incomplete roots. |
| 9 | Found during the fix: the whole `jmp_buf` was scanned, including the tail `setjmp` never writes | Stale stack copies in the uninitialized tail retained blocks (precision bug; reproduced in the harness at `-O3`). |
| 10 | Found during the fix: stack scan ran to the stack top, through argv/env/auxv above `main`; and under ASan use-after-return detection, locals live on a fake stack outside the real stack | Coincidental retention from above-`main` words; fake-stack locals are not scannable as roots at all. |

## Design

### Sorted interval index, one metadata allocation

Each collection with a non-empty registry makes **exactly one**
metadata allocation: `2 * count` block pointers, carved into

- a sorted interval index — registered blocks sorted by data address
  (`lo = block + 1`, `hi = lo + size`), and
- a mark worklist with capacity `count`.

An empty registry collects with zero allocations. After that single
allocation, marking and sweeping allocate **nothing** (sorting is
`qsort`, scanning is `memcpy` word loads, sweep only relinks/frees).
Each block is pushed onto the worklist at most once, on the
unmarked→marked transition, so capacity `count` can never overflow
and no push can be dropped. A defensive overflow flag aborts the
collection without sweeping if that invariant were ever broken.

### Marking

`gc_mark_ptr(v)`:

1. Min/max prefilter: return unless `gc_min_lo <= v <= gc_max_hi`
   (`v == gc_max_hi` is one-past-the-end of the last block and marks
   it). Intervals are disjoint and sorted, so `hi` is monotonic and
   the last block's `hi` is the maximum.
2. Binary search for the rightmost interval with `lo <= v`.
3. Range-check that interval: `v < hi` marks it (base or interior at
   **any byte offset** — there is no alignment rejection); `v == hi`
   marks it (one-past-the-end).
4. Neighbours: if the previous interval ends exactly at `v`, mark it
   too, so a word that is simultaneously one-past-the-end of one
   block and the start of the next marks **both**.

Roots scanned: callee-saved registers via `setjmp` (buffer zeroed
first, see defect 9), the main-thread stack, and every word of every
marked heap block (transitively, via the worklist).

### Fail-closed collection, backoff, budget trap

`gc_collect()` returns 1 on a completed collection and 0 on abort.
It aborts — **before clearing any mark, sweeping nothing, and leaving
live-byte accounting untouched** — when:

- the single metadata allocation fails (including size-overflow of
  the metadata size itself),
- stack bounds cannot be established or are inconsistent with the
  current stack pointer,
- the current frame is not inside the known stack bounds (ASan fake
  stack / foreign thread: roots not reliably scannable), or
- marking overflowed (defensive; unreachable by construction).

Aborts back off: the allocation counter resets and the collection
threshold doubles (32 MiB floor, 512 MiB cap), so a failing allocator
is not retried on every allocation. The threshold is otherwise
`max(32 MiB, 2 × live bytes)`, capped at 512 MiB.

Budget: the 1 GiB live-byte budget is checked against the actual
capacity that will be registered (a reused free block may be larger
than the request). If an allocation still exceeds the budget after a
collection attempt — including an aborted one — it traps
`OMX-RUNTIME-005` rather than sweeping blind. The same applies to the
`malloc`-failure path: collect, retry reuse/`malloc` once, then trap.

### Stack bounds, alignment, ASan

- Linux: bounds cached at `omnix_init_args` via
  `pthread_getattr_np`/`pthread_attr_getstack` (querying per
  collection could allocate, and collection must not).
- macOS: `pthread_get_stackaddr_np`/`pthread_get_stacksize_np`,
  re-queried per collection.
- Windows: `GetCurrentThreadStackLimits` (Windows 8+,
  `_WIN32_WINNT 0x0602`), re-queried per collection; replaces the old
  `VirtualQuery` region guess. MSVC stack pointer via
  `_AddressOfReturnAddress`; GCC/Clang x86-64/AArch64 read SP
  directly (the address of a local is not the real SP under ASan's
  fake stack).
- No guessed fallback: unknown bounds abort the collection
  fail-closed (and the budget eventually traps).
- Scan bounds are word-aligned: low bound aligned up, high bound and
  SP aligned down; heap-block scans use the block size (multiple of
  16) aligned down to a word.
- The scan high bound is capped at `argv` when `argv` lies inside
  the stack (Linux/macOS): every root frame is below `argv`, and the
  argv/env/auxv words above `main` no longer retain blocks by
  coincidence. On Windows `argv` is CRT-heap allocated, fails the
  in-stack check, and no cap applies.
- ASan: the scanned stack range and the `setjmp` buffer are passed
  to `__asan_unpoison_memory_region` before scanning, so the root
  scan does not fault on poisoned redzones/dead slots. This
  deliberately leaves the scanned range unpoisoned afterwards.
  With `detect_stack_use_after_return=1` locals live on the ASan
  fake stack and cannot be scanned; `gc_collect` detects the frame
  outside the real stack bounds and aborts fail-closed. ASan builds
  that need reclamation must run with
  `detect_stack_use_after_return=0` (the test runner does).

### Single-thread / no-heap-globals contract

The runtime is single-threaded. Roots are the main thread's
registers/stack plus the heap graph reachable from them. No global
holds a heap pointer (`g_argv` points at the C `argv`; the map seed
is an integer). Adding threads or heap-pointer globals requires
registering them as roots first, or their blocks may be reclaimed.
The stack is assumed to grow down (x86-64 and AArch64 on
Linux/macOS/Windows). Conservative roots may retain a block whose
address bit-pattern remains in a register, stack slot, or data word:
retention, never premature free.

### Live-byte accounting invariant

`gc_live` is at all times the sum of registered block **capacities**:
allocation adds the capacity of the block actually registered
(including a reused larger free block), sweep recomputes the same
sum over marked blocks, and an aborted collection changes neither.
`gc_free_bytes` is likewise the sum of free-list block capacities,
capped at 32 MiB. The harness asserts both invariants after every
forced collection.

### Checked size arithmetic

Every allocation size derived from a count, length, or doubling goes
through checked helpers (`omnix_checked_bytes`,
`omnix_checked_add_u64`, `omnix_checked_mul_u64`,
`omnix_checked_double_u64`, plus checked `size_t` add/mul for GC
metadata) and traps `OMX-RUNTIME-005` on overflow instead of
wrapping. Covered: string creation/concat/join totals (concat/join
overflow traps `OMX-LIMIT-003`), list capacity and growth doubling,
map slot index/entry array and load-factor arithmetic, record field
arrays, C-string conversion buffers, and `read_line`/`read_file`
capacity doubling. `omnix_alloc` itself checks the rounding/header
headroom before rounding.

## Tests

`tests/gc_runtime_test.c` `#include`s `runtime.c` (with
`OMNIX_GC_TEST_HOOKS`, never defined in production) so it can force
collections deterministically, inject a metadata-allocation failure,
count metadata allocations, and inspect the registry/free
lists/accounting. Sole-reference discipline: helpers keep the target
base inside their own frame and hand the caller only a heap holder
whose single word is the interior/one-past-the-end value, plus a
bitwise-complemented base for registry checks; stack scrubbing
(varied pads + `alloca` memset + deep zeroed frames) overwrites dead
helper frames, and clearing the holder word must then reclaim the
target — proving the holder word was the retaining reference.
Conservative retention via a stale copy may delay reclaim by one
collection; the harness retries with deeper hygiene (max 8) before
asserting.

Coverage:

- Direct interval index: fabricated adjacent intervals — neighbour
  boundary marks both blocks, unaligned interior, last byte,
  one-past-the-end at `max_hi`, past-the-end/before-first/0/
  `max_hi+1`/`min_lo-1` mark nothing; single metadata allocation.
- Interior sole-reference offsets **0–255** (512-byte block) plus
  one-past-the-end sole-reference (512/512, 16/16, 4096/4096) and
  last-byte cases (31/32, 255/256, 4095/4096): survive forced GC
  with pattern intact, reclaimed after clearing the sole reference.
- Negative control: unreferenced block reclaimed.
- Metadata failure injection: aborted collection sweeps **zero**
  blocks (registry count, live bytes, free bytes, collection counter
  unchanged; garbage still registered), backoff state asserted
  (`gc_since == 0`, threshold doubled, fail streak 1), a following
  small allocation does not retry the metadata allocation, the next
  forced collection succeeds and reclaims; also injected on the
  threshold path inside `omnix_alloc` (allocation succeeds under
  budget, nothing swept).
- Live-byte accounting: 8192-byte block swept to free list, reused
  for a 4096-byte request, live bytes account the 8192 capacity.
- Operations with forced GC between steps, contents verified after
  each: string slicing (incl. UTF-8) and concat; list growth to 100
  string elems (referenced only by the list), pop, remove, snapshot;
  int list growth to 1000 + sort; map growth to 100 entries
  (keys/values referenced only by the map), put insert/overwrite,
  get, remove, keys; split (incl. empty separator) and join; 2000 ×
  4 KiB garbage churn with the live set intact and live bytes back
  at/below baseline.
- Trap children (fork, POSIX): metadata failure + over budget traps
  101; record/list/string/alloc size overflow traps 101.
- Invariants after every collection: `gc_live` == sum of registered
  capacities, `gc_free_bytes` == sum of free capacities ≤ cap, no
  index/worklist state leaked between collections, threshold in
  range; exactly one metadata allocation per non-empty collection,
  zero for an empty registry.

### Raw results (29 Dec 2026, this machine: Linux x86-64, gcc 13.3)

```
$ sh tests/run_gc_runtime_tests.sh
== cc -O0
gc_runtime_test: 7554 checks passed, 851 collections, 2 aborted, 847 metadata allocs, live=0 free=8229296 registered=0
== cc -O2
gc_runtime_test: 7554 checks passed, 851 collections, 2 aborted, 846 metadata allocs, live=9984 free=8227232 registered=304
== cc -O3
gc_runtime_test: 7554 checks passed, 851 collections, 2 aborted, 847 metadata allocs, live=10000 free=8227216 registered=305
== cc -O1 -fsanitize=address,undefined
gc_runtime_test: 7554 checks passed, 851 collections, 2 aborted, 846 metadata allocs, live=9984 free=8223136 registered=304
gc runtime tests: all configurations passed
```

ASan run uses `detect_leaks=1:detect_stack_use_after_return=0`,
UBSan `halt_on_error=1` with `-fno-sanitize-recover=all`; no
sanitizer reports, no leaks. Clang also passes `-O0/-O2/-O3`
(7554 checks each); clang ASan could not run here — the environment
lacks `libclang_rt.asan` (link error, not a test failure).

```
$ cargo test            # 43 passed, 0 failed
                        # (g3: 3, g2: 19, g2_assurance: 8, g4: 11, g4_d10: 2)
$ python3 scripts/differential_g4.py
28/28 G4 differential cases match (oracle=MIR=native)
$ python3 scripts/differential_native.py
425/425 native differential cases match (stdout + status + trap code vs Python oracle and Rust MIR)
$ python3 scripts/differential.py
419/419 differential cases match (stdout + status + diagnostic code)
```

## Limitations / not verified here

- Windows and macOS code paths (`GetCurrentThreadStackLimits`,
  `_AddressOfReturnAddress`, `pthread_get_stackaddr_np`/
  `pthread_get_stacksize_np`, AArch64 SP read) are implemented and
  reviewed but **not compiled or run** in this environment (no
  mingw/macOS toolchain available). Exact-SHA CI on those OSes is
  still required before any GO claim.
- Pauses are O(n log n) in registered blocks (sort per collection)
  plus O(stack + live words) scanning; one metadata allocation per
  collection. No incremental/concurrent collection.
- Conservative retention remains: stale address-shaped words retain
  blocks. Interior/one-past-the-end recognition widens retention
  slightly in exchange for never freeing a block referenced only by
  such a pointer.
- Single-threaded only; no heap-pointer globals (contract above).
  No finalizers or weak references.
- ASan with `detect_stack_use_after_return=1`: collections abort
  fail-closed (no reclamation; budget trap is the backstop).
