#!/usr/bin/env python3
"""Compile bench.c, run each (workload,strategy) in a fresh process x5,
report median ms + peak RSS. Writes results.json + RESULTS.md."""
import json, platform, statistics, subprocess, sys
from pathlib import Path
HERE = Path(__file__).parent
MATRIX = [
    ("churn", 2_000_000, ["current","stack","owned","region","rc"]),
    ("tree", 200_000, ["current","owned","region"]),          # x20 reps inside
    ("request", 20_000, ["current","region","owned","rc"]),   # x200 allocs each
    ("share", 5_000_000, ["current","rc","arc","clone"]),
    ("cycle", 20_000, ["current","rc","selgc","region"]),     # x10 reps, 2-cycles
    ("live", 2_000_000, ["current","hybrid","region"]),       # 200k live + churn
]
def main():
    subprocess.run(["cc","-O2","-std=c11","-o",str(HERE/"bench"),str(HERE/"bench.c")],check=True)
    rows=[]
    for w,n,strats in MATRIX:
        checks=set()
        for s in strats:
            runs=[]
            for _ in range(5):
                out=subprocess.run([str(HERE/"bench"),w,s,str(n)],capture_output=True,text=True,check=True).stdout
                runs.append(json.loads(out))
            checks.add(runs[0]["checksum"])
            rows.append({"workload":w,"strategy":s,"n":n,
                "ms_median":round(statistics.median(r["ms"] for r in runs),2),
                "ms_runs":[round(r["ms"],2) for r in runs],
                "peak_rss_mib":round(max(r["peak_rss_kib"] for r in runs)/1024,1),
                "allocs":runs[0]["allocs"],"collections":runs[0]["collections"],
                "leaked_bytes":runs[0]["leaked_bytes"],"checksum":runs[0]["checksum"]})
            print(rows[-1])
        assert len(checks)==1, f"checksum mismatch in {w}: {checks}"
    meta={"platform":platform.platform(),"machine":platform.machine(),
          "note":"hand-specialised C upper bounds; compiler analysis not implemented; "
                 "current replica scans explicit roots (favours current); median of 5, fresh process each"}
    (HERE/"results.json").write_text(json.dumps({"environment":meta,"rows":rows},indent=2))
    lines=["# G5 memory spike results","",meta["platform"],"",meta["note"],"",
           "| workload | strategy | median ms | peak RSS MiB | allocs | collections | leaked B |",
           "|---|---|---:|---:|---:|---:|---:|"]
    for r in rows:
        lines.append(f"| {r['workload']} | {r['strategy']} | {r['ms_median']} | {r['peak_rss_mib']} | {r['allocs']} | {r['collections']} | {r['leaked_bytes']} |")
    (HERE/"RESULTS.md").write_text("\n".join(lines)+"\n")
    print("checksums agree per workload; wrote results.json + RESULTS.md")
if __name__=="__main__": main()
