/* Extended GC stress (runtime level): cyclic rings, a deep nested
 * chain, interior-pointer roots under churn, slab chunk release after
 * overflow, collection-pause statistics, and exhaustion children
 * (metadata-failure + budget trap; RLIMIT_AS allocation-failure trap).
 * Includes runtime.c with test hooks so collections can be forced and
 * accounting inspected. Every phase verifies content checksums and
 * accounting invariants; prints one line per phase plus a final
 * checksum that stress_recovery.py recomputes independently.
 * Usage: stress_gc [scale]   (scale multiplies round counts, default 1)
 */
#define OMNIX_GC_TEST_HOOKS 1
#include "../../crates/omnix-codegen/src/runtime.c"

#include <time.h>
#if defined(__unix__) || defined(__APPLE__)
#include <unistd.h>
#include <sys/wait.h>
#include <sys/resource.h>
#define STRESS_FORK 1
#endif

#define LN 1
static long g_scale = 1;
static uint64_t g_checksum = 0;
static void mix(uint64_t v) { g_checksum = (g_checksum * 31 + v) % 1000000007ULL; }
static double now_ms(void) {
    struct timespec ts; clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec * 1000.0 + ts.tv_nsec / 1e6;
}
#define CHECK(cond) do { if (!(cond)) { \
    fprintf(stderr, "STRESS FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond); \
    exit(1); } } while (0)

static uint64_t sum_registered(void) {
    uint64_t s = 0; for (gc_block *b = gc_head; b; b = b->next) s += (uint64_t)b->size;
    return s;
}
static uint64_t sum_buckets(gc_block **buckets) {
    uint64_t s = 0;
    for (int i = 0; i < 257; i++)
        for (gc_block *b = buckets[i]; b; b = b->next) s += (uint64_t)b->size;
    return s;
}
static void check_invariants(void) {
    CHECK(gc_live == sum_registered());
    CHECK(gc_free_bytes == sum_buckets(gc_free_buckets));
    CHECK(gc_overflow_bytes == sum_buckets(gc_overflow_buckets));
    CHECK(gc_free_bytes <= GC_FREE_CAP);
    uint64_t reg = 0; for (gc_block *b = gc_head; b; b = b->next) reg++;
    CHECK(reg == gc_registered);
    CHECK(gc_meta == NULL && gc_index == NULL && gc_work == NULL);
}
/* Overwrite dead stack frames so conservative retention from stale
 * slots does not mask reclamation (same technique as the harness). */
__attribute__((noinline)) static void scrub(void) {
    volatile unsigned char buf[65536];
    for (size_t i = 0; i < sizeof buf; i++) buf[i] = 0;
    if (buf[0]) printf("unreachable\n");
}
static int collect_until_live_below(uint64_t ceiling) {
    for (int i = 0; i < 8; i++) {
        scrub();
        CHECK(gc_collect() == 1);
        check_invariants();
        if (gc_live <= ceiling) return 1;
    }
    return gc_live <= ceiling;
}
/* Garbage churn: allocate and drop small blocks (roots die with the
 * helper frame), optionally forcing a collection. */
__attribute__((noinline)) static void churn(long blocks, size_t size) {
    for (long i = 0; i < blocks; i++) {
        unsigned char *p = (unsigned char *)omnix_alloc(size, LN, LN);
        memset(p, 0, size); /* clean slack: stale words would retain garbage */
        p[0] = (unsigned char)i; p[size - 1] = (unsigned char)(i >> 8);
    }
}

/* Phase 1: cyclic rings retained only by ring heads in a GC holder. */
static void phase_cycles(void) {
    const long rings = 64, nodes = 4096, rounds = 6 * g_scale;
    uint64_t base_live;
    scrub(); CHECK(gc_collect() == 1); base_live = gc_live;
    for (long round = 0; round < rounds; round++) {
        uint64_t *holder = (uint64_t *)omnix_alloc(rings * sizeof(uint64_t), LN, LN);
        memset(holder, 0, rings * sizeof(uint64_t));
        for (long r = 0; r < rings; r++) {
            uint64_t *first = NULL, *prev = NULL;
            for (long i = 0; i < nodes; i++) {
                uint64_t *node = (uint64_t *)omnix_alloc(64, LN, LN);
                memset(node, 0, 64);
                node[0] = 0;                    /* next */
                node[1] = (uint64_t)(r * nodes + i); /* value */
                node[2] = node[1] * 2654435761ULL;
                if (prev) prev[0] = (uint64_t)(uintptr_t)node;
                else first = node;
                prev = node;
            }
            prev[0] = (uint64_t)(uintptr_t)first; /* close the cycle */
            holder[r] = (uint64_t)(uintptr_t)first;
            first = NULL; prev = NULL;
        }
        churn(200000, 48);
        scrub(); CHECK(gc_collect() == 1); check_invariants();
        uint64_t sum = 0;
        for (long r = 0; r < rings; r++) {
            uint64_t *node = (uint64_t *)(uintptr_t)holder[r];
            for (long i = 0; i < nodes; i++) {
                CHECK(node[1] == (uint64_t)(r * nodes + i));
                CHECK(node[2] == node[1] * 2654435761ULL);
                sum += node[1];
                node = (uint64_t *)(uintptr_t)node[0];
            }
            CHECK(node == (uint64_t *)(uintptr_t)holder[r]); /* cycle closed */
        }
        mix(sum % 1000000007ULL);
        memset(holder, 0, rings * sizeof(uint64_t));
        holder = NULL;
        CHECK(collect_until_live_below(base_live + (4ULL << 20)));
    }
    printf("phase_cycles rings=%ld nodes=%ld rounds=%ld ok live=%llu\n",
           rings, nodes, rounds, (unsigned long long)gc_live);
    fflush(stdout);
}

/* Phase 2: deep nested chain (iterative marking must not recurse). */
static void phase_nested_chain(void) {
    const long depth = 300000, rounds = 4 * g_scale;
    scrub(); CHECK(gc_collect() == 1);
    uint64_t base_live = gc_live;
    for (long round = 0; round < rounds; round++) {
        uint64_t *holder = (uint64_t *)omnix_alloc(sizeof(uint64_t), LN, LN);
        holder[0] = 0;
        for (long i = depth - 1; i >= 0; i--) {
            uint64_t *node = (uint64_t *)omnix_alloc(32, LN, LN);
            memset(node, 0, 32);
            node[0] = holder[0];
            node[1] = (uint64_t)i;
            holder[0] = (uint64_t)(uintptr_t)node;
            node = NULL;
        }
        churn(100000, 64);
        scrub(); CHECK(gc_collect() == 1); check_invariants();
        uint64_t sum = 0, count = 0;
        uint64_t *node = (uint64_t *)(uintptr_t)holder[0];
        while (node) { sum += node[1]; count++; node = (uint64_t *)(uintptr_t)node[0]; }
        CHECK(count == (uint64_t)depth);
        CHECK(sum == (uint64_t)depth * (depth - 1) / 2);
        mix(sum % 1000000007ULL);
        holder[0] = 0; holder = NULL;
        CHECK(collect_until_live_below(base_live + (4ULL << 20)));
    }
    printf("phase_nested_chain depth=%ld rounds=%ld ok live=%llu\n",
           depth, rounds, (unsigned long long)gc_live);
    fflush(stdout);
}

/* Phase 3: interior + one-past-the-end sole references under churn. */
static void phase_interior(void) {
    const long holders = 8192, rounds = 8 * g_scale;
    scrub(); CHECK(gc_collect() == 1);
    uint64_t base_live = gc_live;
    for (long round = 0; round < rounds; round++) {
        uint64_t *holder = (uint64_t *)omnix_alloc(holders * sizeof(uint64_t), LN, LN);
        for (long i = 0; i < holders; i++) {
            unsigned char *target = (unsigned char *)omnix_alloc(256, LN, LN);
            for (int j = 0; j < 256; j++) target[j] = (unsigned char)(i + j);
            /* alternate interior offset and one-past-the-end */
            holder[i] = (uint64_t)(uintptr_t)(target + (i % 2 ? 256 : (i % 251)));
            target = NULL;
        }
        churn(100000, 32);
        scrub(); CHECK(gc_collect() == 1); check_invariants();
        uint64_t sum = 0;
        for (long i = 0; i < holders; i++) {
            long off = (i % 2 ? 256 : (i % 251));
            unsigned char *base = (unsigned char *)(uintptr_t)holder[i] - off;
            for (int j = 0; j < 256; j++) CHECK(base[j] == (unsigned char)(i + j));
            sum += base[0] + base[255];
        }
        mix(sum);
        memset(holder, 0, holders * sizeof(uint64_t));
        holder = NULL;
        CHECK(collect_until_live_below(base_live + (4ULL << 20)));
    }
    printf("phase_interior holders=%ld rounds=%ld ok live=%llu\n",
           holders, rounds, (unsigned long long)gc_live);
    fflush(stdout);
}

/* Phase 4: slab overflow + fully-dead chunk release, then reuse. */
static void phase_chunk_release(void) {
    const long blocks = 200000; /* 256B data: ~51 MiB capacity */
    const long rounds = 3 * g_scale;
    scrub(); CHECK(gc_collect() == 1);
    uint64_t base_live = gc_live;
    for (long round = 0; round < rounds; round++) {
        uint64_t *holder = (uint64_t *)omnix_alloc(blocks * sizeof(uint64_t), LN, LN);
        for (long i = 0; i < blocks; i++) {
            unsigned char *p = (unsigned char *)omnix_alloc(256, LN, LN);
            memset(p, 0, 256);
            p[0] = (unsigned char)i; p[255] = (unsigned char)(i >> 8);
            holder[i] = (uint64_t)(uintptr_t)p;
            p = NULL;
        }
        scrub(); CHECK(gc_collect() == 1); check_invariants();
        uint64_t sum = 0;
        for (long i = 0; i < blocks; i++) {
            unsigned char *p = (unsigned char *)(uintptr_t)holder[i];
            CHECK(p[0] == (unsigned char)i && p[255] == (unsigned char)(i >> 8));
            sum += p[0];
        }
        mix(sum % 1000000007ULL);
        uint64_t live_with_blocks = gc_live;
        memset(holder, 0, blocks * sizeof(uint64_t));
        holder = NULL;
        CHECK(collect_until_live_below(base_live + (4ULL << 20)));
        /* Dead capacity (~51 MiB) exceeds free cap (32 MiB): the excess
         * must have gone through overflow and fully-dead chunks must
         * have been released, bounding overflow retention. */
        CHECK(gc_overflow_bytes <= GC_OVERFLOW_RELEASE + (16ULL << 20));
        printf("phase_chunk_release round=%ld live_with=%llu live_after=%llu "
               "free=%llu overflow=%llu\n", round,
               (unsigned long long)live_with_blocks,
               (unsigned long long)gc_live,
               (unsigned long long)gc_free_bytes,
               (unsigned long long)gc_overflow_bytes);
        fflush(stdout);
    }
    printf("phase_chunk_release blocks=%ld rounds=%ld ok\n", blocks, rounds);
    fflush(stdout);
}

/* Phase 5: collection pressure + pause statistics with a live set. */
static void phase_pressure(void) {
    const long live_blocks = 100000, rounds = 30 * g_scale;
    uint64_t *holder = (uint64_t *)omnix_alloc(live_blocks * sizeof(uint64_t), LN, LN);
    for (long i = 0; i < live_blocks; i++) {
        uint64_t *p = (uint64_t *)omnix_alloc(64, LN, LN);
        memset(p, 0, 64);
        p[0] = (uint64_t)i; p[1] = (uint64_t)i * 97;
        holder[i] = (uint64_t)(uintptr_t)p;
        p = NULL;
    }
    double pause_total = 0, pause_max = 0;
    long collections = 0;
    for (long round = 0; round < rounds; round++) {
        churn(300000, 48);
        double t0 = now_ms();
        scrub(); CHECK(gc_collect() == 1);
        double pause = now_ms() - t0;
        pause_total += pause; if (pause > pause_max) pause_max = pause;
        collections++;
        check_invariants();
        uint64_t sum = 0;
        for (long i = 0; i < live_blocks; i += 997) {
            uint64_t *p = (uint64_t *)(uintptr_t)holder[i];
            CHECK(p[0] == (uint64_t)i && p[1] == (uint64_t)i * 97);
            sum += p[1];
        }
        mix(sum % 1000000007ULL);
    }
    printf("phase_pressure live_blocks=%ld rounds=%ld collections=%ld "
           "pause_mean_ms=%.3f pause_max_ms=%.3f live=%llu\n",
           live_blocks, rounds, collections,
           pause_total / collections, pause_max,
           (unsigned long long)gc_live);
    fflush(stdout);
    memset(holder, 0, live_blocks * sizeof(uint64_t));
    holder = NULL;
    scrub(); CHECK(gc_collect() == 1); check_invariants();
}

#ifdef STRESS_FORK
static void expect_trap_101(void (*child_fn)(void), const char *name) {
    pid_t pid = fork();
    CHECK(pid >= 0);
    if (pid == 0) {
        if (!freopen("/dev/null", "w", stderr)) _exit(2);
        child_fn();
        _exit(0); /* must not reach */
    }
    int status = 0;
    CHECK(waitpid(pid, &status, 0) == pid);
    CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 101);
    printf("phase_exhaustion %s trapped 101 ok\n", name);
    fflush(stdout);
    mix(101);
}
static void child_budget_trap(void) {
    gc_test_fail_next_metadata = 1;
    gc_live = OMNIX_HEAP_BUDGET;
    (void)omnix_alloc(16, LN, LN);
}
static void child_alloc_failure_trap(void) {
    /* Cap address space, then retain large blocks until malloc fails:
     * collect + retry must trap OMX-RUNTIME-005, never crash/sweep. */
    struct rlimit rl;
    rl.rlim_cur = 384ULL << 20; rl.rlim_max = 384ULL << 20;
    if (setrlimit(RLIMIT_AS, &rl) != 0) _exit(3);
    volatile uint64_t keep[64]; /* stack roots: globals are not scanned */
    for (int i = 0; i < 64; i++) keep[i] = 0;
    for (int i = 0; i < 64; i++) {
        unsigned char *p = (unsigned char *)omnix_alloc(16u << 20, LN, LN);
        memset(p, 1, 16u << 20);
        keep[i] = (uint64_t)(uintptr_t)p;
    }
}
static void phase_exhaustion(void) {
    expect_trap_101(child_budget_trap, "metadata_failure_over_budget");
    expect_trap_101(child_alloc_failure_trap, "rlimit_alloc_failure");
    check_invariants(); /* parent state untouched */
}
#endif

int main(int argc, char **argv) {
    omnix_init_args(argc, argv);
    if (argc > 1) {
        g_scale = strtol(argv[1], NULL, 10);
        if (g_scale < 1) g_scale = 1;
    }
    double t0 = now_ms();
    phase_cycles();
    phase_nested_chain();
    phase_interior();
    phase_chunk_release();
    phase_pressure();
#ifdef STRESS_FORK
    phase_exhaustion();
#endif
    scrub(); CHECK(gc_collect() == 1); check_invariants();
    printf("stress_gc scale=%ld checksum=%llu collections=%llu aborted=%llu "
           "live=%llu free=%llu overflow=%llu elapsed_ms=%.1f\n",
           g_scale, (unsigned long long)g_checksum,
           (unsigned long long)gc_collections,
           (unsigned long long)gc_aborted_collections,
           (unsigned long long)gc_live,
           (unsigned long long)gc_free_bytes,
           (unsigned long long)gc_overflow_bytes, now_ms() - t0);
    return 0;
}
