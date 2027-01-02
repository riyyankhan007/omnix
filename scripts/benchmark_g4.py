#!/usr/bin/env python3
"""G4 collection/string benchmark: Omnix native vs C/Rust/Python (Java/Go
when toolchains present, else NOT_VERIFIED). Same algorithm/N, output
asserted, whole-process wall median of 7, raw runs in
benchmarks/g4/results.json. Omnix checks on; C/Rust -O2."""
import json, os, platform, shutil, statistics, subprocess, sys, tempfile, time
from pathlib import Path
ROOT=Path(__file__).resolve().parent.parent
EXE=".exe" if os.name=="nt" else ""
OMNIX=ROOT/"target/release"/("omnix-rs"+EXE)
PROGRAMS={
 "list_sort_sum_100k":(
  "fn main(){var xs:ListInt=[];for i in range(0,100000){push_int(xs,100000-i);}sort_int(xs);var t=0;for x in xs{t=t+x;}print(t);print(xs[50000]);}",
  "#include <stdio.h>\n#include <stdlib.h>\nint cmp(const void*a,const void*b){long long x=*(long long*)a,y=*(long long*)b;return (x>y)-(x<y);}int main(){int n=100000;long long*x=malloc(n*8);for(int i=0;i<n;i++)x[i]=n-i;qsort(x,n,8,cmp);long long t=0;for(int i=0;i<n;i++)t+=x[i];printf(\"%lld\\n%lld\\n\",t,x[50000]);}",
  "fn main(){let mut xs:Vec<i64>=(0..100000).map(|i|100000-i).collect();xs.sort();let t:i64=xs.iter().sum();println!(\"{t}\");println!(\"{}\",xs[50000]);}",
  "xs=list(range(100000,0,-1));xs.sort();print(sum(xs));print(xs[50000])"),
 "map_put_get_50k":(
  "fn main(){var m=map_string_int();for i in range(0,50000){map_put(m,int_to_string(i),i*2);}var t=0;for i in range(0,50000){match map_get(m,int_to_string(i)){Some(v)=>{t=t+v;}None=>{print(\"missing\");}}}print(t);}",
  None,
  "use std::collections::HashMap;fn main(){let mut m=HashMap::new();for i in 0..50000i64{m.insert(i.to_string(),i*2);}let mut t=0i64;for i in 0..50000i64{t+=m[&i.to_string()];}println!(\"{t}\");}",
  "m={str(i):i*2 for i in range(50000)};print(sum(m[str(i)] for i in range(50000)))"),
 "string_concat_eq_200k":(
  "fn main(){var c=0;var i=0;while i<200000{let s=\"hello\"+\" \"+\"omnix\";if s==\"hello omnix\"{c=c+1;}i=i+1;}print(c);}",
  "#include <stdio.h>\n#include <string.h>\nint main(){long c=0;char buf[64];for(long i=0;i<200000;i++){snprintf(buf,sizeof buf,\"%s %s\",\"hello\",\"omnix\");if(strcmp(buf,\"hello omnix\")==0)c++;}printf(\"%ld\\n\",c);}",
  "fn main(){let mut c=0;for _ in 0..200000{let s=\"hello\".to_string()+\" \"+\"omnix\";if s==\"hello omnix\"{c+=1;}}println!(\"{c}\");}",
  "c=0\nfor i in range(200000):\n s='hello'+' '+'omnix'\n if s=='hello omnix': c+=1\nprint(c)"),
}
def timed(cmd,expected):
 runs=[]
 for _ in range(7):
  t=time.perf_counter();r=subprocess.run(cmd,capture_output=True,text=True,encoding="utf-8",timeout=180)
  runs.append((time.perf_counter()-t)*1000)
  assert r.returncode==0,r.stderr;assert r.stdout==expected,(cmd,r.stdout,expected)
 return runs
def build(cmd,path,src):
 path.write_text(src,encoding="utf-8");t=time.perf_counter()
 r=subprocess.run(cmd,capture_output=True,text=True,encoding="utf-8",timeout=300)
 assert r.returncode==0,r.stderr;return (time.perf_counter()-t)*1000
def main():
 results={"environment":{"platform":platform.platform(),"machine":platform.machine(),"python":sys.version.split()[0],
  "java":shutil.which("java") or "NOT_VERIFIED (no java toolchain)","go":shutil.which("go") or "NOT_VERIFIED (no go toolchain)",
  "note":"whole-process wall ms incl startup, median of 7, output asserted; C map omitted (no std hashmap, not equivalent)"},"programs":{}}
 with tempfile.TemporaryDirectory() as td:
  td=Path(td)
  for name,(omx,c,rs,py) in PROGRAMS.items():
   e={};src=td/f"{name}.omx";out=td/f"{name}-omnix{EXE}"
   e["omnix_compile_ms"]=build([str(OMNIX),"build",str(src),"-o",str(out)],src,omx)
   expected=subprocess.run([str(out)],capture_output=True,text=True,encoding="utf-8").stdout
   e["expected_stdout"]=expected;langs=[("omnix",[str(out)],out)]
   if c:
    s,o=td/f"{name}.c",td/f"{name}-c{EXE}";e["c_compile_ms"]=build(["gcc","-O2",str(s),"-o",str(o)],s,c);langs.append(("c",[str(o)],o))
   else:e["c"]="NOT_VERIFIED (no equivalent std hashmap in C)"
   s,o=td/f"{name}.rs",td/f"{name}-rust{EXE}";e["rust_compile_ms"]=build([str(Path.home()/".cargo/bin/rustc"),"-O",str(s),"-o",str(o)],s,rs);langs.append(("rust",[str(o)],o))
   s=td/f"{name}.py";s.write_text(py,encoding="utf-8");langs.append(("python",[sys.executable,str(s)],None))
   for lang,cmd,exe in langs:
    runs=timed(cmd,expected)
    e[lang]={"ms_runs":runs,"ms_median":statistics.median(runs),"binary_bytes":exe.stat().st_size if exe else None}
   results["programs"][name]=e
   print(name," ".join(f"{l}={e[l]['ms_median']:.2f}ms" for l,_,_ in langs))
 out=ROOT/"benchmarks/g4/results.json";out.parent.mkdir(parents=True,exist_ok=True)
 out.write_text(json.dumps(results,indent=2)+"\n",encoding="utf-8");print("wrote",out)
if __name__=="__main__":main()
