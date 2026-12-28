import argparse, json
from pathlib import Path
import sys
from . import __version__, compile_source, run, OmnixError
from .g1 import Limits, check_source_limits, effect_summary, make_evidence

def main():
    p=argparse.ArgumentParser(prog="omnix")
    p.add_argument("--version",action="version",version=__version__)
    p.add_argument("command",choices=["check","run"])
    p.add_argument("file",type=Path)
    p.add_argument("--steps",type=int,default=1_000_000)
    p.add_argument("--json",action="store_true",help="machine-readable diagnostics/result (AGENT-03)")
    p.add_argument("--max-source-bytes",type=int,default=None)
    a=p.parse_args()
    if a.steps<=0: p.error("--steps must be positive")
    limits=Limits(max_source_bytes=a.max_source_bytes) if a.max_source_bytes else Limits()
    try:
        raw=a.file.read_bytes()
        if a.command=="check":
            compile_source(raw,limits=limits)
            source=raw.decode("utf-8")
            if a.json:
                print(json.dumps({"schema_version":1,"ok":True,
                    "stats":check_source_limits(source,limits),
                    "effects":effect_summary(source),
                    "evidence":json.loads(make_evidence(
                        {"source":raw,"version":__version__}).to_json())},
                    sort_keys=True))
            else: print("OK")
        else: run(raw,steps=a.steps,limits=limits)
    except OmnixError as e:
        if a.json and e.diagnostic is not None:
            print(e.diagnostic.to_json(),file=sys.stderr)
        else:
            print(f"{a.file}: {e}",file=sys.stderr)
        return 1
    except (OSError,UnicodeError,RecursionError) as e:
        print(f"{a.file}: {e}",file=sys.stderr); return 1
    return 0

if __name__=="__main__": sys.exit(main())
