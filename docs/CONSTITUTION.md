# Omnix constitution — draft 0.1

## Mission
One consistent language for safe, productive, efficient application and systems development. No claim of universal superiority: measure trade-offs in each workload.

## Non-negotiable design principles
- Static types, local inference, explicit effects and predictable semantics.
- Memory and thread safety by default; any unsafe escape hatch must be auditable.
- Deterministic integer semantics; no implicit integer overflow or type coercion.
- Explicit mutability, no hidden nulls, actionable diagnostics.
- One portable core language; platform-dependent functionality must be documented and capability-gated.
- Measure allocation, peak RSS, latency, throughput, build time and binary size under reproducible conditions.
- Keep compiler, runtime, standard library and toolchain separable.
- Verify semantics before optimisation. Do not introduce fake benchmarks, speculative claims or compatibility promises.

## Architecture
Reference implementation: source -> tokens -> AST -> static checking -> interpreter.
Planned compiler: source -> tokens -> AST -> typed HIR -> verified SSA IR -> code generation (candidate LLVM / Cranelift) -> native object or WebAssembly.
Planned Rust implementation must pass the same conformance programs as the reference interpreter. Initially target portable single-threaded programs, then memory model, ABI, structured concurrency and libraries.
Managed, embedded and GPU profiles are research proposals, not committed features; cross-profile semantics must be explicit.

## Release gates
0.1: reference semantics, examples, negative tests, resource limits, CI.
0.2: typed IR, verified lowering and differential execution tests.
0.3: native integer/function/control-flow backend, debug information, cross-platform ABI validation.
0.4: ownership design and compile-fail suite; arrays, records and modules.
0.5+: structured concurrency, FFI, package tooling, editor integration.
1.0 requires documented semantics, stable diagnostics strategy, security review, conformance suite, release packaging and measured baseline.
