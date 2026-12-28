#!/usr/bin/env python3
"""G3 differential: native executable vs Python oracle + Rust MIR interp.
For every case that compiles: build standalone native exe, run it, compare
stdout + success/trap diagnostic code exactly. Compile-fail cases must fail
identically in oracle and Rust check (native build must also fail).
Exit 1 on mismatch."""
import os, re, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
import differential as diff

ROOT = diff.ROOT
EXE = ".exe" if os.name == "nt" else ""
RUST = ROOT / "target" / "debug" / ("omnix-rs" + EXE)

def code_of(stderr):
    m = re.search(r"(OMX-[A-Z]+-\d+)", stderr)
    return m.group(1) if m else None

def check_case(args):
    name, src, td = args
    d = Path(td) / re.sub(r"[^A-Za-z0-9_.-]", "_", name)
    d.mkdir(parents=True, exist_ok=True)
    path = d / "case.omx"; path.write_bytes(src)
    env = {**os.environ, "PYTHONIOENCODING": "utf-8"}
    py = diff.run([sys.executable, "-m", "omnix", "run"], path)
    rs = diff.run([str(RUST), "run"], path)
    if py != rs:
        return (name, f"oracle vs MIR mismatch py={py!r} rs={rs!r}")
    out = d / ("prog" + EXE)
    b = subprocess.run([str(RUST), "build", str(path), "-o", str(out)],
                       capture_output=True, text=True, encoding="utf-8", timeout=60, env=env)
    # Compile-time failure: oracle code is a compile diagnostic; build must fail.
    # Runtime trap codes also appear in oracle run, so distinguish via `check`.
    chk = subprocess.run([str(RUST), "check", "--json", str(path)],
                         capture_output=True, text=True, encoding="utf-8", timeout=60, env=env)
    if chk.returncode != 0:
        if b.returncode == 0:
            return (name, "native build succeeded for compile-fail case")
        return None
    if b.returncode != 0:
        return (name, f"native build failed: {b.stderr.strip()[:200]}")
    r = subprocess.run([str(out)], capture_output=True, text=True, encoding="utf-8", timeout=30, env=env)
    native = (r.returncode == 0, r.stdout, code_of(r.stderr) if r.returncode != 0 else None)
    if native != py:
        return (name, f"native={native!r} oracle={py!r} stderr={r.stderr.strip()[:200]!r}")
    return None

def main():
    cases = []
    for p in sorted((ROOT / "tests/conformance").glob("*.omx")):
        cases.append((f"conformance/{p.name}", p.read_bytes()))
    for p in sorted((ROOT / "tests/fuzz_corpus").glob("*.omx")):
        cases.append((f"fuzz/{p.name}", p.read_bytes()))
    cases.append(("fibonacci", (ROOT / "examples/fibonacci.omx").read_bytes()))
    for i, src in enumerate(diff.generated()):
        cases.append((f"generated-{i}", src.encode("utf-8")))
    # Native-specific: depth limit, string limit via loop, deep recursion ok.
    cases += [
        ("depth-trap", b"fn f(n:Int)->Int{return f(n+1);}fn main(){print(f(0));}"),
        ("depth-ok-60", b"fn f(n:Int)->Int{if n==0{return 0;}return f(n-1)+1;}fn main(){print(f(60));}"),
        ("string-eq-concat", 'fn main(){var s="hé";s=s+"llo";print(s);print(s=="héllo");print(s!="x");}'.encode("utf-8")),
        ("bool-ops", b"fn main(){print(true&&false||true);print(!true);print(1<2==true);}"),
        ("unit-call", b"fn g(){print(1);}fn main(){g();g();}"),
        ("divmod-signs", b"fn main(){print(-7/2);print(-7%2);print(7%-2);print(-9223372036854775808/-1);}"),
    ]
    failures = []
    with tempfile.TemporaryDirectory() as td:
        with ThreadPoolExecutor(max_workers=4) as ex:
            for res in ex.map(check_case, [(n, s, td) for n, s in cases]):
                if res:
                    failures.append(res)
    for name, msg in failures:
        print(f"MISMATCH {name}: {msg}")
    print(f"{len(cases)-len(failures)}/{len(cases)} native differential cases match "
          f"(stdout + status + trap code vs Python oracle and Rust MIR)")
    return 1 if failures else 0

if __name__ == "__main__":
    sys.exit(main())
