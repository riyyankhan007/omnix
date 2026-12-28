#!/usr/bin/env python3
"""G4 differential: Python oracle vs Rust MIR vs native executable.
Cases: examples/g4 demos + inline feature/boundary/malformed cases.
Compares stdout + success/trap code exactly. Exit 1 on mismatch."""
import os, re, subprocess, sys, tempfile
from pathlib import Path
ROOT = Path(__file__).resolve().parent.parent
EXE = ".exe" if os.name == "nt" else ""
RUST = ROOT / "target" / "debug" / ("omnix-rs" + EXE)
CASES = [
 ("list-map", 'fn main(){var xs=[3,1,2];push_int(xs,4);sort_int(xs);print(xs);var m=map_string_int();map_put(m,"b",2);map_put(m,"a",1);print(map_keys(m));}'),
 ("record-enum", 'struct S{name:String,score:Int} enum Sh{Circle(Float),Empty} fn main(){var s=S{name:"E",score:1};s.score=2;print(s);let sh=Sh.Empty;match sh{Circle(r)=>{print(r);}Empty=>{print("empty");}}}'),
 ("option-result", 'fn main(){let r:ResultInt=Err("bad");match r{Ok(v)=>{print(v);}Err(e)=>{print(e);}}let x:OptionString=None;print(x);}'),
 ("uint-overflow", 'fn main(){print(18446744073709551615u + 1u);}'),
 ("float-nan", 'fn main(){let z=0.0/0.0;print(z);print(z==z);print(1.0/0.0);}'),
 ("bounds", 'fn main(){let xs=[1];print(xs[5]);}'),
 ("for-break", 'fn main(){var t=0;for i in range(0,100){if i==5{break;}t=t+i;}print(t);}'),
 ("string-unicode", 'fn main(){let s="héllo";print(string_len(s));print(string_bytes(s));print(s[1]);}'),
 ("match-expr", 'fn main(){let x:OptionInt=Some(41);let y=match x{Some(v)=>v+1,None=>0};print(y);}'),
 ("array", 'fn main(){let xs:Array<Int,3>=[1,2,3];print(xs[2]);for x in xs{print(x);}}'),
 ("alias", 'fn main(){var a=[1];var b=a;push_int(b,2);print(a);}'),
 ("malformed-nonexhaustive", 'fn main(){let x:OptionInt=None;match x{Some(v)=>{print(v);}}}'),
 ("contract-ok", 'fn abs(x:Int)->Int requires x!=-9223372036854775808 ensures result>=0 { if x>=0 { return x; } return -x; } fn main(){print(abs(-5));assert(1<2);}'),
 ("contract-requires-fail", 'fn f(x:Int)->Int requires x>0 { return x; } fn main(){print(f(0));}'),
 ("contract-ensures-old-fail", 'fn f(x:Int)->Int ensures result>old(x) { return x; } fn main(){print(f(1));}'),
 ("contract-assert-fail", 'fn main(){assert(1>2);}'),
 ("contract-impure", 'fn g()->Bool{print("x");return true;} fn f(x:Int)->Int requires g() { return x; } fn main(){print(f(1));}'),
 ("malformed-type", 'fn main(){let xs=[1,"a"];print(xs);}'),
]
def run(cmd, cwd):
    env={**os.environ,"PYTHONIOENCODING":"utf-8"}
    r=subprocess.run(cmd,capture_output=True,text=True,encoding="utf-8",timeout=60,cwd=cwd,env=env)
    m=re.search(r"(OMX-[A-Z]+-\d+)",r.stderr)
    return (r.returncode==0,r.stdout,m.group(1) if r.returncode else None)
def main():
    cases=[(p.stem,p.read_bytes()) for p in sorted((ROOT/"examples/g4").glob("*.omx")) if p.stem!="stress_bounded"]  # long-running stress, verified by scripts/stress_memory.py
    cases+=[(n,s.encode()) for n,s in CASES]
    failures=[]
    with tempfile.TemporaryDirectory() as td:
        for name,src in cases:
            d=Path(td)/name; d.mkdir()
            path=d/"case.omx"; path.write_bytes(src)
            env=dict(os.environ); env["PYTHONPATH"]=str(ROOT)
            r=subprocess.run([sys.executable,"-m","omnix","run",str(path)],capture_output=True,text=True,encoding="utf-8",timeout=60,cwd=d,env={**env,"PYTHONIOENCODING":"utf-8"})
            m=re.search(r"(OMX-[A-Z]+-\d+)",r.stderr)
            py=(r.returncode==0,r.stdout,(m.group(1) if m else r.stderr[:120]) if r.returncode else None)
            rs=run([str(RUST),"run",str(path)],d)
            if py!=rs:
                failures.append((name,f"oracle={py!r} mir={rs!r}")); continue
            out=d/("prog"+EXE)
            b=subprocess.run([str(RUST),"build",str(path),"-o",str(out)],capture_output=True,text=True,encoding="utf-8",timeout=60,cwd=d)
            chk=subprocess.run([str(RUST),"check",str(path)],capture_output=True,text=True,encoding="utf-8",timeout=60,cwd=d)
            if chk.returncode!=0:
                if b.returncode==0: failures.append((name,"native build succeeded for compile-fail"))
                continue
            if b.returncode!=0:
                failures.append((name,f"native build failed {b.stderr[:200]}")); continue
            na=run([str(out)],d)
            if na!=py: failures.append((name,f"native={na!r} oracle={py!r}"))
    for n,m in failures: print(f"MISMATCH {n}: {m}")
    print(f"{len(cases)-len(failures)}/{len(cases)} G4 differential cases match (oracle=MIR=native)")
    return 1 if failures else 0
if __name__=="__main__": sys.exit(main())
