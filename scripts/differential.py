#!/usr/bin/env python3
"""ORA-01 differential: Python reference oracle vs Rust G2 MIR interpreter.
Compares stdout + success/failure on conformance corpus, examples, and
generated programs. Exit 1 on any mismatch."""
import subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUST = ROOT / "target" / "debug" / "omnix-rs"

GENERATED = [
    "fn main(){print(1+2*3-4/2);print(10%3);}",
    "fn main(){var s=0;var i=1;while i<=100{s=s+i;i=i+1;}print(s);}",
    "fn f(n:Int)->Int{if n<=1{return 1;}return n*f(n-1);}fn main(){print(f(10));}",
    'fn main(){print("a"+"b"=="ab");print(!false);}',
    "fn main(){print(1/0);}",
    "fn main(){print(9223372036854775807*2);}",
    "fn main(){let x:Int=true;}",
    "fn main(){print(undefined);}",
    "fn main(){var x=0;if x==0 && 1/0==0{print(1);}else{print(2);}}",
    "fn main(){print(-9223372036854775808);print(-7%3);}",
]

def run(cmd, path):
    r = subprocess.run(cmd + [str(path)], capture_output=True, text=True, timeout=30)
    return r.returncode == 0, r.stdout

def main():
    cases = []
    for p in sorted((ROOT / "tests/conformance").glob("*.omx")):
        cases.append((p.name, p.read_text()))
    cases.append(("fibonacci", (ROOT / "examples/fibonacci.omx").read_text()))
    for i, src in enumerate(GENERATED):
        cases.append((f"generated-{i}", src))
    failures = 0
    with tempfile.TemporaryDirectory() as td:
        for name, src in cases:
            path = Path(td) / "case.omx"
            path.write_text(src)
            py = run([sys.executable, "-m", "omnix", "run"], path)
            rs = run([str(RUST), "run"], path)
            status = "OK" if py == rs else "MISMATCH"
            if py != rs:
                failures += 1
            print(f"{status} {name}: python={py!r} rust={rs!r}")
    print(f"{len(cases)-failures}/{len(cases)} differential cases match")
    return 1 if failures else 0

if __name__ == "__main__":
    sys.exit(main())
