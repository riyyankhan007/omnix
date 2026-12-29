#!/usr/bin/env python3
"""Extended G4 stress runner (>=10 minutes at default scale; this is
NOT the 1-hour stress). Phases, each with independently recomputed
checksum verification and RSS sampling (VmRSS from /proc, 1 s):

  bounded    examples/g4/stress_bounded.omx  bounded live, churn
  growing    stress_growing.omx              growing live per round, dropped
  pressure   stress_pressure.omx             300k-entry live map + churn
  nested     stress_nested.omx               recursion depth 60, deep roots
  gc_c       stress_gc.c                     cyclic rings, deep chain,
                                             interior roots, chunk release,
                                             pause stats, exhaustion traps

Writes benchmarks/g4/stress-recovery-results.json (updated after each
phase) and benchmarks/g4/stress-recovery.log (raw stdout).
--quick divides all phase sizes by 60 for a smoke run (~15 s).
"""
import json, platform, subprocess, sys, tempfile, threading, time
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from stress_memory import expected_values as bounded_expected  # noqa: E402

MOD = 1000000007
OMNIX = ROOT / "target/release/omnix-rs"

# Calibrated on this VM from the --quick run (see
# docs/G4-RECOVERY-PERF.md): bounded ~33k iter/s, growing ~7.3
# rounds/s, pressure ~13 rounds/s, nested ~24 reps/s, gc_c ~2.7
# s/scale; defaults target ~13-14 minutes total.
PHASES = [
    ("bounded", 6_000_000, "iterations"),
    ("growing", 1400, "rounds"),
    ("pressure", 3000, "rounds"),
    ("nested", 3600, "reps"),
    ("gc_c", 45, "scale"),
]

def expected_growing(rounds):
    c = 0
    for r in range(rounds):
        total = 200 * 499500
        mtotal = 50000 * 49999 // 2 + 50000 * r
        rnd = (total % MOD + mtotal % MOD + 58000 + 1178000 + 270000) % MOD
        c = (c * 31 + rnd) % MOD
    return c

def expected_pressure(rounds):
    # churn: 10 full periods of (i+r)%10000 regardless of r
    churn = 10 * sum((9 + len(str(k)) + 8) % 11 for k in range(10000))
    c = 0
    for r in range(rounds):
        spot = sum((r * 100 + j * 2999) % 300000 for j in range(100))
        tsum = sum((j * 3 + r) % 997 for j in range(50000))
        c = (c * 31 + churn + spot % MOD + tsum % MOD + 360000) % MOD
    return c

def _nest(d):
    total = 1000 * 999 // 2 + 1000 * d
    mtotal = d * (99 * 100 // 2)
    churn = sum((5 + len(str(d)) + 1 + len(str(i % 100))) % 5 for i in range(2000))
    here = (total + mtotal + churn + 1100) % MOD
    return here if d == 0 else (here + _nest(d - 1)) % MOD

def expected_nested(reps):
    n = _nest(60)
    c = 0
    for _ in range(reps):
        c = (c * 31 + n) % MOD
    return c

def expected_gc_c(scale):
    def mix(c, v):
        return (c * 31 + v) % MOD
    c = 0
    s = sum(r * 4096 + i for r in range(64) for i in range(4096))
    for _ in range(6 * scale):
        c = mix(c, s % MOD)
    s = 300000 * 299999 // 2
    for _ in range(4 * scale):
        c = mix(c, s % MOD)
    s = sum((i % 256) + ((i + 255) % 256) for i in range(8192))
    for _ in range(8 * scale):
        c = mix(c, s)
    s = sum(i % 256 for i in range(200000))
    for _ in range(3 * scale):
        c = mix(c, s % MOD)
    s = sum(i * 97 for i in range(0, 100000, 997))
    for _ in range(30 * scale):
        c = mix(c, s % MOD)
    c = mix(mix(c, 101), 101)
    return c

def parse_kv(stdout):
    out = {}
    for line in stdout.splitlines():
        for tok in line.split():
            if "=" in tok:
                k, _, v = tok.partition("=")
                out[k] = v
    return out

def run_phase(name, cmd, units, unit_name, verify, log):
    rss = []
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            text=True, encoding="utf-8")
    stop = threading.Event()
    def sample():
        while not stop.is_set():
            try:
                for line in Path(f"/proc/{proc.pid}/status").read_text().splitlines():
                    if line.startswith("VmRSS:"):
                        rss.append((round(time.time() - t0, 1),
                                    int(line.split()[1]) * 1024))
            except (FileNotFoundError, ProcessLookupError):
                break
            stop.wait(1.0)
    t0 = time.time()
    th = threading.Thread(target=sample, daemon=True)
    th.start()
    stdout, _ = proc.communicate()
    duration = time.time() - t0
    stop.set(); th.join(timeout=2)
    log.write(f"=== {name}: {' '.join(cmd)}\n{stdout}\n")
    log.flush()
    assert proc.returncode == 0, (name, proc.returncode, stdout[-2000:])
    kv = parse_kv(stdout)
    expected, ok = verify(kv)
    assert ok, (name, kv, expected)
    result = {
        "command": " ".join(cmd), "units": units, "unit_name": unit_name,
        "duration_s": duration, "throughput_per_s": units / duration,
        "rss_start_bytes": rss[0][1] if rss else None,
        "rss_max_bytes": max(v for _, v in rss) if rss else None,
        "rss_end_bytes": rss[-1][1] if rss else None,
        "rss_samples": rss,
        "stdout": stdout, "checksum_expected": expected,
        "checksum_verified": True,
    }
    print(f"{name:9s} {duration:7.1f}s {units/duration:10.1f} {unit_name}/s "
          f"rss_max={result['rss_max_bytes']/1048576:.1f}MiB checksum OK", flush=True)
    return result

def main():
    quick = "--quick" in sys.argv
    divisor = 60 if quick else 1
    results = {
        "started_at_utc": datetime.now(timezone.utc).isoformat(),
        "environment": {"platform": platform.platform(), "machine": platform.machine()},
        "note": "extended stress, at least 10 minutes at default scale; NOT a 1-hour run",
        "quick": quick, "phases": {}, "total_duration_s": 0,
    }
    out_json = ROOT / "benchmarks/g4/stress-recovery-results.json"
    log = open(ROOT / "benchmarks/g4/stress-recovery.log", "w", encoding="utf-8")
    with tempfile.TemporaryDirectory() as td:
        td = Path(td)
        exes = {}
        for name, src in [("bounded", ROOT / "examples/g4/stress_bounded.omx"),
                          ("growing", ROOT / "benchmarks/g4/stress_growing.omx"),
                          ("pressure", ROOT / "benchmarks/g4/stress_pressure.omx"),
                          ("nested", ROOT / "benchmarks/g4/stress_nested.omx")]:
            exe = td / name
            r = subprocess.run([str(OMNIX), "build", str(src), "-o", str(exe)],
                               capture_output=True, text=True)
            assert r.returncode == 0, r.stderr
            exes[name] = exe
        exe = td / "stress_gc"
        r = subprocess.run(["cc", "-std=c11", "-O2", "-w",
                            str(ROOT / "benchmarks/g4/stress_gc.c"),
                            "-o", str(exe), "-lm", "-pthread"],
                           capture_output=True, text=True)
        assert r.returncode == 0, r.stderr
        exes["gc_c"] = exe

        def verify_bounded(n):
            def f(kv):
                checksum, final_state = bounded_expected(n)
                return checksum, (int(kv["checksum"]) == checksum
                                  and int(kv["final_state"]) == final_state
                                  and kv["shared_len"] == "32"
                                  and kv["table_len"] == "64")
            return f
        verifiers = {
            "bounded": lambda n: verify_bounded(n),
            "growing": lambda n: (lambda kv: (expected_growing(n),
                                              int(kv["checksum"]) == expected_growing(n))),
            "pressure": lambda n: (lambda kv: (expected_pressure(n),
                                               int(kv["checksum"]) == expected_pressure(n)
                                               and kv["live_map_len"] == "300000")),
            "nested": lambda n: (lambda kv: (expected_nested(n),
                                             int(kv["checksum"]) == expected_nested(n))),
            "gc_c": lambda n: (lambda kv: (expected_gc_c(n),
                                           int(kv["checksum"]) == expected_gc_c(n))),
        }
        for name, units, unit_name in PHASES:
            n = max(1, units // divisor)
            results["phases"][name] = run_phase(
                name, [str(exes[name]), str(n)], n, unit_name,
                verifiers[name](n), log)
            results["total_duration_s"] = sum(
                p["duration_s"] for p in results["phases"].values())
            out_json.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
    log.close()
    print(f"total {results['total_duration_s']:.1f}s "
          f"({results['total_duration_s']/60:.2f} min) -> {out_json}")

if __name__ == "__main__":
    main()
