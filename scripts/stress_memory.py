#!/usr/bin/env python3
"""Bounded-live-data memory stress harness for Omnix G4.

Compiles examples/g4/stress_bounded.omx with the existing native
compiler, runs the executable, samples its RSS from /proc/<pid>/status
(VmRSS, plus VmHWM peak) every --interval seconds for up to --duration
seconds (default 3600 = 1 hour), and writes:

  benchmarks/g4/stress-results.json   samples + summary + verification
  benchmarks/g4/stress-rss.svg        RSS-over-time graph

The stress program's live data is constant (32-element list, 64-entry
map, scalars) while it churns discarded strings/collections, so RSS
should stay flat once allocation reclamation works; an arena that
retains until exit grows roughly linearly (measured ~17 KB/iteration,
~43k iterations/second, on the G4 build VM before the fix).

If the program finishes within --duration, its printed checksum and
final_state are verified against an independent Python recomputation
(expected_values below mirrors stress_bounded.omx -- keep in sync).
If --duration elapses first (the default 1-hour run against the
program's >1-hour default iteration count), the process is terminated,
checksum verification is reported as null (no output was produced),
and the RSS samples are the result.

Examples:
  # Full 1-hour stress (program default iterations, sample every 5s):
  python3 scripts/stress_memory.py

  # Short smoke test that completes and verifies the checksum:
  python3 scripts/stress_memory.py --duration 30 --interval 0.2 \
      --iterations 20000

Exit codes: 0 = completed with checksum verified, or ran the full
requested duration with RSS samples collected; 1 = crash, checksum
mismatch, or no RSS samples; 2 = compile/setup failure. JSON and SVG
are written in all cases where the output paths are writable.
"""
import argparse
import hashlib
import json
import os
import platform
import statistics
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parent.parent
EXE_SUFFIX = ".exe" if os.name == "nt" else ""
DEFAULT_SOURCE = ROOT / "examples" / "g4" / "stress_bounded.omx"
DEFAULT_JSON = ROOT / "benchmarks" / "g4" / "stress-results.json"
DEFAULT_SVG = ROOT / "benchmarks" / "g4" / "stress-rss.svg"


def expected_values(iterations):
    """Independent Python mirror of stress_bounded.omx.

    Returns (checksum, final_state). Per iteration i (0-based):
      mix(i)            = ((i % 100000) * 1103515245 + 12345) % 1000003
      string_churn(i)   = 3 * slen + 34, where
                          slen = digits(i % 1000) + 1 + 352
                          (slen + 33 split parts + slen upper
                           + slen popped + 1 remaining in tmp)
      collection_churn  = removed + (i % 1000) + (i % 251) + (i % 97)
                          + sum((i + j) % 13 for j in range(16)) + 32 + 64
                          where removed is the previous table[i % 64]
                          (initially the slot index itself)
      checksum          = (checksum * 31 + contribution) % 1000000007
    final_state is sum(shared) + sum(table) after the loop; shared[k]
    holds (last i < iterations with i % 32 == k) % 97, or k if none.
    """
    string_part = [3 * (len(str(m)) + 1 + 352) + 34 for m in range(1000)]
    tmp_sum = [sum((r + j) % 13 for j in range(16)) for r in range(13)]
    table = list(range(64))
    checksum = 0
    for i in range(iterations):
        slot = i % 64
        removed = table[slot]
        table[slot] = i % 1000
        contribution = (
            ((i % 100000) * 1103515245 + 12345) % 1000003
            + string_part[i % 1000]
            + removed
            + (i % 1000)
            + (i % 251)
            + (i % 97)
            + tmp_sum[i % 13]
            + 96  # len(shared) 32 + len(table) 64
        )
        checksum = (checksum * 31 + contribution) % 1000000007
    shared_sum = 0
    for k in range(32):
        if k < iterations:
            last_i = k + 32 * ((iterations - 1 - k) // 32)
            shared_sum += last_i % 97
        else:
            shared_sum += k
    return checksum, shared_sum + sum(table)


def read_rss(pid):
    """(rss_bytes, vmhwm_bytes) from /proc/<pid>/status, or (None, None)."""
    rss = hwm = None
    try:
        with open(f"/proc/{pid}/status", encoding="utf-8") as fh:
            for line in fh:
                if line.startswith("VmRSS:"):
                    rss = int(line.split()[1]) * 1024
                elif line.startswith("VmHWM:"):
                    hwm = int(line.split()[1]) * 1024
    except (OSError, ValueError, IndexError):
        return None, None
    return rss, hwm


def parse_output(stdout):
    fields = {}
    for line in stdout.splitlines():
        if "=" in line:
            key, _, value = line.partition("=")
            try:
                fields[key.strip()] = int(value.strip())
            except ValueError:
                fields[key.strip()] = value.strip()
    return fields


def summarize(samples):
    if not samples:
        return {"sample_count": 0}
    rss = [s["rss_bytes"] for s in samples]
    summary = {
        "sample_count": len(samples),
        "rss_first_bytes": rss[0],
        "rss_last_bytes": rss[-1],
        "rss_min_bytes": min(rss),
        "rss_max_bytes": max(rss),
        "rss_mean_bytes": statistics.fmean(rss),
        "rss_median_bytes": statistics.median(rss),
        "rss_growth_bytes": rss[-1] - rss[0],
        "vmhwm_max_bytes": max(
            (s["vmhwm_bytes"] for s in samples if s["vmhwm_bytes"]), default=None
        ),
    }
    # Least-squares slope of RSS vs elapsed time (bytes/second).
    if len(samples) >= 2:
        xs = [s["t_s"] for s in samples]
        mx, my = statistics.fmean(xs), statistics.fmean(rss)
        denom = sum((x - mx) ** 2 for x in xs)
        summary["rss_slope_bytes_per_s"] = (
            sum((x - mx) * (y - my) for x, y in zip(xs, rss)) / denom
            if denom
            else None
        )
    # Heuristic only (not a pass/fail gate): median RSS of the last
    # quartile of samples vs the first quartile. Allocator warm-up can
    # move the early quartile, so treat ratios near 1 as "flat" and
    # large ratios as growth; the raw samples are the evidence.
    if len(samples) >= 8:
        q = len(rss) // 4
        first_q = statistics.median(rss[:q])
        last_q = statistics.median(rss[-q:])
        summary["rss_first_quartile_median_bytes"] = first_q
        summary["rss_last_quartile_median_bytes"] = last_q
        summary["rss_quartile_median_ratio"] = (
            last_q / first_q if first_q else None
        )
    return summary


def write_svg(path, samples, title, subtitle):
    width, height = 960, 540
    left, right, top, bottom = 90, 30, 70, 70
    plot_w, plot_h = width - left - right, height - top - bottom
    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" '
        f'height="{height}" viewBox="0 0 {width} {height}">',
        '<rect width="100%" height="100%" fill="#ffffff"/>',
        f'<text x="{width // 2}" y="32" text-anchor="middle" '
        f'font-family="sans-serif" font-size="18" fill="#111111">'
        f"{escape(title)}</text>",
        f'<text x="{width // 2}" y="54" text-anchor="middle" '
        f'font-family="sans-serif" font-size="12" fill="#555555">'
        f"{escape(subtitle)}</text>",
    ]
    if not samples:
        parts.append(
            f'<text x="{width // 2}" y="{height // 2}" text-anchor="middle" '
            f'font-family="sans-serif" font-size="14" fill="#aa0000">'
            f"no RSS samples collected</text>"
        )
        parts.append("</svg>")
        path.write_text("\n".join(parts, encoding="utf-8") + "\n", encoding="utf-8")
        return
    t_max = max(s["t_s"] for s in samples) or 1.0
    rss_max = max(s["rss_bytes"] for s in samples)
    rss_min = min(s["rss_bytes"] for s in samples)
    y_lo = 0.0
    y_hi = rss_max * 1.1 if rss_max else 1.0

    def x_of(t):
        return left + plot_w * (t / t_max)

    def y_of(rss):
        return top + plot_h * (1 - (rss - y_lo) / (y_hi - y_lo))

    # Gridlines + y labels (MiB) and x labels (seconds).
    for k in range(6):
        frac = k / 5
        y = top + plot_h * (1 - frac)
        mib = (y_lo + frac * (y_hi - y_lo)) / (1024 * 1024)
        parts.append(
            f'<line x1="{left}" y1="{y:.1f}" x2="{left + plot_w}" '
            f'y2="{y:.1f}" stroke="#dddddd"/>'
        )
        parts.append(
            f'<text x="{left - 8}" y="{y + 4:.1f}" text-anchor="end" '
            f'font-family="sans-serif" font-size="11" fill="#333333">'
            f"{mib:.1f}</text>"
        )
        x = left + plot_w * frac
        parts.append(
            f'<text x="{x:.1f}" y="{top + plot_h + 20}" text-anchor="middle" '
            f'font-family="sans-serif" font-size="11" fill="#333333">'
            f"{t_max * frac:.0f}</text>"
        )
    parts.append(
        f'<rect x="{left}" y="{top}" width="{plot_w}" height="{plot_h}" '
        f'fill="none" stroke="#999999"/>'
    )
    parts.append(
        f'<text x="{left + plot_w // 2}" y="{height - 18}" '
        f'text-anchor="middle" font-family="sans-serif" font-size="12" '
        f'fill="#333333">elapsed seconds</text>'
    )
    parts.append(
        f'<text x="22" y="{top + plot_h // 2}" text-anchor="middle" '
        f'font-family="sans-serif" font-size="12" fill="#333333" '
        f'transform="rotate(-90 22 {top + plot_h // 2})">RSS (MiB)</text>'
    )
    points = " ".join(
        f"{x_of(s['t_s']):.1f},{y_of(s['rss_bytes']):.1f}" for s in samples
    )
    if len(samples) == 1:
        s = samples[0]
        parts.append(
            f'<circle cx="{x_of(s["t_s"]):.1f}" cy="{y_of(s["rss_bytes"]):.1f}" '
            f'r="4" fill="#2563eb"/>'
        )
    else:
        parts.append(
            f'<polyline points="{points}" fill="none" stroke="#2563eb" '
            f'stroke-width="2"/>'
        )
    parts.append(
        f'<text x="{left}" y="{top + plot_h + 42}" '
        f'font-family="sans-serif" font-size="11" fill="#555555">'
        f"samples={len(samples)}  min={rss_min / 1048576:.2f} MiB  "
        f"max={rss_max / 1048576:.2f} MiB  "
        f"last={samples[-1]['rss_bytes'] / 1048576:.2f} MiB</text>"
    )
    parts.append("</svg>")
    path.write_text("\n".join(parts, encoding="utf-8") + "\n", encoding="utf-8")


def find_compiler(explicit):
    if explicit:
        return Path(explicit)
    release = ROOT / "target" / "release" / ("omnix-rs" + EXE_SUFFIX)
    if release.exists():
        return release
    return ROOT / "target" / "debug" / ("omnix-rs" + EXE_SUFFIX)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--duration", type=float, default=3600.0,
                        help="max run/sample seconds (default 3600)")
    parser.add_argument("--interval", type=float, default=5.0,
                        help="RSS sample interval seconds (default 5)")
    parser.add_argument("--iterations", type=int, default=None,
                        help="iteration count passed to the program "
                             "(default: program's calibrated default)")
    parser.add_argument("--source", type=Path, default=DEFAULT_SOURCE)
    parser.add_argument("--compiler", default=None,
                        help="omnix-rs path (default target/release, "
                             "falling back to target/debug)")
    parser.add_argument("--exe", type=Path, default=None,
                        help="prebuilt stress executable; skip compiling")
    parser.add_argument("--json-out", type=Path, default=DEFAULT_JSON)
    parser.add_argument("--svg-out", type=Path, default=DEFAULT_SVG)
    parser.add_argument("--terminate-grace", type=float, default=5.0,
                        help="seconds to wait after SIGTERM before SIGKILL")
    args = parser.parse_args(argv)
    if args.duration <= 0 or args.interval <= 0:
        parser.error("--duration and --interval must be positive")
    if args.iterations is not None and args.iterations < 0:
        parser.error("--iterations must be >= 0")

    result = {
        "schema_version": 1,
        "program": "examples/g4/stress_bounded.omx",
        "live_data_bound": "32-element ListInt + 64-entry MapStringInt "
                           "+ scalars; all other allocation is discarded "
                           "per-iteration churn",
        "started_at_utc": datetime.now(timezone.utc).isoformat(),
        "environment": {
            "platform": platform.platform(),
            "machine": platform.machine(),
            "python": sys.version.split()[0],
            "cpu_count": os.cpu_count(),
        },
        "requested": {
            "duration_s": args.duration,
            "sample_interval_s": args.interval,
            "iterations": args.iterations,
            "iterations_note": (
                "passed to the program" if args.iterations is not None
                else "program default (240,000,000; calibrated >1h native)"
            ),
        },
        "status": "setup_failed",
        "completed": False,
        "timed_out": False,
        "checksum_verified": None,
        "samples": [],
    }
    exit_code = 2
    samples = result["samples"]

    def finish(code):
        result["summary"] = summarize(samples)
        subtitle = (
            f"status={result['status']}  "
            f"elapsed={result.get('elapsed_s', 0):.1f}s  "
            f"iterations={args.iterations if args.iterations is not None else 'default'}  "
            f"checksum_verified={result['checksum_verified']}"
        )
        for out_path in (args.json_out, args.svg_out):
            out_path.parent.mkdir(parents=True, exist_ok=True)
        args.json_out.write_text(
            json.dumps(result, indent=2) + "\n", encoding="utf-8"
        )
        write_svg(args.svg_out, samples,
                  "Omnix stress_bounded RSS (bounded live data)", subtitle)
        print(f"status={result['status']} elapsed="
              f"{result.get('elapsed_s', 0):.2f}s samples={len(samples)} "
              f"checksum_verified={result['checksum_verified']}")
        if samples:
            s = result["summary"]
            print(f"RSS first={s['rss_first_bytes'] / 1048576:.2f} MiB "
                  f"last={s['rss_last_bytes'] / 1048576:.2f} MiB "
                  f"max={s['rss_max_bytes'] / 1048576:.2f} MiB "
                  f"growth={s['rss_growth_bytes'] / 1048576:.2f} MiB")
        print(f"wrote {args.json_out}")
        print(f"wrote {args.svg_out}")
        return code

    with tempfile.TemporaryDirectory(prefix="omnix-stress-") as td:
        td = Path(td)
        exe = args.exe
        if exe is None:
            compiler = find_compiler(args.compiler)
            result["compiler"] = str(compiler)
            result["source"] = str(args.source)
            if args.source.exists():
                result["source_sha256"] = hashlib.sha256(
                    args.source.read_bytes()
                ).hexdigest()
            if not compiler.exists() or not args.source.exists():
                result["error"] = (
                    f"compiler or source missing: compiler={compiler} "
                    f"(exists={compiler.exists()}) source={args.source} "
                    f"(exists={args.source.exists()}); build the compiler "
                    f"first (cargo build --release) or pass --exe"
                )
                print(result["error"], file=sys.stderr)
                return finish(2)
            exe = td / ("stress_bounded" + EXE_SUFFIX)
            t0 = time.perf_counter()
            build = subprocess.run(
                [str(compiler), "build", str(args.source), "-o", str(exe)],
                capture_output=True, text=True, encoding="utf-8", timeout=300,
            )
            result["compile_ms"] = (time.perf_counter() - t0) * 1000
            result["compile_stdout"] = build.stdout.strip()
            result["compile_stderr"] = build.stderr.strip()
            if build.returncode != 0 or not exe.exists():
                result["status"] = "compile_failed"
                result["error"] = (
                    f"compiler exited {build.returncode}: "
                    f"{build.stderr.strip() or build.stdout.strip()}"
                )
                print(result["error"], file=sys.stderr)
                return finish(2)
        result["exe_bytes"] = exe.stat().st_size if exe.exists() else None

        cmd = [str(exe)]
        if args.iterations is not None:
            cmd.append(str(args.iterations))
        result["command"] = cmd
        stdout_path, stderr_path = td / "stdout.txt", td / "stderr.txt"
        start = time.monotonic()
        with open(stdout_path, "wb") as out_fh, open(stderr_path, "wb") as err_fh:
            proc = subprocess.Popen(cmd, stdout=out_fh, stderr=err_fh)
            result["pid"] = proc.pid
            next_sample = start
            while True:
                now = time.monotonic()
                if now >= next_sample:
                    rss, hwm = read_rss(proc.pid)
                    if rss is not None:
                        samples.append({
                            "t_s": round(now - start, 3),
                            "rss_bytes": rss,
                            "vmhwm_bytes": hwm,
                        })
                    next_sample = now + args.interval
                if proc.poll() is not None:
                    # Final sample attempt before the process is reaped
                    # is racy; VmHWM from earlier samples is the peak.
                    break
                elapsed = now - start
                if elapsed >= args.duration:
                    result["timed_out"] = True
                    proc.terminate()
                    try:
                        proc.wait(timeout=args.terminate_grace)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait()
                    break
                time.sleep(min(0.05, args.interval,
                               max(0.0, args.duration - elapsed)))
            returncode = proc.wait()
        result["elapsed_s"] = round(time.monotonic() - start, 3)
        result["returncode"] = returncode
        stdout = stdout_path.read_text(encoding="utf-8", errors="replace")
        stderr = stderr_path.read_text(encoding="utf-8", errors="replace")
        result["stdout"] = stdout
        result["stderr_tail"] = stderr[-2000:]

        if result["timed_out"]:
            result["status"] = "duration_elapsed_terminated"
            result["checksum_note"] = (
                "not verified: program was terminated at the requested "
                "duration before printing its checksum; rerun with "
                "--iterations small enough to finish, or a longer "
                "--duration, to verify"
            )
            exit_code = 0 if samples else 1
            if not samples:
                result["error"] = "no RSS samples collected (/proc unavailable?)"
            return finish(exit_code)

        result["completed"] = returncode == 0
        if returncode != 0:
            result["status"] = "crashed"
            result["error"] = f"program exited {returncode}: {stderr.strip()[-500:]}"
            return finish(1)
        fields = parse_output(stdout)
        result["output_fields"] = fields
        iterations = fields.get("iterations")
        if not isinstance(iterations, int):
            result["status"] = "output_unparseable"
            result["error"] = f"no iterations=<n> line in stdout: {stdout!r}"
            return finish(1)
        if args.iterations is not None and iterations != args.iterations:
            result["status"] = "checksum_mismatch"
            result["error"] = (
                f"program ran {iterations} iterations, "
                f"requested {args.iterations}"
            )
            result["checksum_verified"] = False
            return finish(1)
        exp_checksum, exp_final = expected_values(iterations)
        result["expected_checksum"] = exp_checksum
        result["expected_final_state"] = exp_final
        ok = (
            fields.get("checksum") == exp_checksum
            and fields.get("final_state") == exp_final
            and fields.get("shared_len") == 32
            and fields.get("table_len") == 64
        )
        result["checksum_verified"] = ok
        result["status"] = "completed_verified" if ok else "checksum_mismatch"
        if not ok:
            result["error"] = (
                f"output {fields} != expected checksum={exp_checksum} "
                f"final_state={exp_final} shared_len=32 table_len=64"
            )
            return finish(1)
        if not samples:
            result["error"] = "completed and verified, but no RSS samples " \
                              "collected (/proc unavailable?)"
            return finish(1)
        return finish(0)


if __name__ == "__main__":
    sys.exit(main())
