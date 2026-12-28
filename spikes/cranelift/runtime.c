/* Minimal Omnix runtime for the Cranelift spike.
 * This is the shape G3 needs: imported runtime fns the generated object
 * calls. Trap is noreturn by contract (exit 101), carrying the span id
 * the lowering baked in at the checked-op site. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void omnix_print_i64(int64_t v) { printf("%lld\n", (long long)v); }

void omnix_print_bool(int8_t v) { printf("%s\n", v ? "true" : "false"); }

void omnix_trap_overflow(int64_t span_id) {
    fprintf(stderr, "omnix trap: integer overflow at span %lld\n",
            (long long)span_id);
    fflush(stdout);
    exit(101);
}

int64_t omnix_main(int64_t mode);

int main(int argc, char **argv) {
    int64_t mode = 0;
    if (argc > 1 && strcmp(argv[1], "overflow") == 0) mode = 1;
    if (argc > 1 && strcmp(argv[1], "fib-overflow") == 0) mode = 2;
    return (int)omnix_main(mode);
}
