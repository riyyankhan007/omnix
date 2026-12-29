#!/usr/bin/env python3
"""Actual-Omnix G5 benchmarks: compile omnix/*.omx with omnix-rs build,
run the native binaries, and compare against matched prototype tiers
(tiers.c) running the same algorithmic work with the same checksum.

Median of 5 fresh processes per cell, reps interleaved across
strategies so shared-machine load hits every cell; peak RSS polled from
/proc/<pid>/status VmHWM (ru_maxrss in this sandbox has a ~11 MiB
floor even for /bin/true, so it is not used). Also records omnix-rs build time
(median of 3) and native binary size. Writes OMNIX_RESULTS.md and
omnix_results.json. Asserts checksum equality across every cell of a
workload; a mismatch fails the run rather than printing a table.
"""
import hashlib, json, os, pathlib, platform, statistics, subprocess, sys, tempfile, time

HERE = pathlib.Path(__file__).resolve().parent
OMNIX_RS = os.environ.get(
    "OMNIX_RS", str(HERE.parents[1] / "target" / "release" / "omnix-rs"))
REPS = 5

# workload -> tiers to run in tiers.c ("omnix-g4" is the real compiler)
WORKLOADS = {
    "churn_list":   ["stack", "region", "owned", "rc", "gc"],
    "request":      ["stack", "region", "owned", "rc", "gc"],
    "share":        ["gc", "rc", "arc", "clone"],
    "live_churn":   ["hybrid", "region", "owned", "rc", "gc"],
    "string_churn": ["stack", "region", "owned", "rc", "gc"],
    "record_churn": ["stack", "region", "owned", "rc", "gc"],
    "request_map":  [],  # Omnix-only: no honest matched C tier (see .omx)
}

def run_once(argv):
    """One fresh process; return ms, peak RSS MiB, stdout."""
    if True:
        t0 = time.perf_counter()
        proc = subprocess.Popen(argv, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, text=True)
        peak_kib = 0
        while proc.poll() is None:
            try:
                for line in open(f"/proc/{proc.pid}/status"):
                    if line.startswith("VmHWM:"):
                        peak_kib = max(peak_kib, int(line.split()[1]))
            except FileNotFoundError:
                break
            time.sleep(0.0005)
        stdout, stderr = proc.communicate()
        ms = (time.perf_counter() - t0) * 1000
        assert proc.returncode == 0, f"{argv} failed: {stderr}"
        return ms, peak_kib / 1024, stdout.strip()

def main():
    if not pathlib.Path(OMNIX_RS).exists():
        print(f"omnix-rs not found at {OMNIX_RS}; set OMNIX_RS"); return 2
    version = subprocess.run([OMNIX_RS, "--version"], capture_output=True, text=True).stdout.strip()
    compiler_sha = hashlib.sha256(pathlib.Path(OMNIX_RS).read_bytes()).hexdigest()[:16]
    rows, builds = [], {}
    with tempfile.TemporaryDirectory() as td:
        td = pathlib.Path(td)
        tiers = td / "tiers"
        subprocess.run(["cc", "-O2", "-o", str(tiers), str(HERE / "tiers.c")],
                       check=True, capture_output=True, text=True)
        for workload, tier_names in WORKLOADS.items():
            src = HERE / "omnix" / f"{workload}.omx"
            exe = td / workload
            build_times = []
            for _ in range(3):
                t0 = time.perf_counter()
                b = subprocess.run([OMNIX_RS, "build", str(src), "-o", str(exe)],
                                   capture_output=True, text=True)
                build_times.append((time.perf_counter() - t0) * 1000)
                assert b.returncode == 0, f"build {workload}: {b.stderr}"
            builds[workload] = {"build_ms_median": round(statistics.median(build_times), 1),
                                "binary_bytes": exe.stat().st_size}
            cells = [("omnix-g4 (actual)", [str(exe)])] + [
                (f"tier:{t}", [str(tiers), workload, t]) for t in tier_names]
            samples = {name: [] for name, _ in cells}
            checksum = None
            for _ in range(REPS):  # interleaved: load hits every cell
                for name, argv in cells:
                    ms, rss, out = run_once(argv)
                    if checksum is None:
                        checksum = out
                    assert out == checksum, (
                        f"checksum mismatch {workload}/{name}: {out} != {checksum}")
                    samples[name].append((ms, rss))
            for name, _ in cells:
                rows.append({"workload": workload, "strategy": name,
                             "median_ms": round(statistics.median(
                                 m for m, _ in samples[name]), 2),
                             "peak_rss_mib": (round(statistics.median(
                                 r for _, r in samples[name]), 1)
                                 if statistics.median(r for _, r in samples[name]) >= 0.5
                                 else None),  # too short to poll VmHWM
                             "checksum": checksum})
            print(f"{workload}: checksum {checksum} ok", flush=True)

    lines = [
        "# G5 spike: actual Omnix compiler benchmarks vs prototype tiers",
        "",
        f"{platform.platform()}; compiler `{version}` sha256:{compiler_sha} "
        f"(prebuilt target/release binary, not rebuilt by this script); "
        f"tiers.c `cc -O2`. Median of {REPS} fresh processes; peak RSS = "
        "VmHWM polled from /proc (ru_maxrss has an ~11 MiB floor in this sandbox). Checksums asserted identical across all cells of a workload.",
        "",
        "Reading: `omnix-g4 (actual)` is the real G4 compiler+runtime "
        "(conservative GC, aliasing). `tier:*` rows are hand-written C "
        "upper bounds for a future compiler that could prove the tier "
        "(see tiers.c honesty notes: one block vs Omnix container+impl, "
        "no bounds checks, exact GC roots favour the gc tier). The gap "
        "is therefore *headroom if analysis succeeds*, not a promised "
        "speedup. `share` is the counter-case where aliasing wins: "
        "within tiers, pointer-copy (gc) vs rc/arc/clone is the memory "
        "signal; the omnix-g4 share row also carries native loop/call "
        "overhead, so its ratio to tier:gc is not a memory effect. "
        "*n/a RSS: cell too short to poll VmHWM reliably.",
        "",
        "| workload | strategy | median ms | peak RSS MiB | vs omnix-g4 |",
        "|---|---|---:|---:|---:|",
    ]
    base = {r["workload"]: r["median_ms"] for r in rows if r["strategy"].startswith("omnix")}
    for r in rows:
        ratio = base[r["workload"]] / r["median_ms"] if r["median_ms"] else 0
        rss = r['peak_rss_mib'] if r['peak_rss_mib'] is not None else "n/a*"
        lines.append(f"| {r['workload']} | {r['strategy']} | {r['median_ms']} | "
                     f"{rss} | {ratio:.2f}x |")
    lines += ["", "## Compiler build cost (omnix-rs build, median of 3)", "",
              "| program | build ms | native binary bytes |", "|---|---:|---:|"]
    for w, b in builds.items():
        lines.append(f"| omnix/{w}.omx | {b['build_ms_median']} | {b['binary_bytes']} |")
    lines.append("")
    (HERE / "OMNIX_RESULTS.md").write_text("\n".join(lines))
    (HERE / "omnix_results.json").write_text(json.dumps(
        {"compiler": version, "compiler_sha256_16": compiler_sha,
         "platform": platform.platform(), "reps": REPS,
         "rows": rows, "builds": builds}, indent=2))
    print("\n".join(lines))
    return 0

if __name__ == "__main__":
    sys.exit(main())
