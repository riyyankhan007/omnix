#!/usr/bin/env python3
"""PR-08 reproducible benchmark: Python oracle vs Rust MIR interpreter.
NOT a native-performance claim (G3). Whole-process wall time, median of 7.
Writes benchmarks/results.json with raw runs + environment."""
import json, platform, statistics, subprocess, sys, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROGRAMS = {
    "fib_iterative": "fn main(){var a=0;var b=1;var i=0;while i<90{let n=a+b;a=b;b=n;i=i+1;}print(a);}",
    "loop_sum_50k": "fn main(){var s=0;var i=0;while i<50000{s=s+i;i=i+1;}print(s);}",
    "fib_recursive_20": "fn fib(n:Int)->Int{if n<2{return n;}return fib(n-1)+fib(n-2);}fn main(){print(fib(20));}",
}

def timed(cmd, path):
    runs = []
    for _ in range(7):
        t = time.perf_counter()
        r = subprocess.run(cmd + [str(path)], capture_output=True, text=True, timeout=120)
        runs.append((time.perf_counter() - t) * 1000)
        assert r.returncode == 0, r.stderr
    return runs

def main():
    results = {"environment": {"platform": platform.platform(),
                                "python": sys.version.split()[0],
                                "note": "whole-process wall ms, median of 7; MIR interpreter, not native"},
               "programs": {}}
    with tempfile.TemporaryDirectory() as td:
        for name, src in PROGRAMS.items():
            path = Path(td) / f"{name}.omx"; path.write_text(src)
            py = timed([sys.executable, "-m", "omnix", "run"], path)
            rs = timed([str(ROOT / "target/release/omnix-rs"), "run"], path)
            results["programs"][name] = {
                "python_ms_runs": py, "python_ms_median": statistics.median(py),
                "rust_mir_ms_runs": rs, "rust_mir_ms_median": statistics.median(rs)}
            print(name, f"python={statistics.median(py):.1f}ms rust-mir={statistics.median(rs):.1f}ms")
    out = ROOT / "benchmarks/results.json"
    out.write_text(json.dumps(results, indent=2) + "\n")
    print("wrote", out)

if __name__ == "__main__":
    main()
