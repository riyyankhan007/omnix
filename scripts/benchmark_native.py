#!/usr/bin/env python3
"""G3 native benchmark (PR-08): Omnix native vs C/C++/Rust/Go, same algorithm
and N, output asserted every run, whole-process wall median of 7.
Also records binary size, compile time, peak RSS (where /usr/bin/time -v
exists). Go is included when a go toolchain is present, else recorded
NOT_VERIFIED. Writes benchmarks/native/results.json (raw runs kept)."""
import json, os, platform, shutil, statistics, subprocess, sys, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ".exe" if os.name == "nt" else ""
OMNIX = ROOT / "target/release" / ("omnix-rs" + EXE)

# name -> (omnix, c, cpp, rust, go) sources; identical algorithm/output.
PROGRAMS = {
    "fib_recursive_24": (
        "fn fib(n:Int)->Int{if n<2{return n;}return fib(n-1)+fib(n-2);}fn main(){print(fib(24));}",
        '#include <stdio.h>\n#include <stdint.h>\n__attribute__((noinline)) int64_t fib(int64_t n){if(n<2)return n;return fib(n-1)+fib(n-2);}int main(){printf("%lld\\n",(long long)fib(24));}',
        '#include <cstdio>\n#include <cstdint>\n__attribute__((noinline)) int64_t fib(int64_t n){if(n<2)return n;return fib(n-1)+fib(n-2);}int main(){std::printf("%lld\\n",(long long)fib(24));}',
        '#[inline(never)] fn fib(n:i64)->i64{if n<2{n}else{fib(n-1)+fib(n-2)}}fn main(){println!("{}",fib(24));}',
        'package main\nimport "fmt"\nfunc fib(n int64) int64 { if n<2 { return n }; return fib(n-1)+fib(n-2) }\nfunc main(){ fmt.Println(fib(24)) }',
    ),
    "loop_hash_2m": (
        "fn main(){var x=0;var i=0;while i<2000000{x=(x*31+i)%1000000007;i=i+1;}print(x);}",
        '#include <stdio.h>\n#include <stdint.h>\nint main(){int64_t x=0;for(int64_t i=0;i<2000000;i++)x=(x*31+i)%1000000007;printf("%lld\\n",(long long)x);}',
        '#include <cstdio>\n#include <cstdint>\nint main(){int64_t x=0;for(int64_t i=0;i<2000000;i++)x=(x*31+i)%1000000007;std::printf("%lld\\n",(long long)x);}',
        'fn main(){let mut x:i64=0;let mut i:i64=0;while i<2000000{x=(x*31+i)%1000000007;i+=1;}println!("{x}");}',
        'package main\nimport "fmt"\nfunc main(){ var x int64=0; for i:=int64(0);i<2000000;i++ { x=(x*31+i)%1000000007 }; fmt.Println(x) }',
    ),
    "function_calls_500k": (
        "fn add(a:Int,b:Int)->Int{return a+b;}fn main(){var x=0;var i=0;while i<500000{x=add(x,i%97);i=i+1;}print(x);}",
        '#include <stdio.h>\n#include <stdint.h>\n__attribute__((noinline)) int64_t add(int64_t a,int64_t b){return a+b;}int main(){int64_t x=0;for(int64_t i=0;i<500000;i++)x=add(x,i%97);printf("%lld\\n",(long long)x);}',
        '#include <cstdio>\n#include <cstdint>\n__attribute__((noinline)) int64_t add(int64_t a,int64_t b){return a+b;}int main(){int64_t x=0;for(int64_t i=0;i<500000;i++)x=add(x,i%97);std::printf("%lld\\n",(long long)x);}',
        '#[inline(never)] fn add(a:i64,b:i64)->i64{a+b}fn main(){let mut x:i64=0;let mut i:i64=0;while i<500000{x=add(x,i%97);i+=1;}println!("{x}");}',
        'package main\nimport "fmt"\nfunc add(a,b int64) int64 { return a+b }\nfunc main(){ var x int64=0; for i:=int64(0);i<500000;i++ { x=add(x,i%97) }; fmt.Println(x) }',
    ),
    "string_concat_eq_200k": (
        'fn main(){var c=0;var i=0;while i<200000{let s="hello"+" "+"omnix";if s=="hello omnix"{c=c+1;}i=i+1;}print(c);}',
        '#include <stdio.h>\n#include <string.h>\nint main(){long c=0;char buf[64];for(long i=0;i<200000;i++){snprintf(buf,sizeof buf,"%s %s","hello","omnix");if(strcmp(buf,"hello omnix")==0)c++;}printf("%ld\\n",c);}',
        '#include <cstdio>\n#include <string>\nint main(){long c=0;for(long i=0;i<200000;i++){std::string s=std::string("hello")+" "+"omnix";if(s=="hello omnix")c++;}std::printf("%ld\\n",c);}',
        'fn main(){let mut c=0;let mut i=0;while i<200000{let s="hello".to_string()+" "+"omnix";if s=="hello omnix"{c+=1;}i+=1;}println!("{c}");}',
        'package main\nimport "fmt"\nfunc main(){ c:=0; for i:=0;i<200000;i++ { s:="hello"+" "+"omnix"; if s=="hello omnix" { c++ } }; fmt.Println(c) }',
    ),
}

def timed(exe, expected):
    runs = []
    for _ in range(7):
        t = time.perf_counter()
        r = subprocess.run([str(exe)], capture_output=True, text=True, encoding="utf-8", timeout=120)
        runs.append((time.perf_counter() - t) * 1000)
        assert r.returncode == 0, r.stderr
        assert r.stdout == expected, f"{exe}: {r.stdout!r} != {expected!r}"
    return runs

def peak_rss_kb(exe):
    if not shutil.which("/usr/bin/time"):
        return None
    r = subprocess.run(["/usr/bin/time", "-v", str(exe)], capture_output=True, text=True, encoding="utf-8", timeout=120)
    for line in r.stderr.splitlines():
        if "Maximum resident set size" in line:
            return int(line.rsplit(":", 1)[1])
    return None

def build(cmd, src_path, src, out):
    src_path.write_text(src, encoding="utf-8")
    t = time.perf_counter()
    r = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", timeout=300)
    ms = (time.perf_counter() - t) * 1000
    assert r.returncode == 0, f"{cmd}: {r.stderr}"
    return ms

def main():
    go = shutil.which("go")
    results = {"environment": {"platform": platform.platform(), "machine": platform.machine(),
                               "python": sys.version.split()[0],
                               "go": subprocess.run([go, "version"], capture_output=True, text=True, encoding="utf-8").stdout.strip() if go else "NOT_VERIFIED (no go toolchain)",
                               "note": "whole-process wall ms incl startup, median of 7, output asserted every run; Omnix checked arithmetic + depth guard on, C/C++/Rust -O2, Rust overflow-checks off in release"},
               "programs": {}}
    with tempfile.TemporaryDirectory() as td:
        td = Path(td)
        for name, (omx, c, cpp, rs, gosrc) in PROGRAMS.items():
            entry = {}
            # Omnix first to establish expected output.
            src = td / f"{name}.omx"; out = td / f"{name}-omnix{EXE}"
            entry["omnix_compile_ms"] = build([str(OMNIX), "build", str(src), "-o", str(out)], src, omx, out)
            expected = subprocess.run([str(out)], capture_output=True, text=True, encoding="utf-8").stdout
            entry["expected_stdout"] = expected
            langs = [("omnix", out)]
            csrc, cout = td / f"{name}.c", td / f"{name}-c{EXE}"
            entry["c_compile_ms"] = build(["gcc", "-O2", str(csrc), "-o", str(cout)], csrc, c, cout); langs.append(("c", cout))
            cppsrc, cppout = td / f"{name}.cpp", td / f"{name}-cpp{EXE}"
            entry["cpp_compile_ms"] = build(["g++", "-O2", str(cppsrc), "-o", str(cppout)], cppsrc, cpp, cppout); langs.append(("cpp", cppout))
            rssrc, rsout = td / f"{name}.rs", td / f"{name}-rust{EXE}"
            entry["rust_compile_ms"] = build([str(Path.home() / ".cargo/bin/rustc"), "-O", str(rssrc), "-o", str(rsout)], rssrc, rs, rsout); langs.append(("rust", rsout))
            if go:
                gos, goout = td / f"{name}.go", td / f"{name}-go{EXE}"
                entry["go_compile_ms"] = build([go, "build", "-o", str(goout), str(gos)], gos, gosrc, goout); langs.append(("go", goout))
            for lang, exe in langs:
                runs = timed(exe, expected)
                entry[lang] = {"ms_runs": runs, "ms_median": statistics.median(runs),
                               "binary_bytes": exe.stat().st_size, "peak_rss_kb": peak_rss_kb(exe)}
            if not go:
                entry["go"] = "NOT_VERIFIED (no go toolchain on this machine)"
            results["programs"][name] = entry
            print(name, " ".join(f"{l}={entry[l]['ms_median']:.2f}ms/{entry[l]['binary_bytes']}B" for l, _ in langs))
    out = ROOT / "benchmarks/native/results.json"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
    print("wrote", out)

if __name__ == "__main__":
    main()
