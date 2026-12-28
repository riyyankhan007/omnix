#!/usr/bin/env python3
"""ORA-01 differential: Python reference oracle vs Rust G2 MIR interpreter.

Exact comparison: stdout, success/failure, and diagnostic CODE (via --json
stderr) for: conformance corpus, fuzz corpus (.omx), examples, generated
boundary-value programs, and seeded malformed mutations. Step-limit
boundary counts are implementation-defined (see interp.rs) and excluded;
trap codes (overflow/div-zero) must match exactly. Exit 1 on mismatch.
"""
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUST = ROOT / "target" / "debug" / ("omnix-rs.exe" if os.name == "nt" else "omnix-rs")
BOUNDARY_INTS = [0, 1, -1, 2, -2, 63, 64, 9223372036854775807,
                 -9223372036854775808, 3037000499, -3037000499]

def lit(v):
    if v == -9223372036854775808:
        return "(-9223372036854775808)"
    return f"({v})" if v >= 0 else f"(-{abs(v)})"

def generated():
    cases = []
    for a in BOUNDARY_INTS:
        for op in ["+", "-", "*", "/", "%", "<", "=="]:
            for b in [1, -1, 2, 0]:
                cases.append(f"fn main(){{print({lit(a)}{op}{lit(b)});}}")
    cases += [
        "fn main(){print(1+2*3-4/2);print(10%3);}",
        "fn main(){var s=0;var i=1;while i<=100{s=s+i;i=i+1;}print(s);}",
        "fn f(n:Int)->Int{if n<=1{return 1;}return n*f(n-1);}fn main(){print(f(10));}",
        'fn main(){print("a"+"b"=="ab");print(!false);print(""=="");}',
        "fn main(){print(1/0);}",
        "fn main(){print(9223372036854775807*2);}",
        "fn main(){let x:Int=true;}",
        "fn main(){print(undefined);}",
        "fn main(){var x=0;if x==0 && 1/0==0{print(1);}else{print(2);}}",
        "fn main(){print(-9223372036854775808);print(-7%3);print(7%-3);}",
        'fn main(){print("héllo");print("a\\n b");}',
        "fn main(){print(true&&false||true);print(1<2==true);}",
        'fn main(){var s="";var i=0;while i<5{s=s+"ab";i=i+1;}print(s);}',
        "fn g()->Int{return 7;}fn main(){print(g()+g());}",
        "fn main(){if true{print(1);}else{print(2);}if false{print(3);}}",
        "fn main(){print(print(1));}",
        "fn main(x:Int){}",
        "fn f(){}",
        "fn main(){return 1;}",
        "fn main(){let x=1;x=2;}",
        "fn main(){print(9223372036854775808);}",
        "fn main(){print(-9223372036854775809);}",
    ]
    seed = b'fn main(){var x=0;while x<10{x=x+1;if x==5{print(x);}}print("done");}'
    state = 20261228
    for i in range(60):
        buf = bytearray(seed)
        for _ in range(3):
            state = (state * 6364136223846793005 + 1) % (1 << 64)
            buf[(state >> 33) % len(buf)] = 32 + (state >> 40) % 95
        cases.append(buf.decode("ascii", "replace"))
    return cases

def run(cmd, path):
    env = {**os.environ, "PYTHONIOENCODING": "utf-8"}
    r = subprocess.run(cmd + ["--json", str(path)], capture_output=True,
                       text=True, encoding="utf-8", timeout=30, env=env)
    code = None
    m = re.search(r'"code":\s*"(OMX-[A-Z]+-\d+)"', r.stderr)
    if m:
        code = m.group(1)
    elif r.returncode != 0:
        code = "NO-CODE:" + r.stderr.strip()[:80]
    return (r.returncode == 0, r.stdout, code)

def main():
    cases = []
    for p in sorted((ROOT / "tests/conformance").glob("*.omx")):
        cases.append((f"conformance/{p.name}", p.read_bytes()))
    for p in sorted((ROOT / "tests/fuzz_corpus").glob("*.omx")):
        cases.append((f"fuzz/{p.name}", p.read_bytes()))
    cases.append(("fibonacci", (ROOT / "examples/fibonacci.omx").read_bytes()))
    for i, src in enumerate(generated()):
        cases.append((f"generated-{i}", src.encode("utf-8")))
    failures = []
    with tempfile.TemporaryDirectory() as td:
        path = Path(td) / "case.omx"
        for name, src in cases:
            path.write_bytes(src)
            py = run([sys.executable, "-m", "omnix", "run"], path)
            rs = run([str(RUST), "run"], path)
            if py != rs:
                failures.append((name, py, rs))
    for name, py, rs in failures:
        print(f"MISMATCH {name}: python={py!r} rust={rs!r}")
    print(f"{len(cases)-len(failures)}/{len(cases)} differential cases match "
          f"(stdout + status + diagnostic code)")
    return 1 if failures else 0

if __name__ == "__main__":
    sys.exit(main())
