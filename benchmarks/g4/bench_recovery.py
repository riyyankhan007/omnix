#!/usr/bin/env python3
"""G4 recovery benchmark: Omnix native vs C (-O2) vs Rust (-O), same
algorithm/N, output asserted every run, whole-process wall time,
median of 7 interleaved rounds. Writes benchmarks/g4/recovery-results.json
(raw runs kept). C map is a hand-rolled open-addressing hashmap (C has
no std hashmap); it allocates keys only on insert, unlike Omnix/Rust
which allocate a key string per put/get -- labelled in the results.
Peak RSS: median of 3 runs via a fresh helper process reporting
RUSAGE_CHILDREN ru_maxrss for the single child it ran.
"""
import json, os, platform, statistics, subprocess, sys, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OMNIX = ROOT / "target/release/omnix-rs"

PROGRAMS = {
 "list_sort_sum_100k": (
  "fn main(){var xs:ListInt=[];for i in range(0,100000){push_int(xs,100000-i);}sort_int(xs);var t=0;for x in xs{t=t+x;}print(t);print(xs[50000]);}",
  "#include <stdio.h>\n#include <stdlib.h>\nint cmp(const void*a,const void*b){long long x=*(long long*)a,y=*(long long*)b;return (x>y)-(x<y);}int main(){int n=100000;long long*x=malloc(n*8);for(int i=0;i<n;i++)x[i]=n-i;qsort(x,n,8,cmp);long long t=0;for(int i=0;i<n;i++)t+=x[i];printf(\"%lld\\n%lld\\n\",t,x[50000]);}",
  "fn main(){let mut xs:Vec<i64>=(0..100000).map(|i|100000-i).collect();xs.sort();let t:i64=xs.iter().sum();println!(\"{t}\");println!(\"{}\",xs[50000]);}"),
 "map_put_get_50k": (
  "fn main(){var m=map_string_int();for i in range(0,50000){map_put(m,int_to_string(i),i*2);}var t=0;for i in range(0,50000){match map_get(m,int_to_string(i)){Some(v)=>{t=t+v;}None=>{print(\"missing\");}}}print(t);}",
  "#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n"
  "typedef struct{char*k;long long v;}E;static E tab[131072];\n"
  "static unsigned long h(const char*s){unsigned long x=1469598103934665603UL;while(*s){x^=(unsigned char)*s++;x*=1099511628211UL;}return x;}\n"
  "int main(){char buf[32];for(long long i=0;i<50000;i++){snprintf(buf,sizeof buf,\"%lld\",i);unsigned long p=h(buf)&131071;while(tab[p].k)p=(p+1)&131071;tab[p].k=strdup(buf);tab[p].v=i*2;}"
  "long long t=0;for(long long i=0;i<50000;i++){snprintf(buf,sizeof buf,\"%lld\",i);unsigned long p=h(buf)&131071;while(strcmp(tab[p].k,buf))p=(p+1)&131071;t+=tab[p].v;}printf(\"%lld\\n\",t);}",
  "use std::collections::HashMap;fn main(){let mut m=HashMap::new();for i in 0..50000i64{m.insert(i.to_string(),i*2);}let mut t=0i64;for i in 0..50000i64{t+=m[&i.to_string()];}println!(\"{t}\");}"),
 "string_concat_eq_200k": (
  "fn main(){var c=0;var i=0;while i<200000{let s=\"hello\"+\" \"+\"omnix\";if s==\"hello omnix\"{c=c+1;}i=i+1;}print(c);}",
  "#include <stdio.h>\n#include <string.h>\nint main(){long c=0;char buf[64];for(long i=0;i<200000;i++){snprintf(buf,sizeof buf,\"%s %s\",\"hello\",\"omnix\");if(strcmp(buf,\"hello omnix\")==0)c++;}printf(\"%ld\\n\",c);}",
  "fn main(){let mut c=0;for _ in 0..200000{let s=\"hello\".to_string()+\" \"+\"omnix\";if s==\"hello omnix\"{c+=1;}}println!(\"{c}\");}"),
 "string_var_concat_eq_200k": (
  "fn main(){var c=0;var i=0;let a=\"hello\";let b=\"omnix\";while i<200000{let s=a+\" \"+b;if s==\"hello omnix\"{c=c+1;}i=i+1;}print(c);}",
  "#include <stdio.h>\n#include <string.h>\nint main(){long c=0;char buf[64];const char*a=\"hello\";const char*b=\"omnix\";for(long i=0;i<200000;i++){snprintf(buf,sizeof buf,\"%s %s\",a,b);if(strcmp(buf,\"hello omnix\")==0)c++;}printf(\"%ld\\n\",c);}",
  "fn main(){let mut c=0;let a=\"hello\";let b=\"omnix\";for _ in 0..200000{let s=a.to_string()+\" \"+b;if s==\"hello omnix\"{c+=1;}}println!(\"{c}\");}"),
 "fib_recursive_24": (
  "fn fib(n:Int)->Int{if n<2{return n;}return fib(n-1)+fib(n-2);}fn main(){print(fib(24));}",
  "#include <stdio.h>\n#include <stdint.h>\n__attribute__((noinline)) int64_t fib(int64_t n){if(n<2)return n;return fib(n-1)+fib(n-2);}int main(){printf(\"%lld\\n\",(long long)fib(24));}",
  "#[inline(never)] fn fib(n:i64)->i64{if n<2{n}else{fib(n-1)+fib(n-2)}}fn main(){println!(\"{}\",fib(24));}"),
 "loop_hash_2m": (
  "fn main(){var x=0;var i=0;while i<2000000{x=(x*31+i)%1000000007;i=i+1;}print(x);}",
  "#include <stdio.h>\n#include <stdint.h>\nint main(){int64_t x=0;for(int64_t i=0;i<2000000;i++)x=(x*31+i)%1000000007;printf(\"%lld\\n\",(long long)x);}",
  "fn main(){let mut x:i64=0;let mut i:i64=0;while i<2000000{x=(x*31+i)%1000000007;i+=1;}println!(\"{x}\");}"),
 "function_calls_500k": (
  "fn add(a:Int,b:Int)->Int{return a+b;}fn main(){var x=0;var i=0;while i<500000{x=add(x,i%97);i=i+1;}print(x);}",
  "#include <stdio.h>\n#include <stdint.h>\n__attribute__((noinline)) int64_t add(int64_t a,int64_t b){return a+b;}int main(){int64_t x=0;for(int64_t i=0;i<500000;i++)x=add(x,i%97);printf(\"%lld\\n\",(long long)x);}",
  "#[inline(never)] fn add(a:i64,b:i64)->i64{a+b}fn main(){let mut x:i64=0;let mut i:i64=0;while i<500000{x=add(x,i%97);i+=1;}println!(\"{x}\");}"),
 "empty_main": (
  "fn main(){}",
  "int main(){return 0;}",
  "fn main(){}"),
}

RSS_HELPER = ("import resource,subprocess,sys;"
              "r=subprocess.run([sys.argv[1]],capture_output=True,text=True);"
              "assert r.returncode==0;"
              "print(resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)")

def build(cmd, path, src):
    path.write_text(src, encoding="utf-8")
    t = time.perf_counter()
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=300)
    assert r.returncode == 0, r.stderr
    return (time.perf_counter() - t) * 1000

def peak_rss_kb(exe, expected):
    vals = []
    for _ in range(3):
        r = subprocess.run([sys.executable, "-c", RSS_HELPER, str(exe)],
                           capture_output=True, text=True, timeout=120)
        assert r.returncode == 0, r.stderr
        vals.append(int(r.stdout.strip()))
    return statistics.median(vals), vals

def main():
    results = {"environment": {
        "platform": platform.platform(), "machine": platform.machine(),
        "python": sys.version.split()[0],
        "note": "whole-process wall ms incl startup, median of 7 interleaved "
                "rounds, output asserted every run; Omnix checks/contracts on, "
                "C gcc -O2, Rust rustc -O (overflow checks off); C map is "
                "hand-rolled open addressing, keys allocated on insert only"},
        "programs": {}}
    with tempfile.TemporaryDirectory() as td:
        td = Path(td)
        jobs = []  # (program, lang, exe)
        meta = {}
        for name, (omx, c, rs) in PROGRAMS.items():
            e = {}
            src, out = td / f"{name}.omx", td / f"{name}-omnix"
            e["omnix_compile_ms"] = build([str(OMNIX), "build", str(src), "-o", str(out)], src, omx)
            expected = subprocess.run([str(out)], capture_output=True, text=True).stdout
            e["expected_stdout"] = expected
            langs = [("omnix", out)]
            s, o = td / f"{name}.c", td / f"{name}-c"
            e["c_compile_ms"] = build(["gcc", "-O2", str(s), "-o", str(o)], s, c)
            langs.append(("c", o))
            s, o = td / f"{name}.rs", td / f"{name}-rust"
            e["rust_compile_ms"] = build([str(Path.home() / ".cargo/bin/rustc"), "-O", str(s), "-o", str(o)], s, rs)
            langs.append(("rust", o))
            meta[name] = (e, expected)
            for lang, exe in langs:
                jobs.append((name, lang, exe))
                e[lang] = {"binary_bytes": exe.stat().st_size}
            results["programs"][name] = e
        runs = {(n, l): [] for n, l, _ in jobs}
        for _ in range(7):
            for name, lang, exe in jobs:
                t = time.perf_counter()
                r = subprocess.run([str(exe)], capture_output=True, text=True, timeout=180)
                runs[(name, lang)].append((time.perf_counter() - t) * 1000)
                assert r.returncode == 0, r.stderr
                assert r.stdout == meta[name][1], (name, lang, r.stdout)
        for name, lang, exe in jobs:
            e = results["programs"][name][lang]
            e["ms_runs"] = runs[(name, lang)]
            e["ms_median"] = statistics.median(e["ms_runs"])
            e["ms_min"] = min(e["ms_runs"])
            rss, rss_runs = peak_rss_kb(exe, meta[name][1])
            e["peak_rss_kb_median"] = rss
            e["peak_rss_kb_runs"] = rss_runs
        for name in PROGRAMS:
            e = results["programs"][name]
            print(f"{name:24s} " + "  ".join(
                f"{l}={e[l]['ms_median']:.2f}ms/{e[l]['binary_bytes']}B/{e[l]['peak_rss_kb_median']}KiB"
                for l in ("omnix", "c", "rust")))
    out = ROOT / "benchmarks/g4/recovery-results.json"
    out.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
    print("wrote", out)

if __name__ == "__main__":
    main()
