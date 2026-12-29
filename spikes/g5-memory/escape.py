#!/usr/bin/env python3
"""Toy escape/lifetime classifier for the G5 spike (isolated, not compiler code).

Input: tiny IR as list of dicts. Each allocation site gets exactly one tier:
  stack   - does not escape its function, bounded size
  owned   - escapes via return/move only, single owner (deterministic drop)
  region  - escapes into a named scope with a common death point
  shared  - aliased by >=2 owners, acyclic (RC)
  gc      - may participate in a cycle (selective tracing)
  reject  - borrow outlives owner / use after move (compile error, not a tier)

This demonstrates the *shape* of the analysis and its failure modes.
It is NOT sound for real Omnix: no closures/generics/FFI/async yet, which
is precisely the hard part documented in ADR 0004.
"""
from dataclasses import dataclass, field

@dataclass
class Site:
    name: str
    size_bounded: bool = True
    escapes_return: bool = False
    escapes_region: str | None = None
    owners: int = 1
    may_cycle: bool = False
    borrow_outlives_owner: bool = False
    use_after_move: bool = False
    crosses_thread: bool = False
    crosses_ffi: bool = False

def classify(s: Site) -> tuple[str, str]:
    if s.borrow_outlives_owner:
        return "reject", "borrow outlives owner: dangling reference"
    if s.use_after_move:
        return "reject", "use after move: ownership already transferred"
    if s.may_cycle:
        return "gc", "cycle-capable graph: RC would leak, needs selective tracing (or Weak edge)"
    if s.owners > 1 or s.crosses_thread:
        kind = "atomic RC (Shared)" if s.crosses_thread else "RC (Shared)"
        return "shared", f"aliased by {s.owners} owners" + (", crosses thread" if s.crosses_thread else "") + f" -> {kind}"
    if s.escapes_region:
        return "region", f"common death point in region '{s.escapes_region}': bump alloc, bulk free"
    if s.escapes_return or s.crosses_ffi:
        return "owned", "single owner, escapes by move: deterministic drop at scope end"
    if s.size_bounded:
        return "stack", "non-escaping, bounded size: stack/inline, zero allocator traffic"
    return "owned", "non-escaping but unbounded size: heap-owned (stack would risk overflow)"

CASES = [
    Site("temp_record_in_loop"),
    Site("returned_list", escapes_return=True),
    Site("request_parse_nodes", escapes_region="request"),
    Site("shared_config_dag", owners=4),
    Site("shared_config_cross_thread", owners=4, crosses_thread=True),
    Site("dom_parent_child_cycle", owners=2, may_cycle=True),
    Site("dangling_borrow", borrow_outlives_owner=True),
    Site("use_after_move", use_after_move=True),
    Site("huge_unbounded_buffer", size_bounded=False),
    Site("ffi_buffer", crosses_ffi=True),
]
EXPECTED = ["stack","owned","region","shared","shared","gc","reject","reject","owned","owned"]

if __name__ == "__main__":
    ok = True
    for site, exp in zip(CASES, EXPECTED):
        tier, why = classify(site)
        status = "ok " if tier == exp else "FAIL"
        ok &= tier == exp
        print(f"{status} {site.name:32s} -> {tier:7s} {why}")
    print("ALL PASS" if ok else "FAILURES")
    raise SystemExit(0 if ok else 1)
