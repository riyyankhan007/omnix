#!/usr/bin/env bash
# Build the spike driver, emit a native object from the hard-coded MIR-like
# program, link it with the C runtime, and verify both paths.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"

echo "== versions =="
rustc --version; cargo --version; cc --version | head -1

echo "== build driver (release) =="
time cargo build --release

echo "== emit object =="
mkdir -p out
time ./target/release/omnix-cranelift-spike out/omnix_spike.o out/clif.txt

echo "== link executable =="
time cc -O2 -o out/omnix_spike_prog runtime.c out/omnix_spike.o

echo "== sizes =="
ls -l target/release/omnix-cranelift-spike out/omnix_spike.o out/omnix_spike_prog
strip -o out/omnix_spike_prog.stripped out/omnix_spike_prog && ls -l out/omnix_spike_prog.stripped
file out/omnix_spike.o out/omnix_spike_prog

echo "== run: fib path (expect 0 1 55 6765 true, exit 0) =="
set +e; ./out/omnix_spike_prog; echo "exit=$?"; set -e

echo "== run: overflow path (expect trap span 2001 on stderr, exit 101, no wrapped value) =="
set +e; ./out/omnix_spike_prog overflow; echo "exit=$?"; set -e

echo "== run: fib-overflow path (expect trap span 1001 on stderr, exit 101) =="
set +e; ./out/omnix_spike_prog fib-overflow; echo "exit=$?"; set -e
