# Omnix

**One language. Every possibility.**

Omnix is an experimental statically typed programming language aiming to combine clear syntax, predictable resource use, safety, and native performance without sacrificing portability. Version 0.1 is a reference interpreter, not a native compiler or production-ready runtime.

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

Implemented: lexer, recursive-descent parser, typed AST checking, immutable and mutable bindings, lexical scopes, functions and recursion, Bool/Int/String/Unit types, checked signed 64-bit arithmetic, conditions, loops, short-circuit logic, simple CLI diagnostics and execution limits.

Not implemented: native machine code, ownership/borrowing, structs, external modules, GPU, concurrency, standard library beyond print, package manager, production sandbox or performance guarantees.

The reference implementation is written in Python to validate semantics without external dependencies; the intended production compiler is Rust-based. See [constitution](docs/CONSTITUTION.md) and [language specification](docs/LANGUAGE.md).

The project name is provisional pending trademark and ecosystem collision checks. No license has been selected yet; do not assume permission to redistribute.
