#!/bin/sh
# Deterministic forced-GC runtime tests: -O0/-O2/-O3 plus ASan/UBSan.
# Usage: sh tests/run_gc_runtime_tests.sh   (CC overridable)
set -eu
cd "$(dirname "$0")/.."
CC=${CC:-cc}
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
for opt in O0 O2 O3; do
    echo "== $CC -$opt"
    "$CC" -std=c11 -Wall -Wextra -"$opt" -g tests/gc_runtime_test.c \
        -o "$TMP/gc_test_$opt" -lm -pthread
    "$TMP/gc_test_$opt"
done
echo "== $CC -O1 -fsanitize=address,undefined"
"$CC" -std=c11 -Wall -Wextra -O1 -g \
    -fsanitize=address,undefined -fno-sanitize-recover=all \
    tests/gc_runtime_test.c -o "$TMP/gc_test_asan" -lm -pthread
# detect_stack_use_after_return=0: with the ASan fake stack, locals
# live outside the real stack and gc_collect aborts fail-closed by
# design (see docs/G4-GC-RECOVERY.md); exact roots need real locals.
ASAN_OPTIONS=detect_leaks=1:detect_stack_use_after_return=0 UBSAN_OPTIONS=halt_on_error=1 "$TMP/gc_test_asan"
echo "gc runtime tests: all configurations passed"
