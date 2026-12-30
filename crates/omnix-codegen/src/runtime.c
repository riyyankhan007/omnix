/* Omnix G3 native runtime (embedded in omnix-codegen, compiled and linked
 * into every produced executable). ABI v1:
 *   String = pointer to { uint64_t len; char bytes[len]; } (UTF-8, no NUL
 *   termination assumed). Literals point into read-only data; concat
 *   heap-allocates. 0.1 has no GC/free: concat results leak by design
 *   (bounded by the string-size limit per operation; documented in G3.md).
 *   Traps print the stable OMX-* code + source line:column to stderr,
 *   flush stdout first (output-so-far preserved), exit 101. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

/* Observable output must be byte-identical on every platform (oracle/MIR
 * semantics): Windows CRT text mode would translate \n to \r\n, so put
 * stdout/stderr in binary mode before first output. */
static void omnix_ensure_binary_io(void) {
#ifdef _WIN32
    static int done = 0;
    if (!done) {
        done = 1;
        _setmode(_fileno(stdout), _O_BINARY);
        _setmode(_fileno(stderr), _O_BINARY);
    }
#endif
}

typedef struct {
    uint64_t len;
    char bytes[];
} omnix_string;

void omnix_trap(int64_t code, int64_t line, int64_t column) {
    const char *name = "OMX-RUNTIME-003";
    const char *msg = "runtime error";
    if (code == 1) { name = "OMX-RUNTIME-001"; msg = "integer overflow"; }
    if (code == 2) { name = "OMX-RUNTIME-002"; msg = "division by zero"; }
    if (code == 3) { name = "OMX-LIMIT-003"; msg = "string size limit exceeded"; }
    if (code == 7) { name = "OMX-LIMIT-007"; msg = "call depth limit exceeded"; }
    omnix_ensure_binary_io();
    fflush(stdout);
    fprintf(stderr, "%lld:%lld: %s: %s\n", (long long)line,
            (long long)column, name, msg);
    fflush(stderr);
    exit(101);
}

void omnix_print_i64(int64_t v) { omnix_ensure_binary_io(); printf("%lld\n", (long long)v); }
void omnix_print_bool(int8_t v) { omnix_ensure_binary_io(); printf("%s\n", v ? "true" : "false"); }
void omnix_print_string(const omnix_string *s) {
    omnix_ensure_binary_io();
    if (s->len > 0) fwrite(s->bytes, 1, (size_t)s->len, stdout);
    putchar('\n');
}

omnix_string *omnix_string_concat(const omnix_string *a, const omnix_string *b,
                                  int64_t limit, int64_t line, int64_t column) {
    uint64_t total = a->len + b->len;
    if (limit >= 0 && total > (uint64_t)limit) omnix_trap(3, line, column);
    omnix_string *out = (omnix_string *)malloc(sizeof(uint64_t) + (size_t)total);
    if (!out) omnix_trap(0, line, column);
    out->len = total;
    if (a->len > 0) memcpy(out->bytes, a->bytes, (size_t)a->len);
    if (b->len > 0) memcpy(out->bytes + a->len, b->bytes, (size_t)b->len);
    return out;
}

int8_t omnix_string_eq(const omnix_string *a, const omnix_string *b) {
    if (a->len != b->len) return 0;
    if (a->len == 0) return 1;
    return memcmp(a->bytes, b->bytes, (size_t)a->len) == 0 ? 1 : 0;
}
