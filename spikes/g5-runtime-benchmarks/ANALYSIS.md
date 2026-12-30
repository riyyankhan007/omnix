# G5 Runtime & Optimization Bottleneck Analysis, Astra Integration & LLVM Evaluation

**Branch:** `gemini/g5-memory-runtime`  
**Base G4 Candidate SHA:** `b49b5b6e8b6108a636a06594a429dd53ec23b1b4` (`muse/g4-language-memory`)  
**Astra PR #5 Reference SHA:** `ee98b1c9065d9134b928e6c276f5084503e9e0c4` (`astra/g5-ownership-verifier`)  
**Status:** Isolated research prototypes only. **No production G4 code, GC, or Astra verifier modified.**

---

## 1. Local Verification Environment (Honest Disclosure)

Toolchains checked on this Windows host:
- **Installed:** Python `3.11.4`, Node.js, Git
- **Not installed:** `rustc`, `cargo`, `gcc`, `clang`, `blood`, `go`

Therefore:
- `spikes/g5-runtime/` and `spikes/g5-optimization/` are complete, std-only Rust crates ready for immediate `cargo test` execution in CI or any machine with Rust stable. **They were NOT compiled or run locally here.**
- `spikes/g5-runtime-benchmarks/run_local_model_bench.py` **WAS executed locally** to validate the statistical harness (`n >= 30`, 10,000-resample 95% bootstrap CI, `n = 1,200` tail latency `p95`/`p99`) and compute exact structural allocation/metadata reductions (`raw_structural_results.json`).

---

## 2. Root-Cause Breakdown of Reported Blood Gaps (`9.9×` Alloc / `8.4×` Lists / `4.5×` Maps)

These root causes come directly from inspecting `crates/omnix-codegen/src/runtime.c` (G4 ABI v2), `spikes/g5-memory/OMNIX_RESULTS.md`, and Astra's `spikes/g5-verifier/summary.txt`:

| Reported Gap | Ranked Root Causes (Highest Impact First) | G5 Prototype Mitigation Implemented |
|---|---|---|
| **Allocation (`~9.9×`)** | 1. Every G4 heap object pays **32 B GC header** + registry list insertion + slab/malloc bookkeeping.<br>2. Zero stack promotion / escape analysis (short-lived values hit the GC heap).<br>3. Variable string concat (`25.64 ms` vs C `13.17 ms`) allocates every intermediate on the heap (no SSO). | - `Owned<T>` (0 B GC header, deterministic drop)<br>- `Region` 64 KiB chunk bump allocator (**1,000× fewer alloc calls** for 2,000 × 64 B objects vs per-object)<br>- `Sso16` / `Sso24` / `Sso32` (0 heap allocs for short strings)<br>- `escape_and_stack_promote` + `sroa_pairs` IR passes |
| **Lists (`~8.4×`)** | 1. G4 wraps every `List` in an `omnix_cell` indirection (`cell.impl`) to preserve aliasing on growth.<br>2. `uint64_t` uniform boxing/ABI crossing per element & helper call.<br>3. Unelided bounds checks inside loops + no `reserve_exact` fast path.<br>4. Cranelift vs LLVM auto-vectorization / loop unrolling. | - `TypedVec<T>` with `reserve_exact` & contiguous storage<br>- `FixedArray<T, N>` (stack-backed, exact-length invariant)<br>- `SpecializedIntVec` (unboxed contiguous `i64`, checked sum)<br>- `bounds_check_elim` IR pass for proven `0 <= i < len` |
| **Maps (`~4.5×`)** | 1. Temporary string allocation on **every** integer-to-string key lookup/put (`int_to_string` + GC header).<br>2. Pre-recovery `map_reindex` churn on `remove`.<br>3. Extra indirection through `omnix_cell` + FNV-1a byte-by-byte hash on uncached keys. | - `FlatMap<K, V>` open addressing + **backward-shift delete** (**0 allocs on remove**)<br>- `StrMap<V>` heterogeneous `&str` lookup (**0 temp key allocs**)<br>- `Sso32` cached 64-bit hash prototype |

---

## 3. Where Tracing GC Still Performs Better

Explicit `Rc`/`Arc` prototypes confirm the findings from `spikes/g5-memory/OMNIX_RESULTS.md`:
- **Heavy sharing (`share` workload):** Bare pointer copy (G4 GC / `tier:gc`) avoids retain/release traffic. `Arc` atomic `fetch_add`/`fetch_sub` (`~171 ms` in spike) is far slower than non-atomic `LocalRc` (`~23.5 ms`) and pointer copy (`~2 ms`).
- **Cyclic graphs:** Strong-only `Rc`/`Arc` cycles leak deterministically without `Weak<T>` or `Region` scoping.
- **Implication:** Keep `Rc`/`Arc` explicit and opt-in; never silently promote borrowed parameters to `Arc`.

---

## 4. Runtime Interface Contract for Astra Integration (`spikes/g5-runtime/src/ffi_contract.rs`)

Astra's `spikes/g5-verifier/verify.rs` emits ownership/region/loan obligations (`init`, `alloc`, `open`, `close`, `move`, `drop`, `share`, `mut`, `view`, `origin`, `escape`). Our contract maps them directly to `RuntimeObligation`:
- `StorageClass::Stack` — only when `proved_non_escaping && size_bytes <= 256 && !requires_drop_order`.
- `StorageClass::OwnedHeap` — deterministic `drop` on exact exit path (`Owned<T>`).
- `StorageClass::Region { region_id, needs_drop_log }` — plain bump path when `!requires_drop_order`, or LIFO `drop_log` when `requires_drop_order == true`.
- `StorageClass::LocalRc` / `SharedArc` — future explicit shared types only.

**Hard invariant:** The runtime optimizer never weakens a verifier obligation (e.g., never omits a `drop_log` entry when `requires_drop_order` is true).

---

## 5. LLVM Evaluation (Research Only)

- **Decision:** Keep **Cranelift** as the default pure-Rust backend (zero external SDK, fast incremental builds, offline `PR-09` compliant).
- **Optional LLVM value:** Most impactful **after** runtime ABI v3 (SSO + contiguous `TypedVec`/`FlatMap` + ownership) removes the 32 B GC header and indirections. LLVM's largest incremental gains will be auto-vectorization, loop-invariant hoisting, and aggressive inlining on `SpecializedIntVec` / tight numeric kernels — not compensating for unnecessary heap allocations.
- **Constraint:** Must remain strictly feature-gated (`--features llvm`) behind `COMP-13` `Backend` trait.

---

## 6. Reproduction Instructions

```sh
# 1. Statistical harness & structural accounting (works with Python 3.11+ only):
cd spikes/g5-runtime-benchmarks
python bench_harness.py
python run_local_model_bench.py

# 2. Rust prototype tests (requires Rust stable toolchain):
cargo test --manifest-path spikes/g5-runtime/Cargo.toml
cargo test --manifest-path spikes/g5-optimization/Cargo.toml
```
