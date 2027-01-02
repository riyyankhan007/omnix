import argparse, json
from pathlib import Path
import sys
from . import __version__, compile_source, run, OmnixError
from .g1 import Diagnostic, Limits, OmnixG1Error, check_source_limits, effect_summary, make_evidence


class _Parser(argparse.ArgumentParser):
    """Argument errors respect --json machine-readable mode (AGENT-03)."""
    def error(self, message):
        if "--json" in sys.argv:
            print(Diagnostic("OMX-CLI-001", message).to_json(), file=sys.stderr)
            sys.exit(2)
        super().error(message)


def _positive_int(value):
    try:
        ivalue = int(value)
    except (TypeError, ValueError):
        raise argparse.ArgumentTypeError(f"must be a positive integer: {value!r}")
    if ivalue <= 0:
        raise argparse.ArgumentTypeError("must be a positive integer (> 0)")
    return ivalue


def _read_bounded(path, max_bytes):
    """Read at most max_bytes+1; oversized files are rejected by size
    before/without loading the whole file into memory (SEC-02)."""
    try:
        size = path.stat().st_size
    except OSError as e:
        raise OmnixError(f"cannot read {path}: {e}", code="OMX-IO-001")
    if size > max_bytes:
        raise OmnixError(
            f"source {size} bytes exceeds limit {max_bytes}",
            diagnostic=Diagnostic("OMX-LIMIT-001",
                                  f"source {size} bytes exceeds limit {max_bytes}"))
    try:
        with path.open("rb") as fh:
            raw = fh.read(max_bytes + 1)
    except OSError as e:
        raise OmnixError(f"cannot read {path}: {e}", code="OMX-IO-001")
    if len(raw) > max_bytes:  # grew between stat and read
        raise OmnixError(
            f"source exceeds limit {max_bytes} bytes",
            diagnostic=Diagnostic("OMX-LIMIT-001",
                                  f"source exceeds limit {max_bytes} bytes"))
    return raw


def main(argv=None):
    p = _Parser(prog="omnix")
    p.add_argument("--version", action="version", version=__version__)
    p.add_argument("command", choices=["check", "run"])
    p.add_argument("file", type=Path)
    p.add_argument("--steps", type=_positive_int, default=1_000_000)
    p.add_argument("--json", action="store_true",
                   help="machine-readable diagnostics/result (AGENT-03)")
    p.add_argument("--max-source-bytes", type=_positive_int, default=None)
    p.add_argument("--max-ast-depth", type=_positive_int, default=None)
    prog_args = []
    if argv is None:
        import sys as _sys
        argv = _sys.argv[1:]
    if "--" in argv:
        idx = argv.index("--")
        prog_args = argv[idx+1:]
        argv = argv[:idx]
    a = p.parse_args(argv)
    kwargs = {}
    if a.max_source_bytes is not None:
        kwargs["max_source_bytes"] = a.max_source_bytes
    if a.max_ast_depth is not None:
        kwargs["max_ast_depth"] = a.max_ast_depth
        kwargs["max_expr_depth"] = a.max_ast_depth
    try:
        limits = Limits(**kwargs)
        raw = _read_bounded(a.file, limits.max_source_bytes)
        if a.command == "check":
            compile_source(raw, limits=limits)
            source = raw.decode("utf-8")
            if a.json:
                print(json.dumps({"schema_version": 1, "ok": True,
                    "stats": check_source_limits(source, limits),
                    "effects": effect_summary(source),
                    "evidence": json.loads(make_evidence(
                        {"source": raw, "version": __version__}).to_json())},
                    sort_keys=True))
            else:
                print("OK")
        else:
            run(raw, steps=a.steps, limits=limits, args=prog_args)
    except OmnixError as e:
        if a.json:
            print(e.diagnostic.to_json(), file=sys.stderr)
        else:
            print(f"{a.file}: {e}", file=sys.stderr)
        return 1
    except OmnixG1Error as e:
        if a.json:
            print(e.diagnostic.to_json(), file=sys.stderr)
        else:
            print(f"{a.file}: {e}", file=sys.stderr)
        return 1
    except UnicodeError as e:
        d = Diagnostic("OMX-SRC-001", f"invalid UTF-8: {e}")
        print(d.to_json() if a.json else f"{a.file}: {d.code}: {d.message}",
              file=sys.stderr)
        return 1
    except RecursionError:
        d = Diagnostic("OMX-LIMIT-006", "recursion depth exceeded")
        print(d.to_json() if a.json else f"{a.file}: {d.code}: {d.message}",
              file=sys.stderr)
        return 1
    except OSError as e:
        d = Diagnostic("OMX-IO-001", str(e))
        print(d.to_json() if a.json else f"{a.file}: {d.code}: {d.message}",
              file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
