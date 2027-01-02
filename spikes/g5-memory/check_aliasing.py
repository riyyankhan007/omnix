#!/usr/bin/env python3
"""Executable compatibility evidence for ADR 0004 section 7.

Compiles each aliasing/*.omx with the actual G4 compiler
(omnix-rs build), runs it natively, and asserts the G4 (aliasing)
output. The value-semantics column is the *predicted* output under
the proposed G5 value/COW model -- it is not implemented, and this
script does not claim otherwise. Its purpose: prove which concrete
programs change meaning, and whether the change is silent (same
program, different answer) or loud (compile error under
borrow-by-default), before any founder decision to break semantics.
"""
import os, pathlib, subprocess, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent
OMNIX_RS = os.environ.get(
    "OMNIX_RS", str(HERE.parents[1] / "target" / "release" / "omnix-rs"))

# file -> (G4 output lines, predicted value-semantics outcome, class)
CASES = {
    "01_list_alias_push.omx":      (["4"], "3", "SILENT"),
    "02_param_mutation.omx":       (["4"], "compile error (borrowed param mutated) unless inout", "LOUD"),
    "03_record_alias_field.omx":   (["42"], "1", "SILENT"),
    "04_map_alias_put.omx":        (["1"], "0", "SILENT"),
    "05_nested_list_in_record.omx":(["3"], "2", "SILENT"),
    "06_sort_through_alias.omx":   (["1"], "3", "SILENT"),
    "07_returned_alias.omx":       (["3"], "2 or move/borrow diagnostic", "SILENT/LOUD"),
    "08_two_names_one_buffer.omx": (["7", "5", "32"], "0, 0, 31", "SILENT"),
    "09_string_rebind.omx":        (["hello"], "hello", "NO BREAK"),
    "10_let_alias_mutates.omx":    (["2"], "1 (COW) or compile error (deep let)", "SILENT/LOUD"),
}

def main():
    if not pathlib.Path(OMNIX_RS).exists():
        print(f"omnix-rs not found at {OMNIX_RS}; set OMNIX_RS"); return 2
    ok = True
    print(f"{'case':36s} {'G4 actual':14s} {'value-semantics (predicted)':52s} class")
    with tempfile.TemporaryDirectory() as td:
        for name, (g4, predicted, cls) in CASES.items():
            exe = str(pathlib.Path(td) / name.replace(".omx", ""))
            build = subprocess.run([OMNIX_RS, "build", str(HERE / "aliasing" / name),
                                    "-o", exe], capture_output=True, text=True)
            if build.returncode != 0:
                print(f"{name:36s} BUILD FAILED: {build.stderr.strip()}"); ok = False; continue
            run = subprocess.run([exe], capture_output=True, text=True)
            got = run.stdout.strip().splitlines()
            status = "ok" if got == g4 else f"MISMATCH got={got} want={g4}"
            if got != g4: ok = False
            print(f"{name:36s} {','.join(got):14s} {predicted:52s} {cls} [{status}]")
    silent = sum(1 for v in CASES.values() if v[2].startswith("SILENT"))
    print(f"\n{len(CASES)} cases: {silent} silent-or-possibly-silent, "
          f"1 loud, 1 no-break. G4 outputs verified natively: {'ALL PASS' if ok else 'FAILURES'}")
    return 0 if ok else 1

if __name__ == "__main__":
    sys.exit(main())
