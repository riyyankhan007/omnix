#!/usr/bin/env python3
"""PR-08 reproducible benchmark: Python oracle vs Rust MIR interpreter.
NOT a native-performance claim (G3). Whole-process wall time, median of 7.
Writes benchmarks/results.json with raw runs + environment."""
import json, os, platform, statistics, subprocess, sys, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# name -> (source, expected stdout). Output correctness is asserted for
# every timed run in both implementations (PR-08); a fast wrong answer
# fails the benchmark instead of winning it.
PROGRAMS = {
    "fib_iterative": ("fn main(){var a=0;var b=1;var i=0;while i<90{let n=a+b;a=b;b=n;i=i+1;}print(a);}", "2880067194370816120\n"),
    "loop_sum_50k": ("fn main(){var s=0;var i=0;while i<50000{s=s+i;i=i+1;}print(s);}", "1249975000\n"),
    "fib_recursive_20": ("fn fib(n:Int)->Int{if n<2{return n;}return fib(n-1)+fib(n-2);}fn main(){print(fib(20));}", "6765\n"),
}

def timed(cmd, path, expected):
    runs = []
    for _ in range(7):
        t = time.perf_counter()
        r = subprocess.run(cmd + [str(path)], capture_output=True, text=True, encoding="utf-8", timeout=120)
        runs.append((time.perf_counter() - t) * 1000)
        assert r.returncode == 0, r.stderr
        assert r.stdout == expected, f"wrong output {r.stdout!r} != {expected!r}"
    return runs

def main():
    results = {"environment": {"platform": platform.platform(),
                                "python": sys.version.split()[0],
                                "note": "whole-process wall ms, median of 7; MIR interpreter, not native"},
               "programs": {}, "output_correctness": "asserted every run, both implementations"}
    with tempfile.TemporaryDirectory() as td:
        for name, (src, expected) in PROGRAMS.items():
            path = Path(td) / f"{name}.omx"; path.write_text(src, encoding="utf-8")
            py = timed([sys.executable, "-m", "omnix", "run"], path, expected)
            exe = "omnix-rs.exe" if os.name == "nt" else "omnix-rs"
            rs = timed([str(ROOT / "target/release" / exe), "run"], path, expected)
            results["programs"][name] = {
                "python_ms_runs": py, "python_ms_median": statistics.median(py),
                "rust_mir_ms_runs": rs, "rust_mir_ms_median": statistics.median(rs)}
            print(name, f"python={statistics.median(py):.1f}ms rust-mir={statistics.median(rs):.1f}ms")
    out = ROOT / "benchmarks/results.json"
    out.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
    print("wrote", out)

if __name__ == "__main__":
    main()
