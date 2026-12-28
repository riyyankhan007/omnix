import argparse
from pathlib import Path
import sys
from . import __version__, compile_source, run, OmnixError

def main():
    p=argparse.ArgumentParser(prog="omnix")
    p.add_argument("--version",action="version",version=__version__)
    p.add_argument("command",choices=["check","run"])
    p.add_argument("file",type=Path)
    p.add_argument("--steps",type=int,default=1_000_000)
    a=p.parse_args()
    if a.steps<=0: p.error("--steps must be positive")
    try:
        source=a.file.read_text(encoding="utf-8")
        if a.command=="check":
            compile_source(source); print("OK")
        else: run(source,steps=a.steps)
    except (OmnixError,OSError,UnicodeError,RecursionError) as e:
        print(f"{a.file}: {e}",file=sys.stderr); return 1
    return 0

if __name__=="__main__": sys.exit(main())
