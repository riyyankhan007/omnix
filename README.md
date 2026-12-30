# Omnix

**One language. Every possibility.**

Omnix is an experimental statically typed programming language aiming to combine clear syntax, predictable resource use, safety, and native performance without sacrificing portability. G4 candidate: Rust compiler + Cranelift native backend + Python reference oracle; not production-ready, no public release.

## Development requirements

The [master engineering requirements](REQUIREMENTS.md) define the complete language, compiler, runtime, tooling, AI-safe intent verification, benchmark protocol and release gates. The proposed features are not yet implemented unless explicitly listed below.

## Quick start

Install Python 3.11+. No third-party dependencies are needed.

```sh
python -m omnix --version
python -m omnix check examples/fibonacci.omx
python -m omnix run examples/fibonacci.omx
python -m unittest discover -s tests -v
```

```omnix
fn square(n: Int) -> Int {
    return n * n;
}
fn main() {
    let name = "Omnix";
    var count: Int = 4;
    print(name);
    print(square(count));
}
```

Implemented: typed HIR/MIR + verifier, Cranelift native executables, Int/UInt/Float/Bool/String/Unit, lists/maps/arrays, records/enums, Option/Result, pattern matching, for/break/continue, file/args/env IO, hybrid conservative-GC memory model (ADR 0003 addendum 2), stable diagnostics, assurance emit. See [roadmap G1-G12](docs/ROADMAP.md), [architecture](docs/ARCHITECTURE.md), docs/G4.md and OMNIX-QUALITY-STANDARD.md. G1/G2/G3 merged; G4 draft PR #4, NO-GO until exact-SHA CI + founder merge approval.

Not implemented: ownership/borrowing (conservative tracing GC is implemented, ADR 0003), user generics, closures, modules/packages, concurrency/async/networking, LSP/formatter/debugger, production sandbox or performance guarantees. Native execution is not safe for untrusted programs (no native fuel limit).

The reference implementation is written in Python to validate semantics without external dependencies; the intended production compiler is Rust-based. See [constitution](docs/CONSTITUTION.md) and [language specification](docs/LANGUAGE.md).

The project name is provisional pending trademark and ecosystem collision checks. No license has been selected yet; do not assume permission to redistribute.
