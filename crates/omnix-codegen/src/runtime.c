#define _GNU_SOURCE 1
/* Omnix native runtime ABI v2 (G4). Embedded, linked into executables.
 * Memory model (ADR 0003 addendum): hybrid scoped values over a
 * conservative tracing collector. Safe code has no manual free/null;
 * unreachable heap blocks (including cycles and abandoned growth
 * buffers) are reclaimed during execution, so bounded-live-data
 * programs have bounded heap. Conservative roots may retain a block
 * whose address bit-pattern remains in a register/stack slot or data
 * word; that is retention, never premature free.
 * Uniform builtin ABI: all values cross as uint64_t bits (Int/UInt bits,
 * Float bits, Bool 0/1, heap pointer). Traps: stable OMX code + span. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <errno.h>
#include <sys/stat.h>
#if defined(__linux__)
#include <sys/random.h>
#elif defined(__APPLE__)
#include <stdlib.h>
#endif
#include <setjmp.h>
#if defined(__linux__)
#include <pthread.h>
#elif defined(__APPLE__)
#include <pthread.h>
#elif defined(_WIN32)
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0602 /* GetCurrentThreadStackLimits: Windows 8+ */
#endif
#include <windows.h>
#include <bcrypt.h>
#if defined(_MSC_VER)
#pragma comment(lib, "bcrypt.lib") /* BCryptGenRandom in map_seed */
#endif
#endif
#ifdef _WIN32
#include <io.h>
#include <fcntl.h>
#if defined(_MSC_VER)
#include <intrin.h>
#endif
#endif

typedef struct { uint64_t len; char bytes[]; } omnix_string;
typedef struct { uint64_t len, cap; uint64_t elems[]; } omnix_list;
typedef struct { omnix_string *key; uint64_t val; } omnix_entry;
typedef struct { uint64_t len, cap; uint64_t *slots; uint64_t slot_cap; omnix_entry entries[]; } omnix_map; /* slots: open-addressing index (entry+1), entries keep insertion order */
typedef struct { void *impl; } omnix_cell; /* list/map holder: growth updates impl, aliases observe */
typedef struct { uint64_t tag, payload, kind; } omnix_tagged; /* option/result */
typedef struct { uint64_t n; uint64_t fields[]; } omnix_record; /* kinds after fields */
typedef struct { uint64_t tag, payload, kind, has; } omnix_enum;

/* kind codes for display */
enum { K_INT=0,K_UINT=1,K_FLOAT=2,K_BOOL=3,K_STRING=4,K_LIST_INT=5,K_LIST_STRING=6,
       K_LIST_FLOAT=7,K_LIST_BOOL=8,K_MAP_INT=9,K_MAP_STRING=10,K_OPTION=11,K_RESULT=12,
       K_RECORD=13,K_ENUM=14 };

void omnix_trap(int64_t code,int64_t line,int64_t column){
    const char *name="OMX-RUNTIME-003",*msg="runtime error";
    if(code==1){name="OMX-RUNTIME-001";msg="integer overflow";}
    if(code==2){name="OMX-RUNTIME-002";msg="division by zero";}
    if(code==3){name="OMX-LIMIT-003";msg="string size limit exceeded";}
    if(code==4){name="OMX-RUNTIME-004";msg="index out of bounds";}
    if(code==5){name="OMX-RUNTIME-005";msg="allocation failure";}
    if(code==7){name="OMX-LIMIT-007";msg="call depth limit exceeded";}
    if(code==8){name="OMX-CONTRACT-001";msg="contract assertion failed";}
    fflush(stdout);
    fprintf(stderr,"%lld:%lld: %s: %s\n",(long long)line,(long long)column,name,msg);
    fflush(stderr); exit(101);
}
/* Conservative mark-sweep reclamation (hybrid foundation, ADR 0003;
 * recovery design in docs/G4-GC-RECOVERY.md, which supersedes the
 * ADR addendum line "interior pointers are not roots").
 *
 * Every heap block carries a header and is in a registry list. When
 * allocation since the last collection exceeds the threshold
 * (max(32 MiB, 2x live bytes), capped at 512 MiB), roots are scanned:
 * callee-saved registers (setjmp), the main-thread stack, and every
 * word of every marked heap block. A scanned word marks a block when
 * it equals the block start, points anywhere inside the block at any
 * byte offset (interior pointers are roots; no alignment requirement),
 * or equals the one-past-the-end address, in which case both
 * neighbouring blocks (the one ending there and any block starting
 * there) are marked. Unmarked blocks go to size-class free lists
 * (capped; excess returns to the OS) and are reused, so RSS tracks
 * live data, not history. Small blocks (<=1 KiB) are slab-carved from
 * 64 KiB chunks (see GC_SLAB_MAX below); swept chunk blocks that
 * exceed the free-list cap wait in overflow buckets for reuse, and
 * fully-dead chunks are released to the OS, keeping retention
 * bounded. The 1 GiB allocation budget applies to live
 * bytes (registered block capacities) after collection.
 *
 * Index: each collection makes exactly one metadata allocation holding
 * a sorted interval index (registered blocks sorted by data address;
 * radix-sorted for large registries, using the worklist half as
 * scratch) plus a mark worklist with capacity equal to the block
 * count. Marking
 * binary-searches the rightmost interval start <= candidate (with a
 * min/max prefilter) and range-checks it, so interior and
 * one-past-the-end words are found. After that single allocation,
 * marking and sweeping allocate nothing: each block is pushed onto the
 * worklist at most once (only on the unmarked->marked transition), so
 * the worklist can never overflow or drop a push.
 *
 * Fail-closed: if the metadata allocation fails, or stack bounds
 * cannot be established, the collection is aborted before any mark is
 * cleared and nothing is swept; live-byte accounting is untouched.
 * Aborts back off (allocation counter reset, threshold doubled up to
 * the cap) so a failing allocator is not retried on every allocation.
 * If an allocation still exceeds the live-byte budget after an aborted
 * collection, it traps OMX-RUNTIME-005 rather than sweeping blind.
 *
 * Threading/globals contract: the runtime is single-threaded. Roots
 * are the main thread's registers/stack plus the heap graph reachable
 * from them. No global holds a heap pointer (g_argv points at the C
 * argv, the map seed is an integer); adding threads or heap-pointer
 * globals requires registering them as roots first, or their blocks
 * may be reclaimed. The stack is assumed to grow down (true on all
 * supported targets: x86-64 and AArch64, Linux/macOS/Windows).
 * Conservative roots may retain a block whose address bit-pattern
 * remains in a register/stack slot/data word: retention, never
 * premature free. */
typedef struct gc_block { struct gc_block *next; size_t size; uint64_t mark; uint64_t pad; } gc_block; /* 32B: data 16-aligned; pad = owning slab chunk or 0 (malloc block) */
static gc_block *gc_head=NULL;
static gc_block *gc_free_buckets[257]={0}; /* size/16 classes to 4KiB, [256]=large */

/* Slab chunks for small blocks: blocks with data size <= GC_SLAB_MAX
 * are carved from 64 KiB chunks (one malloc per ~1-4k small blocks)
 * instead of one malloc per block. Every carved block still carries
 * its own gc_block header, is individually registered, marked and
 * swept exactly like a malloc block; b->pad holds the owning chunk
 * (0 for a malloc block). A swept chunk block cannot be free()d
 * individually, so when the free-list cap is full it goes to an
 * overflow bucket (not counted in gc_free_bytes) and is reused from
 * there; fully-dead retired chunks are released back to the OS once
 * overflow retention exceeds GC_OVERFLOW_RELEASE, so retained memory
 * stays bounded by live data + the free cap + that threshold, not by
 * peak history. The current (still being carved) chunk is never
 * released. Chunk header is 32 bytes; carving keeps every block and
 * its data 16-byte aligned (malloc alignment + 16-multiple sizes). */
#define GC_CHUNK_BYTES (64u*1024u)
#define GC_SLAB_MAX 1024u
#define GC_OVERFLOW_RELEASE (8ULL<<20)
typedef struct gc_chunk { struct gc_chunk *next; size_t used; size_t carved; size_t dead; } gc_chunk;
static gc_chunk *gc_chunks=NULL,*gc_chunk_cur=NULL;
static gc_block *gc_overflow_buckets[257]={0};
static uint64_t gc_overflow_bytes=0;
static uint64_t gc_registered=0; /* blocks in the registry list */

static uint64_t gc_live=0, gc_since=0, gc_free_bytes=0;
static uint64_t gc_collections=0, gc_aborted_collections=0, gc_meta_fail_streak=0;
static uint64_t gc_threshold=33554432;
static void *gc_stack_base=NULL;  /* high end of main stack, if known */
static void *gc_stack_limit=NULL; /* low end of main stack, if known */
static void *gc_stack_scan_hi=NULL; /* argv address: roots live below it; excludes argv/env/auxv above main */
#define OMNIX_HEAP_BUDGET (1ULL<<30)
#define GC_FREE_CAP (32ULL<<20)
#define GC_THRESHOLD_MIN (32ULL<<20)
#define GC_THRESHOLD_MAX (512ULL<<20)
#ifdef OMNIX_GC_TEST_HOOKS
/* Deterministic failure injection / allocation counting for
 * tests/gc_runtime_test.c. Never defined in production builds. */
static int gc_test_fail_next_metadata=0;
static uint64_t gc_test_metadata_attempts=0, gc_test_metadata_allocs=0;
#endif
/* AddressSanitizer poisons stack redzones and dead slots; a
 * conservative stack scan must unpoison the scanned range first or it
 * faults on its own root scan. This deliberately makes the scanned
 * stack range unpoisoned for the rest of the process. */
#if defined(__SANITIZE_ADDRESS__)
#define OMNIX_ASAN 1
#elif defined(__has_feature)
# if __has_feature(address_sanitizer)
#  define OMNIX_ASAN 1
# endif
#endif
#ifdef OMNIX_ASAN
extern void __asan_unpoison_memory_region(void const volatile *addr,size_t size);
extern void __asan_poison_memory_region(void const volatile *addr,size_t size);
#endif
/* P0-3: swept blocks (slab-carved or free-list-retained malloc blocks)
 * are poisoned so a dangling-pointer access traps under ASan instead
 * of silently reading slab memory; unpoisoned on reuse. Payload only:
 * headers stay accessible for free-list/registry bookkeeping. */
static void gc_poison_payload(void *data,size_t size){
#ifdef OMNIX_ASAN
    if(size)__asan_poison_memory_region(data,size);
#else
    (void)data;(void)size;
#endif
}
static void gc_unpoison_payload(void *data,size_t size){
#ifdef OMNIX_ASAN
    if(size)__asan_unpoison_memory_region(data,size);
#else
    (void)data;(void)size;
#endif
}
static void gc_unpoison(uintptr_t lo,uintptr_t hi){
#ifdef OMNIX_ASAN
    if(hi>lo)__asan_unpoison_memory_region((const void*)lo,(size_t)(hi-lo));
#else
    (void)lo;(void)hi;
#endif
}
/* Checked size arithmetic: every allocation size derived from a count,
 * a length, or a doubling goes through these and traps
 * OMX-RUNTIME-005 on overflow instead of wrapping. */
static int gc_add_size(size_t a,size_t b,size_t *out){
    if(a>SIZE_MAX-b)return 0;
    *out=a+b;return 1;
}
static int gc_mul_size(size_t a,size_t b,size_t *out){
    if(a&&b>SIZE_MAX/a)return 0;
    *out=a*b;return 1;
}
static size_t omnix_checked_bytes(uint64_t count,size_t elem,size_t header,int64_t line,int64_t col){
    size_t body=0;
    if(count>(uint64_t)SIZE_MAX||!gc_mul_size((size_t)count,elem,&body)
       ||!gc_add_size(body,header,&body))omnix_trap(5,line,col);
    return body;
}
static uint64_t omnix_checked_add_u64(uint64_t a,uint64_t b,int64_t line,int64_t col){
    if(a>UINT64_MAX-b)omnix_trap(5,line,col);
    return a+b;
}
static uint64_t omnix_checked_mul_u64(uint64_t a,uint64_t b,int64_t line,int64_t col){
    if(a&&b>UINT64_MAX/a)omnix_trap(5,line,col);
    return a*b;
}
static uint64_t omnix_checked_double_u64(uint64_t v,int64_t line,int64_t col){
    if(v>UINT64_MAX/2)omnix_trap(5,line,col);
    return v*2;
}
static size_t gc_bucket(size_t n){ size_t i=n/16; return i<256?i:256; }
/* Sorted interval index + worklist, carved from the single metadata
 * allocation: index in gc_meta[0..count), worklist in
 * gc_meta[count..2*count). Non-NULL only during a collection (or a
 * direct index test). */
static gc_block **gc_meta=NULL;
static gc_block **gc_index=NULL;
static gc_block **gc_work=NULL;
static size_t gc_index_count=0, gc_work_len=0;
static uintptr_t gc_min_lo=0, gc_max_hi=0;
static int gc_mark_overflow=0;
static void gc_free_all(void){
    /* P0-3 lifecycle: unpoison swept payloads/chunks before free so a
     * later allocation reusing the address does not inherit stale
     * ASan shadow poison. */
    while(gc_head){gc_block*n=gc_head->next;if(!gc_head->pad){gc_unpoison_payload((void*)(gc_head+1),gc_head->size);free(gc_head);}gc_head=n;}
    for(int i=0;i<257;i++){
        while(gc_free_buckets[i]){gc_block*n=gc_free_buckets[i]->next;if(!gc_free_buckets[i]->pad){gc_unpoison_payload((void*)(gc_free_buckets[i]+1),gc_free_buckets[i]->size);free(gc_free_buckets[i]);}gc_free_buckets[i]=n;}
        while(gc_overflow_buckets[i]){gc_block*n=gc_overflow_buckets[i]->next;if(!gc_overflow_buckets[i]->pad){gc_unpoison_payload((void*)(gc_overflow_buckets[i]+1),gc_overflow_buckets[i]->size);free(gc_overflow_buckets[i]);}gc_overflow_buckets[i]=n;}
    }
    while(gc_chunks){gc_chunk*n=gc_chunks->next;gc_unpoison_payload(gc_chunks,GC_CHUNK_BYTES);free(gc_chunks);gc_chunks=n;}
    gc_chunk_cur=NULL;
    free(gc_meta);gc_meta=NULL;gc_index=NULL;gc_work=NULL;gc_index_count=0;gc_work_len=0;
    (void)gc_collections;(void)gc_aborted_collections;(void)gc_meta_fail_streak; /* diagnostics, read by tests */
}
static uintptr_t gc_block_lo(const gc_block *b){ return (uintptr_t)(b+1); }
static uintptr_t gc_block_hi(const gc_block *b){ return gc_block_lo(b)+(uintptr_t)b->size; }
static int gc_block_cmp(const void *a,const void *b){
    uintptr_t x=gc_block_lo(*(gc_block *const *)a);
    uintptr_t y=gc_block_lo(*(gc_block *const *)b);
    return (x>y)-(x<y);
}
static gc_block **gc_metadata_alloc(size_t count){
    size_t bytes;
    if(!gc_mul_size(count,2*sizeof(gc_block*),&bytes))return NULL;
#ifdef OMNIX_GC_TEST_HOOKS
    gc_test_metadata_attempts++;
    if(gc_test_fail_next_metadata){gc_test_fail_next_metadata=0;return NULL;}
#endif
    gc_block **meta=(gc_block**)malloc(bytes);
#ifdef OMNIX_GC_TEST_HOOKS
    if(meta)gc_test_metadata_allocs++;
#endif
    return meta;
}
/* Sort the index by block address (data lo = block+32, same order).
 * Large indexes use an 8-pass byte radix sort with the worklist half
 * of the metadata allocation as scratch: O(count) sequential passes,
 * no comparator callbacks and no allocation (glibc qsort may malloc
 * a merge buffer). Small indexes keep qsort. Returns 0 if the
 * registry length does not match count (counter desync): the caller
 * must abort fail-closed before touching any mark. */
static int gc_index_build(gc_block **meta,size_t count){
    gc_meta=meta;gc_index=meta;gc_work=meta+count;
    gc_index_count=count;gc_work_len=0;gc_mark_overflow=0;
    size_t i=0;
    for(gc_block *b=gc_head;b;b=b->next){
        if(i>=count)return 0;
        gc_index[i++]=b;
    }
    if(i!=count)return 0;
    if(count<2048){
        qsort(gc_index,count,sizeof(gc_block*),gc_block_cmp);
    }else{
        gc_block **src=gc_index,**dst=gc_work;
        for(int shift=0;shift<(int)(sizeof(uintptr_t)*8);shift+=8){
            size_t cnt[256]={0};
            for(size_t j=0;j<count;j++)cnt[((uintptr_t)src[j]>>shift)&0xFF]++;
            size_t sum=0;
            for(int j=0;j<256;j++){size_t c=cnt[j];cnt[j]=sum;sum+=c;}
            for(size_t j=0;j<count;j++){
                gc_block *b=src[j];
                dst[cnt[((uintptr_t)b>>shift)&0xFF]++]=b;
            }
            gc_block **t=src;src=dst;dst=t;
        }
        /* sizeof(uintptr_t)*8/8 passes is even on 32/64-bit: the
         * sorted index is back in gc_index. */
    }
    gc_min_lo=count?gc_block_lo(gc_index[0]):0;
    /* Intervals are disjoint and sorted, so hi is monotonic and the
     * last block's hi is the maximum. */
    gc_max_hi=count?gc_block_hi(gc_index[count-1]):0;
    return 1;
}
static void gc_index_teardown(void){
    free(gc_meta);gc_meta=NULL;gc_index=NULL;gc_work=NULL;
    gc_index_count=0;gc_work_len=0;gc_min_lo=0;gc_max_hi=0;gc_mark_overflow=0;
}
static void gc_mark_block(gc_block *b){
    if(b->mark)return;
    b->mark=1;
    if(gc_work_len>=gc_index_count){gc_mark_overflow=1;return;} /* unreachable: capacity==count, each block pushed once; fail-closed if broken */
    gc_work[gc_work_len++]=b;
}
static int gc_mark_ptr(uintptr_t v){
    if(!gc_index_count||v<gc_min_lo||v>gc_max_hi)return 0; /* v==gc_max_hi is one-past-the-end of the last block and marks it */
    /* Binary search: rightmost interval with lo<=v. No alignment
     * rejection: interior pointers at any byte offset are roots. */
    size_t lo_i=0,hi_i=gc_index_count;
    while(lo_i<hi_i){
        size_t mid=lo_i+(hi_i-lo_i)/2;
        if(gc_block_lo(gc_index[mid])<=v)lo_i=mid+1; else hi_i=mid;
    }
    int marked=0;
    if(lo_i>0){
        gc_block *b=gc_index[lo_i-1];
        if(v<=gc_block_hi(b)){gc_mark_block(b);marked=1;} /* v<hi: base/interior; v==hi: one-past-the-end */
    }
    if(lo_i>=2){
        gc_block *p=gc_index[lo_i-2];
        if(v==gc_block_hi(p)){gc_mark_block(p);marked=1;} /* neighbour ending where the next block begins */
    }
    if(lo_i<gc_index_count&&v==gc_block_lo(gc_index[lo_i])){
        gc_mark_block(gc_index[lo_i]);marked=1; /* defensive: exact start of the following interval */
    }
    return marked;
}
static void gc_scan_words(uintptr_t lo,uintptr_t hi){
    for(uintptr_t p=lo;p<hi;p+=sizeof(uintptr_t)){
        uintptr_t v;memcpy(&v,(const void*)p,sizeof v);gc_mark_ptr(v);
    }
}
static void gc_stack_bounds(uintptr_t *low,uintptr_t *high){
#if defined(_WIN32)
    /* No allocation; low is the current committed stack limit. */
    ULONG_PTR lo=0,hi=0;
    GetCurrentThreadStackLimits(&lo,&hi);
    if(lo&&hi&&hi>lo){*low=(uintptr_t)lo;*high=(uintptr_t)hi;return;}
#elif defined(__APPLE__)
    void *base=pthread_get_stackaddr_np(pthread_self());
    size_t sz=pthread_get_stacksize_np(pthread_self());
    if(base&&sz){*high=(uintptr_t)base;*low=*high-(uintptr_t)sz;return;}
#endif
    /* Linux: bounds cached at omnix_init_args, because
     * pthread_getattr_np may allocate and collection must not. */
    *low=(uintptr_t)gc_stack_limit;*high=(uintptr_t)gc_stack_base;
}
/* Real stack pointer. Taking the address of a local is not enough
 * under AddressSanitizer's use-after-return fake stack, where locals
 * live in a separate mapping; gc_collect detects that case (marker
 * outside the known stack bounds) and aborts fail-closed, so ASan
 * builds that need reclamation must run with
 * detect_stack_use_after_return=0. */
#if defined(_MSC_VER)
#define OMNIX_NOINLINE __declspec(noinline)
#elif defined(__GNUC__) || defined(__clang__)
#define OMNIX_NOINLINE __attribute__((noinline))
#else
#define OMNIX_NOINLINE
#endif
/* P0-5: must stay non-inlined (incl. LTO/LTCG): on MSVC x64/ARM64 the
 * scan bound is _AddressOfReturnAddress(); inlining into gc_collect
 * would shift it to gc_collect's caller and skip gc_collect locals.
 * Residual UNVERIFIED: Windows ARM64 compile/run, callee-saved vector
 * regs (xmm6-15/d8-d15), glibc PTR_MANGLE rbp in jmp_buf. */
static OMNIX_NOINLINE uintptr_t gc_current_sp(uintptr_t marker_addr){
    (void)marker_addr; /* used only on targets without an SP read below */
#if defined(__x86_64__) && (defined(__GNUC__) || defined(__clang__))
    uintptr_t sp;__asm__ volatile("mov %%rsp,%0":"=r"(sp));return sp;
#elif defined(__aarch64__) && (defined(__GNUC__) || defined(__clang__))
    uintptr_t sp;__asm__ volatile("mov %0,sp":"=r"(sp));return sp;
#elif defined(_MSC_VER) && (defined(_M_X64) || defined(_M_ARM64))
    return (uintptr_t)_AddressOfReturnAddress();
#else
    return marker_addr;
#endif
}
static void gc_backoff(void){
    gc_aborted_collections++;
    gc_since=0; /* do not retry until threshold more bytes are allocated */
    if(gc_threshold<GC_THRESHOLD_MAX){
        gc_threshold*=2;
        if(gc_threshold>GC_THRESHOLD_MAX)gc_threshold=GC_THRESHOLD_MAX;
    }
}
/* Release fully-dead retired chunks to the OS when overflow
 * retention grows past the threshold. One pass over the dead lists:
 * releasable chunks are flagged (used=SIZE_MAX, a retired chunk is
 * never carved again), their blocks are unlinked from the free and
 * overflow buckets with accounting adjusted, then the chunks are
 * freed. Runs at the end of a sweep, only when overflow is large. */
static void gc_release_dead_chunks(void){
    if(gc_overflow_bytes<=GC_OVERFLOW_RELEASE)return;
    int any=0;
    for(gc_chunk *ch=gc_chunks;ch;ch=ch->next){
        if(ch!=gc_chunk_cur&&ch->carved&&ch->dead==ch->carved){
            ch->used=SIZE_MAX;any=1;
        }
    }
    if(!any)return;
    for(int i=0;i<257;i++){
        gc_block **pp=&gc_free_buckets[i];
        while(*pp){
            gc_block *b=*pp;
            if(b->pad&&((gc_chunk*)(uintptr_t)b->pad)->used==SIZE_MAX){
                *pp=b->next;gc_free_bytes-=(uint64_t)b->size;
            }else pp=&b->next;
        }
        pp=&gc_overflow_buckets[i];
        while(*pp){
            gc_block *b=*pp;
            if(b->pad&&((gc_chunk*)(uintptr_t)b->pad)->used==SIZE_MAX){
                *pp=b->next;gc_overflow_bytes-=(uint64_t)b->size;
            }else pp=&b->next;
        }
    }
    gc_chunk **pp=&gc_chunks;
    while(*pp){
        gc_chunk *ch=*pp;
        if(ch->used==SIZE_MAX){*pp=ch->next;gc_unpoison_payload(ch,GC_CHUNK_BYTES);free(ch);} /* P0-3: unpoison before chunk free */
        else pp=&ch->next;
    }
}
/* Returns 1 if a collection completed (sweep done), 0 if it aborted
 * fail-closed (nothing swept, accounting untouched). */
static int gc_collect(void){
    size_t count=(size_t)gc_registered;
    if(count==0){
        gc_since=0;gc_threshold=GC_THRESHOLD_MIN;gc_meta_fail_streak=0;
        gc_collections++;return 1;
    }
    /* Validate root bounds before touching any mark: without a known
     * stack range, sweeping could free stack-only roots. */
    volatile char marker=0;(void)marker;
    uintptr_t marker_addr=(uintptr_t)&marker;
    /* volatile: these are live across setjmp below. */
    volatile uintptr_t sp=gc_current_sp(marker_addr)&~(uintptr_t)(sizeof(uintptr_t)-1);
    uintptr_t low=0,high=0;
    gc_stack_bounds(&low,&high);
    if(low&&high&&(marker_addr<low||marker_addr>=high)){gc_backoff();return 0;} /* fake stack / foreign stack: roots not reliably scannable */
    volatile uintptr_t scan_lo=sp;
    volatile uintptr_t scan_hi=high&~(uintptr_t)(sizeof(uintptr_t)-1);
    if(gc_stack_scan_hi&&(uintptr_t)gc_stack_scan_hi>sp
       &&(uintptr_t)gc_stack_scan_hi<scan_hi)
        scan_hi=(uintptr_t)gc_stack_scan_hi&~(uintptr_t)(sizeof(uintptr_t)-1);
    if(low){
        uintptr_t aligned_low=(low+(sizeof(uintptr_t)-1))&~(uintptr_t)(sizeof(uintptr_t)-1);
        if(scan_lo<aligned_low)scan_lo=aligned_low;
    }
    if(high<=sp||scan_hi<=scan_lo){gc_backoff();return 0;}
    gc_block **meta=gc_metadata_alloc(count);
    if(!meta){gc_meta_fail_streak++;gc_backoff();return 0;}
    if(!gc_index_build(meta,count)){gc_index_teardown();gc_backoff();return 0;} /* registry/counter desync: never sweep */
    for(size_t i=0;i<count;i++)gc_index[i]->mark=0;
    jmp_buf regs;
    memset(&regs,0,sizeof regs); /* setjmp writes only part of jmp_buf; scanning an uninitialized tail would retain blocks via stale stack copies */
    setjmp(regs);
    gc_unpoison((uintptr_t)regs,(uintptr_t)regs+sizeof regs);
    gc_scan_words((uintptr_t)regs&~(uintptr_t)(sizeof(uintptr_t)-1),
                  ((uintptr_t)regs+sizeof regs)&~(uintptr_t)(sizeof(uintptr_t)-1));
    gc_unpoison(scan_lo,scan_hi);
    gc_scan_words(scan_lo,scan_hi);
    while(gc_work_len){
        gc_block *b=gc_work[--gc_work_len];
        uintptr_t lo=gc_block_lo(b);
        gc_scan_words(lo,lo+(b->size&~(sizeof(uintptr_t)-1)));
    }
    if(gc_mark_overflow){gc_index_teardown();gc_backoff();return 0;} /* incomplete marking: never sweep */
    /* Sweep via the sorted index (sequential, address order) rather
     * than chasing the registry list; marked blocks are relinked as
     * the new registry in address order. */
    uint64_t live=0;
    size_t marked=0;
    gc_block *new_head=NULL,**tail=&new_head;
    for(size_t i=0;i<count;i++){
        gc_block *b=gc_index[i];
        if(b->mark){
            live=live>UINT64_MAX-(uint64_t)b->size?UINT64_MAX:live+(uint64_t)b->size;
            b->next=NULL;*tail=b;tail=&b->next;marked++;
        }else if(b->pad){
            gc_poison_payload((void*)(b+1),b->size);
            gc_chunk *ch=(gc_chunk*)(uintptr_t)b->pad;
            ch->dead++;
            if((uint64_t)b->size<=GC_FREE_CAP-gc_free_bytes){
                size_t bi=gc_bucket(b->size);
                b->next=gc_free_buckets[bi];gc_free_buckets[bi]=b;
                gc_free_bytes+=(uint64_t)b->size;
            }else{
                size_t bi=gc_bucket(b->size);
                b->next=gc_overflow_buckets[bi];gc_overflow_buckets[bi]=b;
                gc_overflow_bytes+=(uint64_t)b->size;
            }
        }else if((uint64_t)b->size<=GC_FREE_CAP-gc_free_bytes){
            gc_poison_payload((void*)(b+1),b->size);
            size_t bi=gc_bucket(b->size);
            b->next=gc_free_buckets[bi];gc_free_buckets[bi]=b;
            gc_free_bytes+=(uint64_t)b->size;
        }else free(b);
    }
    gc_head=new_head;gc_registered=marked;
    gc_index_teardown();
    gc_live=live; /* invariant: sum of registered block capacities */
    gc_since=0;gc_meta_fail_streak=0;gc_collections++;
    gc_threshold=live<=GC_THRESHOLD_MIN/2?GC_THRESHOLD_MIN
        :(live>GC_THRESHOLD_MAX/2?GC_THRESHOLD_MAX:live*2);
    gc_release_dead_chunks();
    return 1;
}
/* Head of the size-class free list (or overflow list) if it can serve
 * n within the live-byte budget. Budget is checked against the actual
 * capacity that will be registered (a reused block may be larger
 * than n); a reuse candidate that would exceed the budget is ignored
 * so a fresh n-byte block can still fit. */
static gc_block *gc_reuse_peek(size_t n,int *from_overflow){
    for(int list=0;list<2;list++){
        gc_block *head=list?gc_overflow_buckets[gc_bucket(n)]
                           :gc_free_buckets[gc_bucket(n)];
        if(head&&head->size>=n&&head->size<=n+4096
           &&gc_live<=OMNIX_HEAP_BUDGET
           &&(uint64_t)head->size<=OMNIX_HEAP_BUDGET-gc_live){
            *from_overflow=list;
            return head;
        }
    }
    *from_overflow=0;
    return NULL;
}
static gc_block *gc_reuse_take(size_t n){
    int from_overflow=0;
    gc_block *b=gc_reuse_peek(n,&from_overflow);
    if(!b)return NULL;
    if(from_overflow){
        gc_overflow_buckets[gc_bucket(n)]=b->next;
        gc_overflow_bytes-=(uint64_t)b->size;
    }else{
        gc_free_buckets[gc_bucket(n)]=b->next;
        gc_free_bytes-=(uint64_t)b->size;
    }
    if(b->pad)((gc_chunk*)(uintptr_t)b->pad)->dead--;
    gc_unpoison_payload((void*)(b+1),b->size);
    return b;
}
/* Carve a small block from the current chunk, starting a new chunk
 * when it does not fit. NULL only if the chunk malloc fails. */
static gc_block *gc_carve(size_t n){
    size_t need=sizeof(gc_block)+n; /* both 16-multiples */
    gc_chunk *ch=gc_chunk_cur;
    if(!ch||ch->used+need>GC_CHUNK_BYTES){
        ch=(gc_chunk*)malloc(GC_CHUNK_BYTES);
        if(!ch)return NULL;
        ch->next=gc_chunks;ch->used=sizeof(gc_chunk);
        ch->carved=0;ch->dead=0;
        gc_chunks=ch;gc_chunk_cur=ch;
    }
    gc_block *b=(gc_block*)((char*)ch+ch->used);
    ch->used+=need;ch->carved++;
    b->size=n;b->pad=(uint64_t)(uintptr_t)ch;
    return b;
}
static void *omnix_alloc(size_t n,int64_t line,int64_t col){
    if(n==0)n=8;
    if(n>SIZE_MAX-15-sizeof(gc_block))omnix_trap(5,line,col);
    n=(n+15)&~(size_t)15;
    static int gc_atexit_done=0; if(!gc_atexit_done){gc_atexit_done=1;atexit(gc_free_all);}
    /* Fast path: small slab carve with no collection due, budget
     * headroom, and no reusable block waiting. Identical accounting
     * and registration to the general path below. */
    if(n<=GC_SLAB_MAX&&gc_since<=gc_threshold
       &&gc_live<=OMNIX_HEAP_BUDGET-(uint64_t)n
       &&!gc_free_buckets[gc_bucket(n)]&&!gc_overflow_buckets[gc_bucket(n)]){
        gc_block *b=gc_carve(n);
        if(b){
            b->mark=1;b->next=gc_head;gc_head=b;gc_registered++;
            gc_live+=(uint64_t)b->size;gc_since+=(uint64_t)b->size;
            memset((void*)(b+1),0,b->size); /* P0-4: no uninitialized slack for GC scan */
            return (void*)(b+1);
        }
    }
    if(gc_since>gc_threshold)gc_collect();
    /* If an allocation still exceeds the budget after a collection
     * attempt (including an aborted one), trap rather than sweeping
     * blind. */
    int from_overflow=0;
    gc_block *reuse=gc_reuse_peek(n,&from_overflow);
    size_t actual=reuse?reuse->size:n;
    if(gc_live>OMNIX_HEAP_BUDGET||(uint64_t)actual>OMNIX_HEAP_BUDGET-gc_live){
        gc_collect();
        reuse=gc_reuse_peek(n,&from_overflow);
        actual=reuse?reuse->size:n;
        if(gc_live>OMNIX_HEAP_BUDGET||(uint64_t)actual>OMNIX_HEAP_BUDGET-gc_live)
            omnix_trap(5,line,col);
    }
    gc_block *b=NULL;
    if(reuse)b=gc_reuse_take(n); /* peeked head; single-threaded, still there */
    else if(n<=GC_SLAB_MAX)b=gc_carve(n);
    if(!b&&n>GC_SLAB_MAX){
        b=(gc_block*)malloc(sizeof(gc_block)+n);
        if(b){b->size=n;b->pad=0;}
    }
    if(!b){
        /* Chunk/malloc failure: collect, retry reuse, then retry
         * carving and a plain malloc (a 64 KiB chunk can fail where
         * a small malloc succeeds), then trap. */
        gc_collect();
        b=gc_reuse_take(n);
        if(!b&&n<=GC_SLAB_MAX)b=gc_carve(n);
        if(!b){
            b=(gc_block*)malloc(sizeof(gc_block)+n);
            if(b){b->size=n;b->pad=0;}
        }
    }
    if(!b)omnix_trap(5,line,col);
    b->mark=1; /* newborn; the next collection clears and re-derives marks from roots */
    b->next=gc_head;gc_head=b;gc_registered++;
    gc_live+=(uint64_t)b->size; /* account capacity, not the request: sweep recomputes the same sum */
    gc_since=gc_since>UINT64_MAX-(uint64_t)b->size?UINT64_MAX:gc_since+(uint64_t)b->size;
    memset((void*)(b+1),0,b->size); /* P0-4: zeroed slack, incl. reused blocks */
    return (void*)(b+1);
}
static omnix_string *str_new(const char *bytes,uint64_t len,int64_t line,int64_t col){
    omnix_string *s=(omnix_string*)omnix_alloc(omnix_checked_bytes(len,1,sizeof(uint64_t),line,col),line,col);
    s->len=len; if(len)memcpy(s->bytes,bytes,(size_t)len); return s;
}
static int g_argc=0; static char **g_argv=NULL;
void omnix_init_args(int argc,char **argv){
#if defined(__linux__)
    { pthread_attr_t at; void*addr=NULL; size_t sz=0;
      if(pthread_getattr_np(pthread_self(),&at)==0){
        if(pthread_attr_getstack(&at,&addr,&sz)==0&&addr&&sz){
            gc_stack_limit=addr;gc_stack_base=(char*)addr+sz;
        }
        pthread_attr_destroy(&at); } }
#elif defined(__APPLE__)
    { void *base=pthread_get_stackaddr_np(pthread_self());
      size_t sz=pthread_get_stacksize_np(pthread_self());
      if(base&&sz){gc_stack_base=base;gc_stack_limit=(char*)base-sz;} }
#elif defined(_WIN32)
    { ULONG_PTR lo=0,hi=0; GetCurrentThreadStackLimits(&lo,&hi);
      if(lo&&hi&&hi>lo){gc_stack_limit=(void*)(uintptr_t)lo;gc_stack_base=(void*)(uintptr_t)hi;} }
#endif
    /* No guessed fallback: if bounds are unknown, gc_collect aborts
     * fail-closed (and the budget traps) rather than scanning or
     * sweeping blind. gc_stack_bounds re-queries on Windows/macOS.
     * Cap the scan at argv when it lies inside the stack: every root
     * frame is below argv, and the argv/env/auxv words above main
     * would otherwise retain blocks by coincidence. */
    if(argv&&gc_stack_limit&&gc_stack_base
       &&(uintptr_t)argv>(uintptr_t)gc_stack_limit
       &&(uintptr_t)argv<(uintptr_t)gc_stack_base)
        gc_stack_scan_hi=(void*)argv;
#ifdef _WIN32
    _setmode(_fileno(stdout),_O_BINARY); _setmode(_fileno(stderr),_O_BINARY);
#endif
    g_argc=argc; g_argv=argv;
}
static void fmt_float(double v,char *buf,size_t n){
    if(isnan(v)){snprintf(buf,n,"NaN");return;}
    if(isinf(v)){snprintf(buf,n,"%s",v>0?"inf":"-inf");return;}
    snprintf(buf,n,"%.6f",v);
    char *dot=strchr(buf,'.');
    if(dot){ char *e=buf+strlen(buf)-1; while(e>dot&&*e=='0')*e--='\0'; if(e==dot){e[1]='0';e[2]='\0';} }
}
static double bits_f64(uint64_t b){double d;memcpy(&d,&b,8);return d;}
static uint64_t f64_bits(double d){uint64_t b;memcpy(&b,&d,8);return b;}
static void print_value(uint64_t v,uint64_t kind);
static void print_string_raw(const omnix_string *s){ if(s->len)fwrite(s->bytes,1,(size_t)s->len,stdout); }
static void print_value(uint64_t v,uint64_t kind){
    char buf[512];
    switch(kind){
        case K_INT: printf("%lld",(long long)(int64_t)v); break;
        case K_UINT: printf("%llu",(unsigned long long)v); break;
        case K_FLOAT: fmt_float(bits_f64(v),buf,sizeof buf); fputs(buf,stdout); break;
        case K_BOOL: fputs(v?"true":"false",stdout); break;
        case K_STRING: print_string_raw((omnix_string*)(uintptr_t)v); break;
        case K_LIST_INT: case K_LIST_STRING: case K_LIST_FLOAT: case K_LIST_BOOL: {
            omnix_list *l=(omnix_list*)((omnix_cell*)(uintptr_t)v)->impl;
            uint64_t ek=kind==K_LIST_INT?K_INT:kind==K_LIST_STRING?K_STRING:kind==K_LIST_FLOAT?K_FLOAT:K_BOOL;
            putchar('[');
            for(uint64_t i=0;i<l->len;i++){if(i)fputs(", ",stdout);print_value(l->elems[i],ek);}
            putchar(']'); break; }
        case K_MAP_INT: case K_MAP_STRING: {
            omnix_map *m=(omnix_map*)((omnix_cell*)(uintptr_t)v)->impl; putchar('{');
            for(uint64_t i=0;i<m->len;i++){if(i)fputs(", ",stdout);
                print_string_raw(m->entries[i].key);fputs(": ",stdout);
                print_value(m->entries[i].val,kind==K_MAP_INT?K_INT:K_STRING);}
            putchar('}'); break; }
        case K_OPTION: {
            omnix_tagged *t=(omnix_tagged*)(uintptr_t)v;
            if(t->tag){fputs("Some(",stdout);print_value(t->payload,t->kind);putchar(')');}
            else fputs("None",stdout); break; }
        case K_RESULT: {
            omnix_tagged *t=(omnix_tagged*)(uintptr_t)v;
            if(t->tag){fputs("Ok(",stdout);print_value(t->payload,t->kind);putchar(')');}
            else{fputs("Err(",stdout);print_string_raw((omnix_string*)(uintptr_t)t->payload);putchar(')');}
            break; }
        case K_RECORD: {
            omnix_record *r=(omnix_record*)(uintptr_t)v; putchar('(');
            for(uint64_t i=0;i<r->n;i++){if(i)fputs(", ",stdout);print_value(r->fields[i],r->fields[r->n+i]);}
            putchar(')'); break; }
        case K_ENUM: {
            omnix_enum *e=(omnix_enum*)(uintptr_t)v;
            printf("Variant%llu",(unsigned long long)e->tag);
            if(e->has){putchar('(');print_value(e->payload,e->kind);putchar(')');}
            break; }
        default: printf("%llu",(unsigned long long)v); break;
    }
}
void omnix_print_typed(uint64_t v,uint64_t kind){ print_value(v,kind); putchar('\n'); }
void omnix_print_i64(int64_t v){printf("%lld\n",(long long)v);}
void omnix_print_bool(int8_t v){printf("%s\n",v?"true":"false");}
void omnix_print_string(const omnix_string *s){print_string_raw(s);putchar('\n');}
omnix_string *omnix_string_concat(const omnix_string *a,const omnix_string *b,int64_t limit,int64_t line,int64_t col){
    /* Strings are immutable: empty-operand identity is safe and avoids
     * allocation (small-string fast path; full SSO would change the
     * pointer ABI and is deferred - see G4 perf report). */
    if(a->len==0)return (omnix_string*)b;
    if(b->len==0)return (omnix_string*)a;
    if(a->len>UINT64_MAX-b->len)omnix_trap(3,line,col);
    uint64_t total=a->len+b->len;
    if(limit>=0&&total>(uint64_t)limit)omnix_trap(3,line,col);
    omnix_string *out=(omnix_string*)omnix_alloc(omnix_checked_bytes(total,1,sizeof(uint64_t),line,col),line,col);
    out->len=total;
    if(total<=32){uint64_t o=0;for(uint64_t i=0;i<a->len;i++)out->bytes[o++]=a->bytes[i];for(uint64_t i=0;i<b->len;i++)out->bytes[o++]=b->bytes[i];}
    else{if(a->len)memcpy(out->bytes,a->bytes,(size_t)a->len);
    if(b->len)memcpy(out->bytes+a->len,b->bytes,(size_t)b->len);}
    return out;
}
int8_t omnix_string_eq(const omnix_string *a,const omnix_string *b){
    if(a==b)return 1;
    if(a->len!=b->len)return 0;
    if(a->len==0)return 1;
    if(a->len>=8){uint64_t x,y,x2,y2;memcpy(&x,a->bytes,8);memcpy(&y,b->bytes,8);memcpy(&x2,a->bytes+a->len-8,8);memcpy(&y2,b->bytes+b->len-8,8);if(x!=y||x2!=y2)return 0;if(a->len<=16)return 1;return memcmp(a->bytes+8,b->bytes+8,(size_t)a->len-16)==0?1:0;}
    for(uint64_t i=0;i<a->len;i++)if(a->bytes[i]!=b->bytes[i])return 0;
    return 1;
}
/* ---- G4 builtins: uint64_t omnix_b_<name>(args..., line, col) ---- */
#define B(name) uint64_t omnix_b_##name
static omnix_list *list_impl_new(uint64_t cap,int64_t line,int64_t col){
    omnix_list *l=(omnix_list*)omnix_alloc(omnix_checked_bytes(cap,sizeof(uint64_t),sizeof(omnix_list),line,col),line,col);
    l->len=0;l->cap=cap;return l;
}
static uint64_t list_new(uint64_t cap,int64_t line,int64_t col){
    omnix_cell *c=(omnix_cell*)omnix_alloc(sizeof(omnix_cell),line,col);
    c->impl=list_impl_new(cap,line,col); return (uint64_t)(uintptr_t)c;
}
#define L(lv) ((omnix_list*)((omnix_cell*)(uintptr_t)(lv))->impl)
static void list_grow(uint64_t lv,int64_t line,int64_t col){
    omnix_cell *c=(omnix_cell*)(uintptr_t)lv; omnix_list *l=(omnix_list*)c->impl;
    if(l->len<l->cap)return;
    uint64_t nc=l->cap?omnix_checked_double_u64(l->cap,line,col):8;
    omnix_list *n=list_impl_new(nc,line,col);
    n->len=l->len; memcpy(n->elems,l->elems,l->len*sizeof(uint64_t));
    c->impl=n; /* old block stays in arena until exit; aliases see new impl */
}
B(assert)(uint64_t v,int64_t line,int64_t col){if(!v)omnix_trap(8,line,col);return 0;}
B(list_int)(int64_t line,int64_t col){return (uint64_t)(uintptr_t)list_new(8,line,col);}
B(list_string)(int64_t line,int64_t col){return omnix_b_list_int(line,col);}
B(list_float)(int64_t line,int64_t col){return omnix_b_list_int(line,col);}
B(list_bool)(int64_t line,int64_t col){return omnix_b_list_int(line,col);}
static uint64_t list_push(uint64_t lv,uint64_t v,int64_t line,int64_t col){
    omnix_list *l=L(lv);
    if(l->len<l->cap){l->elems[l->len++]=v;return 0;}
    list_grow(lv,line,col); l=L(lv);
    l->elems[l->len++]=v; return 0;
}
static uint64_t list_snapshot(uint64_t lv,int64_t line,int64_t col){
    omnix_list*l=L(lv); uint64_t nv=list_new(l->len?l->len:8,line,col);
    omnix_list*n=L(nv); n->len=l->len; memcpy(n->elems,l->elems,l->len*sizeof(uint64_t)); return nv;}
/* B2-1: List -> Array<T,N> conversion: fresh copy (no mutable alias
 * to the source list), trap OMX-RUNTIME-003 unless length is exactly N. */
uint64_t omnix_array_from_list(uint64_t lv,int64_t n,int64_t line,int64_t col){
    omnix_list*l=L(lv);
    if(n<=0||l->len!=(uint64_t)n)omnix_trap(0,line,col);
    return list_snapshot(lv,line,col);}
B(snapshot_int)(uint64_t l,int64_t line,int64_t col){return list_snapshot(l,line,col);}
B(snapshot_string)(uint64_t l,int64_t line,int64_t col){return list_snapshot(l,line,col);}
B(snapshot_float)(uint64_t l,int64_t line,int64_t col){return list_snapshot(l,line,col);}
B(snapshot_bool)(uint64_t l,int64_t line,int64_t col){return list_snapshot(l,line,col);}
B(push_int)(uint64_t l,uint64_t v,int64_t line,int64_t col){return list_push(l,v,line,col);}
B(push_string)(uint64_t l,uint64_t v,int64_t line,int64_t col){return list_push(l,v,line,col);}
B(push_float)(uint64_t l,uint64_t v,int64_t line,int64_t col){return list_push(l,v,line,col);}
B(push_bool)(uint64_t l,uint64_t v,int64_t line,int64_t col){return list_push(l,v,line,col);}
static omnix_tagged *tagged_new(uint64_t tag,uint64_t payload,uint64_t kind,int64_t line,int64_t col){
    omnix_tagged *t=(omnix_tagged*)omnix_alloc(sizeof(omnix_tagged),line,col);
    t->tag=tag;t->payload=payload;t->kind=kind;return t;
}
static uint64_t some_of(uint64_t v,uint64_t kind,int64_t line,int64_t col){
    return (uint64_t)(uintptr_t)tagged_new(1,v,kind,line,col);}
static uint64_t none_of(uint64_t kind,int64_t line,int64_t col){
    return (uint64_t)(uintptr_t)tagged_new(0,0,kind,line,col);}
static uint64_t list_pop(uint64_t lv,uint64_t kind,int64_t line,int64_t col){
    omnix_list*l=L(lv);
    if(!l->len)return none_of(kind,line,col);
    uint64_t v=l->elems[--l->len];
    l->elems[l->len]=0; /* P0-4: popped slot must not retain the value */
    return some_of(v,kind,line,col);
}
B(pop_int)(uint64_t lv,int64_t line,int64_t col){return list_pop(lv,K_INT,line,col);}
B(pop_string)(uint64_t lv,int64_t line,int64_t col){return list_pop(lv,K_STRING,line,col);}
static uint64_t list_get(uint64_t lv,int64_t i,uint64_t kind,int trap,int64_t line,int64_t col){
    omnix_list*l=L(lv);
    if(i<0||(uint64_t)i>=l->len){ if(trap)omnix_trap(4,line,col); return none_of(kind,line,col); }
    return trap?l->elems[i]:some_of(l->elems[i],kind,line,col);
}
B(get_int)(uint64_t l,uint64_t i,int64_t line,int64_t col){return list_get(l,(int64_t)i,K_INT,0,line,col);}
B(get_string)(uint64_t l,uint64_t i,int64_t line,int64_t col){return list_get(l,(int64_t)i,K_STRING,0,line,col);}
B(get_float)(uint64_t l,uint64_t i,int64_t line,int64_t col){return list_get(l,(int64_t)i,K_FLOAT,0,line,col);}
B(get_bool)(uint64_t l,uint64_t i,int64_t line,int64_t col){return list_get(l,(int64_t)i,K_BOOL,0,line,col);}
B(index_int)(uint64_t l,uint64_t i,int64_t line,int64_t col){return list_get(l,(int64_t)i,K_INT,1,line,col);}
B(index_string)(uint64_t l,uint64_t i,int64_t line,int64_t col){return list_get(l,(int64_t)i,K_STRING,1,line,col);}
B(index_float)(uint64_t l,uint64_t i,int64_t line,int64_t col){return list_get(l,(int64_t)i,K_FLOAT,1,line,col);}
B(index_bool)(uint64_t l,uint64_t i,int64_t line,int64_t col){return list_get(l,(int64_t)i,K_BOOL,1,line,col);}
static uint64_t list_set(uint64_t lv,int64_t i,uint64_t v,int trap,int64_t line,int64_t col){
    omnix_list*l=L(lv);
    if(i<0||(uint64_t)i>=l->len){if(trap)omnix_trap(4,line,col);return 0;}
    l->elems[i]=v; return 1;
}
B(set_int)(uint64_t l,uint64_t i,uint64_t v,int64_t line,int64_t col){return list_set(l,(int64_t)i,v,0,line,col);}
B(set_string)(uint64_t l,uint64_t i,uint64_t v,int64_t line,int64_t col){return list_set(l,(int64_t)i,v,0,line,col);}
B(index_set_int)(uint64_t l,uint64_t i,uint64_t v,int64_t line,int64_t col){list_set(l,(int64_t)i,v,1,line,col);return 0;}
B(index_set_string)(uint64_t l,uint64_t i,uint64_t v,int64_t line,int64_t col){list_set(l,(int64_t)i,v,1,line,col);return 0;}
static uint64_t list_remove(uint64_t lv,int64_t i,uint64_t kind,int64_t line,int64_t col){
    omnix_list*l=L(lv);
    if(i<0||(uint64_t)i>=l->len)return none_of(kind,line,col);
    uint64_t v=l->elems[i];
    memmove(&l->elems[i],&l->elems[i+1],(l->len-(uint64_t)i-1)*sizeof(uint64_t));
    l->len--; l->elems[l->len]=0; /* P0-4: clear duplicated tail */
    return some_of(v,kind,line,col);
}
B(remove_int)(uint64_t l,uint64_t i,int64_t line,int64_t col){return list_remove(l,(int64_t)i,K_INT,line,col);}
B(remove_string)(uint64_t l,uint64_t i,int64_t line,int64_t col){return list_remove(l,(int64_t)i,K_STRING,line,col);}
static uint64_t list_len(uint64_t lv){return L(lv)->len;}
B(len_int)(uint64_t l,int64_t line,int64_t col){(void)line;(void)col;return list_len(l);}
B(len_string)(uint64_t l,int64_t line,int64_t col){(void)line;(void)col;return list_len(l);}
B(len_float)(uint64_t l,int64_t line,int64_t col){(void)line;(void)col;return list_len(l);}
B(len_bool)(uint64_t l,int64_t line,int64_t col){(void)line;(void)col;return list_len(l);}
static int cmp_i64(const void*a,const void*b){int64_t x=(int64_t)*(const uint64_t*)a,y=(int64_t)*(const uint64_t*)b;return (x>y)-(x<y);}
static int cmp_str(const void*a,const void*b){
    const omnix_string*x=(const omnix_string*)(uintptr_t)*(const uint64_t*)a;
    const omnix_string*y=(const omnix_string*)(uintptr_t)*(const uint64_t*)b;
    uint64_t n=x->len<y->len?x->len:y->len; int c=n?memcmp(x->bytes,y->bytes,(size_t)n):0;
    if(c)return c; return (x->len>y->len)-(x->len<y->len);
}

/* LSD radix sort (4x16-bit) for int lists: no comparator callbacks.
 * Aux buffer is plain malloc (not GC-registered, freed before return);
 * on allocation failure fall back to qsort, so sort never traps where
 * it did not before. Sign bit flipped in the top pass for signed order. */
static void sort_int_radix(uint64_t *a,uint64_t n){
    uint64_t *buf=(uint64_t*)malloc((size_t)n*sizeof(uint64_t)+65536*sizeof(uint32_t));
    if(!buf){qsort(a,(size_t)n,sizeof(uint64_t),cmp_i64);return;}
    uint32_t *cnt=(uint32_t*)(buf+n);
    uint64_t *src=a,*dst=buf;
    for(int pass=0;pass<4;pass++){
        memset(cnt,0,65536*sizeof(uint32_t));
        int shift=pass*16;
        /* top pass flips the sign bit so signed order = unsigned order */
        uint64_t flip=pass==3?0x8000:0;
        for(uint64_t i=0;i<n;i++)cnt[((src[i]>>shift)^flip)&0xFFFF]++;
        uint64_t sum=0;
        for(int i=0;i<65536;i++){uint64_t c=cnt[i];cnt[i]=(uint32_t)sum;sum+=c;}
        for(uint64_t i=0;i<n;i++){uint64_t k=src[i];dst[cnt[((k>>shift)^flip)&0xFFFF]++]=k;}
        uint64_t *t=src;src=dst;dst=t;
    }
    /* 4 passes: result back in a */
    free(buf);
}
B(sort_int)(uint64_t lv,int64_t line,int64_t col){(void)line;(void)col;omnix_list*l=L(lv);
    if(l->len>64&&l->len<=0xFFFFFFFFULL&&l->len<=(uint64_t)(SIZE_MAX/16))sort_int_radix(l->elems,l->len);
    else if(l->len>1)qsort(l->elems,(size_t)l->len,sizeof(uint64_t),cmp_i64);return 0;}
B(sort_string)(uint64_t lv,int64_t line,int64_t col){(void)line;(void)col;omnix_list*l=L(lv);
    if(l->len>1)qsort(l->elems,(size_t)l->len,sizeof(uint64_t),cmp_str);return 0;}
B(contains_int)(uint64_t lv,uint64_t v,int64_t line,int64_t col){(void)line;(void)col;omnix_list*l=L(lv);
    for(uint64_t i=0;i<l->len;i++)if(l->elems[i]==v)return 1;return 0;}
B(contains_string)(uint64_t lv,uint64_t v,int64_t line,int64_t col){(void)line;(void)col;omnix_list*l=L(lv);
    for(uint64_t i=0;i<l->len;i++)if(omnix_string_eq((omnix_string*)(uintptr_t)l->elems[i],(omnix_string*)(uintptr_t)v))return 1;return 0;}
B(range)(uint64_t a,uint64_t b,int64_t line,int64_t col){
    int64_t x=(int64_t)a,y=(int64_t)b;
    uint64_t span=y>x?(uint64_t)y-(uint64_t)x:0; /* unsigned: no signed-overflow UB */
    if(span>10000000)omnix_trap(3,line,col);
    uint64_t lv=list_new(span?span:8,line,col);
    omnix_list*l=L(lv);
    for(int64_t i=x;i<y;i++)l->elems[l->len++]=(uint64_t)i;
    return lv;
}
static uint64_t map_seed(void){
    /* A8: CSPRNG seed (getrandom / arc4random_buf / BCryptGenRandom);
     * ASLR mix only as last-resort fallback if OS RNG unavailable. */
    static uint64_t seed=0;
    if(!seed){
#if defined(__linux__)
        if(getrandom(&seed,sizeof seed,0)!=(ssize_t)sizeof seed) seed=0;
#elif defined(__APPLE__)
        arc4random_buf(&seed,sizeof seed);
#elif defined(_WIN32)
        if(BCryptGenRandom(NULL,(PUCHAR)&seed,sizeof seed,BCRYPT_USE_SYSTEM_PREFERRED_RNG)!=0) seed=0;
#endif
        if(!seed){ seed=(uint64_t)(uintptr_t)&seed^((uint64_t)(uintptr_t)gc_head<<17);
            seed^=seed>>33; seed*=0xff51afd7ed558ccdULL; seed^=seed>>33; }
        if(!seed)seed=1;
    }
    return seed;
}
static uint64_t map_hash(const omnix_string*k){
    /* Seeded FNV-1a (A8: per-process seed from ASLR addresses defeats
     * precomputed collision sets; iteration order is insertion order
     * regardless of hash, so seeding is unobservable semantically). */
    uint64_t h=(1469598103934665603ULL^map_seed())^(k->len*1099511628211ULL);
    uint64_t i=0;
    for(;i+8<=k->len;i+=8){uint64_t w;memcpy(&w,k->bytes+i,8);h^=w;h*=1099511628211ULL;h^=h>>29;}
    for(;i<k->len;i++){h^=(unsigned char)k->bytes[i];h*=1099511628211ULL;}
    h^=h>>32; return h;
}
static void map_reindex(omnix_map*m,uint64_t slot_cap,int64_t line,int64_t col){
    size_t slot_bytes=omnix_checked_bytes(slot_cap,sizeof(uint64_t),0,line,col);
    uint64_t*slots=(uint64_t*)omnix_alloc(slot_bytes,line,col);
    memset(slots,0,slot_bytes);
    for(uint64_t i=0;i<m->len;i++){
        uint64_t pos=map_hash(m->entries[i].key)&(slot_cap-1);
        while(slots[pos])pos=(pos+1)&(slot_cap-1);
        slots[pos]=i+1;
    }
    m->slots=slots;m->slot_cap=slot_cap;
}
static omnix_map *map_new(int64_t line,int64_t col){
    omnix_map*m=(omnix_map*)omnix_alloc(omnix_checked_bytes(8,sizeof(omnix_entry),sizeof(omnix_map),line,col),line,col);
    m->len=0;m->cap=8;m->slots=NULL;m->slot_cap=0;map_reindex(m,16,line,col);return m;
}
static uint64_t map_cell_new(int64_t line,int64_t col){
    omnix_cell*c=(omnix_cell*)omnix_alloc(sizeof(omnix_cell),line,col);
    c->impl=map_new(line,col);return (uint64_t)(uintptr_t)c;}
B(map_string_int)(int64_t line,int64_t col){return map_cell_new(line,col);}
B(map_string_string)(int64_t line,int64_t col){return map_cell_new(line,col);}
static int64_t map_find(omnix_map*m,const omnix_string*k){
    if(!m->slot_cap)return -1;
    uint64_t pos=map_hash(k)&(m->slot_cap-1);
    while(m->slots[pos]){
        uint64_t i=m->slots[pos]-1;
        if(omnix_string_eq(m->entries[i].key,k))return (int64_t)i;
        pos=(pos+1)&(m->slot_cap-1);
    }
    return -1;
}
#define M(mv) ((omnix_map*)((omnix_cell*)(uintptr_t)(mv))->impl)
static uint64_t map_put(uint64_t mv,uint64_t kv,uint64_t v,uint64_t kind,int64_t line,int64_t col){
    omnix_cell*c=(omnix_cell*)(uintptr_t)mv; omnix_map*m=(omnix_map*)c->impl;
    omnix_string*k=(omnix_string*)(uintptr_t)kv;
    int64_t i=map_find(m,k);
    if(i>=0){uint64_t old=m->entries[i].val;m->entries[i].val=v;return some_of(old,kind,line,col);}
    if(omnix_checked_mul_u64(omnix_checked_add_u64(m->len,1,line,col),10,line,col)>=omnix_checked_mul_u64(m->slot_cap,7,line,col))map_reindex(m,m->slot_cap?omnix_checked_double_u64(m->slot_cap,line,col):16,line,col);
    if(m->len==m->cap){
        uint64_t nc=m->cap?omnix_checked_double_u64(m->cap,line,col):8;
        omnix_map*n=(omnix_map*)omnix_alloc(omnix_checked_bytes(nc,sizeof(omnix_entry),sizeof(omnix_map),line,col),line,col);
        n->len=m->len;n->cap=nc;n->slots=m->slots;n->slot_cap=m->slot_cap;memcpy(n->entries,m->entries,m->len*sizeof(omnix_entry));
        c->impl=n;m=n;
    }
    { uint64_t pos=map_hash(k)&(m->slot_cap-1);
      while(m->slots[pos])pos=(pos+1)&(m->slot_cap-1);
      m->slots[pos]=m->len+1; }
    m->entries[m->len].key=k;m->entries[m->len].val=v;m->len++;
    return none_of(kind,line,col);
}
B(map_put_int)(uint64_t m,uint64_t k,uint64_t v,int64_t line,int64_t col){return map_put(m,k,v,K_INT,line,col);}
B(map_put_string)(uint64_t m,uint64_t k,uint64_t v,int64_t line,int64_t col){return map_put(m,k,v,K_STRING,line,col);}
static uint64_t map_get(uint64_t mv,uint64_t kv,uint64_t kind,int64_t line,int64_t col){
    omnix_map*m=M(mv);int64_t i=map_find(m,(omnix_string*)(uintptr_t)kv);
    return i>=0?some_of(m->entries[i].val,kind,line,col):none_of(kind,line,col);
}
B(map_get_int)(uint64_t m,uint64_t k,int64_t line,int64_t col){return map_get(m,k,K_INT,line,col);}
B(map_get_string)(uint64_t m,uint64_t k,int64_t line,int64_t col){return map_get(m,k,K_STRING,line,col);}
B(map_contains_int)(uint64_t m,uint64_t k,int64_t line,int64_t col){(void)line;(void)col;return map_find(M(m),(omnix_string*)(uintptr_t)k)>=0;}
B(map_contains_string)(uint64_t m,uint64_t k,int64_t line,int64_t col){return omnix_b_map_contains_int(m,k,line,col);}
static uint64_t map_remove(uint64_t mv,uint64_t kv,uint64_t kind,int64_t line,int64_t col){
    omnix_map*m=M(mv);int64_t i=map_find(m,(omnix_string*)(uintptr_t)kv);
    if(i<0)return none_of(kind,line,col);
    uint64_t v=m->entries[i].val;
    memmove(&m->entries[i],&m->entries[i+1],(m->len-(uint64_t)i-1)*sizeof(omnix_entry));
    m->len--; m->entries[m->len].key=NULL; m->entries[m->len].val=0; /* P0-4 tail */

    /* Reindex in place reusing the slot array: allocating a fresh index
     * per remove retained slot_cap*8 bytes per call in the arena. */
    memset(m->slots,0,omnix_checked_bytes(m->slot_cap,sizeof(uint64_t),0,line,col));
    for(uint64_t j=0;j<m->len;j++){uint64_t pos=map_hash(m->entries[j].key)&(m->slot_cap-1);
        while(m->slots[pos])pos=(pos+1)&(m->slot_cap-1);m->slots[pos]=j+1;}
    return some_of(v,kind,line,col);
}
B(map_remove_int)(uint64_t m,uint64_t k,int64_t line,int64_t col){return map_remove(m,k,K_INT,line,col);}
B(map_remove_string)(uint64_t m,uint64_t k,int64_t line,int64_t col){return map_remove(m,k,K_STRING,line,col);}
B(map_len_int)(uint64_t m,int64_t line,int64_t col){(void)line;(void)col;return M(m)->len;}
B(map_len_string)(uint64_t m,int64_t line,int64_t col){return omnix_b_map_len_int(m,line,col);}
static uint64_t map_keys(uint64_t mv,int64_t line,int64_t col){
    omnix_map*m=M(mv);uint64_t lv=list_new(m->len?m->len:8,line,col);omnix_list*l=L(lv);
    for(uint64_t i=0;i<m->len;i++)l->elems[l->len++]=(uint64_t)(uintptr_t)m->entries[i].key;
    return lv;
}
B(map_keys_int)(uint64_t m,int64_t line,int64_t col){return map_keys(m,line,col);}
B(map_keys_string)(uint64_t m,int64_t line,int64_t col){return map_keys(m,line,col);}
/* UTF-8 helpers: strings are validated at literal/input boundaries; runtime
 * produced strings are built from valid pieces. Codepoint = lead byte. */
static uint64_t utf8_count(const omnix_string*s){
    uint64_t n=0;for(uint64_t i=0;i<s->len;i++)if(((unsigned char)s->bytes[i]&0xC0)!=0x80)n++;return n;
}
static uint64_t utf8_offset(const omnix_string*s,uint64_t cp){
    uint64_t n=0,i=0;
    while(i<s->len&&n<cp){i++;while(i<s->len&&((unsigned char)s->bytes[i]&0xC0)==0x80)i++;n++;}
    return i;
}
B(str_len)(uint64_t sv,int64_t line,int64_t col){(void)line;(void)col;return utf8_count((omnix_string*)(uintptr_t)sv);}
B(str_bytes)(uint64_t sv,int64_t line,int64_t col){(void)line;(void)col;return ((omnix_string*)(uintptr_t)sv)->len;}
static uint64_t result_ok(uint64_t v,uint64_t kind,int64_t line,int64_t col){
    return (uint64_t)(uintptr_t)tagged_new(1,v,kind,line,col);}
static uint64_t result_err(const char*msg,uint64_t kind,int64_t line,int64_t col){
    omnix_string*s=str_new(msg,strlen(msg),line,col);
    return (uint64_t)(uintptr_t)tagged_new(0,(uint64_t)(uintptr_t)s,kind,line,col);}
B(str_slice)(uint64_t sv,uint64_t a,uint64_t b,int64_t line,int64_t col){
    omnix_string*s=(omnix_string*)(uintptr_t)sv;int64_t x=(int64_t)a,y=(int64_t)b;
    uint64_t n=utf8_count(s);
    if(x<0||y<x||(uint64_t)y>n)return result_err("slice out of bounds",K_STRING,line,col);
    uint64_t o1=utf8_offset(s,(uint64_t)x),o2=utf8_offset(s,(uint64_t)y);
    return result_ok((uint64_t)(uintptr_t)str_new(s->bytes+o1,o2-o1,line,col),K_STRING,line,col);
}
B(str_contains)(uint64_t av,uint64_t bv,int64_t line,int64_t col){(void)line;(void)col;
    omnix_string*a=(omnix_string*)(uintptr_t)av,*b=(omnix_string*)(uintptr_t)bv;
    if(b->len==0)return 1; if(b->len>a->len)return 0;
    for(uint64_t i=0;i+b->len<=a->len;i++)if(memcmp(a->bytes+i,b->bytes,(size_t)b->len)==0)return 1;
    return 0;}
B(str_split)(uint64_t sv,uint64_t sepv,int64_t line,int64_t col){
    omnix_string*s=(omnix_string*)(uintptr_t)sv,*sep=(omnix_string*)(uintptr_t)sepv;
    uint64_t lv=list_new(8,line,col);
    if(sep->len==0){
        uint64_t n=utf8_count(s);
        for(uint64_t i=0;i<n;i++){uint64_t o1=utf8_offset(s,i),o2=utf8_offset(s,i+1);
            list_push(lv,(uint64_t)(uintptr_t)str_new(s->bytes+o1,o2-o1,line,col),line,col);}
        return lv;
    }
    uint64_t start=0;
    for(uint64_t i=0;i+sep->len<=s->len;){
        if(memcmp(s->bytes+i,sep->bytes,(size_t)sep->len)==0){
            list_push(lv,(uint64_t)(uintptr_t)str_new(s->bytes+start,i-start,line,col),line,col);
            i+=sep->len;start=i;
        }else i++;
    }
    list_push(lv,(uint64_t)(uintptr_t)str_new(s->bytes+start,s->len-start,line,col),line,col);
    return lv;
}
B(str_join)(uint64_t lv,uint64_t sepv,int64_t line,int64_t col){
    omnix_list*l=L(lv);omnix_string*sep=(omnix_string*)(uintptr_t)sepv;
    uint64_t total=0;
    for(uint64_t i=0;i<l->len;i++){
        uint64_t part=((omnix_string*)(uintptr_t)l->elems[i])->len;
        if(total>UINT64_MAX-part)omnix_trap(3,line,col);
        total+=part;
        if(i){if(total>UINT64_MAX-sep->len)omnix_trap(3,line,col);total+=sep->len;}
    }
    if(total>100000)omnix_trap(3,line,col); /* A6 max_string_bytes default */
    omnix_string*out=(omnix_string*)omnix_alloc(omnix_checked_bytes(total,1,sizeof(uint64_t),line,col),line,col);
    out->len=total;uint64_t o=0;
    for(uint64_t i=0;i<l->len;i++){
        if(i){memcpy(out->bytes+o,sep->bytes,(size_t)sep->len);o+=sep->len;}
        omnix_string*p=(omnix_string*)(uintptr_t)l->elems[i];
        memcpy(out->bytes+o,p->bytes,(size_t)p->len);o+=p->len;
    }
    return (uint64_t)(uintptr_t)out;
}
static uint64_t str_case(uint64_t sv,int upper,int64_t line,int64_t col){
    omnix_string*s=(omnix_string*)(uintptr_t)sv;
    omnix_string*out=str_new(s->bytes,s->len,line,col);
    for(uint64_t i=0;i<out->len;i++){char c=out->bytes[i];
        if(upper&&c>='a'&&c<='z')out->bytes[i]=(char)(c-'a'+'A');
        if(!upper&&c>='A'&&c<='Z')out->bytes[i]=(char)(c-'A'+'a');}
    return (uint64_t)(uintptr_t)out;
}
B(str_upper)(uint64_t s,int64_t line,int64_t col){return str_case(s,1,line,col);}
B(str_lower)(uint64_t s,int64_t line,int64_t col){return str_case(s,0,line,col);}
static int is_unicode_ws(uint32_t cp){ /* Rust char::is_whitespace set */
    return cp==0x09||cp==0x0A||cp==0x0B||cp==0x0C||cp==0x0D||cp==0x20||cp==0x85||cp==0xA0
        ||cp==0x1680||(cp>=0x2000&&cp<=0x200A)||cp==0x2028||cp==0x2029||cp==0x202F
        ||cp==0x205F||cp==0x3000;}
static uint32_t utf8_decode_at(const char*b,uint64_t len,uint64_t i,uint64_t*n){
    unsigned char c=(unsigned char)b[i];
    if(c<0x80){*n=1;return c;}
    if((c&0xE0)==0xC0&&i+1<len){*n=2;return ((c&0x1F)<<6)|((unsigned char)b[i+1]&0x3F);}
    if((c&0xF0)==0xE0&&i+2<len){*n=3;return ((c&0x0F)<<12)|(((unsigned char)b[i+1]&0x3F)<<6)|((unsigned char)b[i+2]&0x3F);}
    if((c&0xF8)==0xF0&&i+3<len){*n=4;return ((c&0x07)<<18)|(((unsigned char)b[i+1]&0x3F)<<12)|(((unsigned char)b[i+2]&0x3F)<<6)|((unsigned char)b[i+3]&0x3F);}
    *n=1;return c;}
B(str_trim)(uint64_t sv,int64_t line,int64_t col){
    omnix_string*s=(omnix_string*)(uintptr_t)sv;uint64_t a=0,b=s->len,n=1;
    while(a<b&&is_unicode_ws(utf8_decode_at(s->bytes,s->len,a,&n)))a+=n;
    while(b>a){uint64_t i=b-1;while(i>a&&((unsigned char)s->bytes[i]&0xC0)==0x80)i--;
        if(!is_unicode_ws(utf8_decode_at(s->bytes,s->len,i,&n)))break;b=i;}
    return (uint64_t)(uintptr_t)str_new(s->bytes+a,b-a,line,col);
}
B(str_get)(uint64_t sv,uint64_t iv,int64_t line,int64_t col){
    omnix_string*s=(omnix_string*)(uintptr_t)sv;int64_t i=(int64_t)iv;
    if(i<0||(uint64_t)i>=utf8_count(s))return none_of(K_STRING,line,col);
    uint64_t o1=utf8_offset(s,(uint64_t)i),o2=utf8_offset(s,(uint64_t)i+1);
    return some_of((uint64_t)(uintptr_t)str_new(s->bytes+o1,o2-o1,line,col),K_STRING,line,col);
}
B(str_cmp)(uint64_t av,uint64_t bv,int64_t line,int64_t col){(void)line;(void)col;
    omnix_string*a=(omnix_string*)(uintptr_t)av,*b=(omnix_string*)(uintptr_t)bv;
    uint64_t n=a->len<b->len?a->len:b->len;int c=n?memcmp(a->bytes,b->bytes,(size_t)n):0;
    if(c)return (uint64_t)(int64_t)(c<0?-1:1);
    return (uint64_t)(int64_t)((a->len>b->len)-(a->len<b->len));}
static uint64_t str_from_c(const char*s,int64_t line,int64_t col){
    return (uint64_t)(uintptr_t)str_new(s,strlen(s),line,col);}

static uint64_t fmt_i64(char *b,int64_t v){
    char tmp[20];int i=0;uint64_t u=v<0?(uint64_t)(-(v+1))+1:(uint64_t)v;
    do{tmp[i++]=(char)('0'+(int)(u%10));u/=10;}while(u);
    uint64_t n=0;if(v<0)b[n++]='-';
    while(i)b[n++]=tmp[--i];
    return n;
}
static uint64_t fmt_u64(char *b,uint64_t u){
    char tmp[20];int i=0;
    do{tmp[i++]=(char)('0'+(int)(u%10));u/=10;}while(u);
    uint64_t n=0;while(i)b[n++]=tmp[--i];
    return n;
}
B(int_to_string)(uint64_t v,int64_t line,int64_t col){char b[32];uint64_t n=fmt_i64(b,(int64_t)v);return (uint64_t)(uintptr_t)str_new(b,n,line,col);}
B(uint_to_string)(uint64_t v,int64_t line,int64_t col){char b[32];uint64_t n=fmt_u64(b,v);return (uint64_t)(uintptr_t)str_new(b,n,line,col);}
B(float_to_string)(uint64_t v,int64_t line,int64_t col){char b[512];fmt_float(bits_f64(v),b,sizeof b);return str_from_c(b,line,col);}
B(bool_to_string)(uint64_t v,int64_t line,int64_t col){return str_from_c(v?"true":"false",line,col);}
static char *str_to_c(const omnix_string*s,int64_t line,int64_t col){
    char*b=(char*)omnix_alloc(omnix_checked_bytes(s->len,1,1,line,col),line,col);
    memcpy(b,s->bytes,(size_t)s->len);b[s->len]='\0';return b;
}
B(string_to_int)(uint64_t sv,int64_t line,int64_t col){
    omnix_string*s=(omnix_string*)(uintptr_t)sv;char*b=str_to_c(s,line,col);
    char*end=NULL;errno=0;long long v=strtoll(b,&end,10);
    { const char*q=b; while(*q==' '||*q=='\t'||*q=='\n'||*q=='\r')q++;
      if(*q=='+'||*q=='-')q++; if(!(*q>='0'&&*q<='9'))end=NULL; }
    while(end&&(*end==' '||*end=='\t'||*end=='\n'||*end=='\r'))end++;
    if(errno==ERANGE||!end||*end||end==b){char msg[256];snprintf(msg,sizeof msg,"invalid integer: %s",b);
        return result_err(msg,K_INT,line,col);}
    return result_ok((uint64_t)(int64_t)v,K_INT,line,col);
}
B(string_to_float)(uint64_t sv,int64_t line,int64_t col){
    omnix_string*s=(omnix_string*)(uintptr_t)sv;char*b=str_to_c(s,line,col);
    char*end=NULL;double v=strtod(b,&end);
    { const char*q=b; while(*q==' '||*q=='\t'||*q=='\n'||*q=='\r')q++;
      if(*q=='+'||*q=='-')q++;
      if(!((*q>='0'&&*q<='9')||*q=='.')||(q[0]=='0'&&(q[1]=='x'||q[1]=='X')))end=NULL; }
    while(end&&(*end==' '||*end=='\t'||*end=='\n'||*end=='\r'))end++;
    if(!end||*end||end==b||!isfinite(v)){char msg[256];snprintf(msg,sizeof msg,"invalid float: %s",b);
        return result_err(msg,K_FLOAT,line,col);}
    return result_ok(f64_bits(v),K_FLOAT,line,col);
}
B(to_float)(uint64_t v,int64_t line,int64_t col){(void)line;(void)col;return f64_bits((double)(int64_t)v);}
B(to_int)(uint64_t v,int64_t line,int64_t col){double d=bits_f64(v);
    if(!isfinite(d)||d>=(double)INT64_MAX||d<(double)INT64_MIN)omnix_trap(1,line,col);
    return (uint64_t)(int64_t)d;}
B(int_to_uint)(uint64_t v,int64_t line,int64_t col){
    if((int64_t)v<0)omnix_trap(1,line,col);return v;}
B(uint_to_int)(uint64_t v,int64_t line,int64_t col){
    if(v>(uint64_t)INT64_MAX)omnix_trap(1,line,col);return v;}
B(uint_to_float)(uint64_t v,int64_t line,int64_t col){(void)line;(void)col;return f64_bits((double)v);}
B(arg_count)(int64_t line,int64_t col){(void)line;(void)col;return (uint64_t)(g_argc>0?g_argc-1:0);}
static int utf8_valid(const char*b,size_t len);
B(arg)(uint64_t iv,int64_t line,int64_t col){int64_t i=(int64_t)iv;
    if(i<0||i+1>=g_argc)return none_of(K_STRING,line,col);
    if(!utf8_valid(g_argv[i+1],strlen(g_argv[i+1])))return none_of(K_STRING,line,col);
    return some_of(str_from_c(g_argv[i+1],line,col),K_STRING,line,col);}
B(env)(uint64_t nv,int64_t line,int64_t col){
    char*name=str_to_c((omnix_string*)(uintptr_t)nv,line,col);
    const char*v=getenv(name);
    if(v&&!utf8_valid(v,strlen(v)))return none_of(K_STRING,line,col);
    return v?some_of(str_from_c(v,line,col),K_STRING,line,col):none_of(K_STRING,line,col);}
static int utf8_valid(const char*b,size_t len);
B(read_line)(int64_t line,int64_t col){
    size_t cap=256,len=0;char*buf=(char*)omnix_alloc(cap,line,col);int c;
    int any=0;
    while((c=getchar())!=EOF){any=1;if(c=='\n')break;
        if(len+1>=cap){if(cap>SIZE_MAX/2)omnix_trap(5,line,col);char*nb=(char*)omnix_alloc(cap*2,line,col);memcpy(nb,buf,len);buf=nb;cap*=2;}
        buf[len++]=(char)c;}
    if(!any&&len==0)return none_of(K_STRING,line,col);
    if(len&&buf[len-1]=='\r')len--;
    if(!utf8_valid(buf,len))return none_of(K_STRING,line,col);
    return some_of((uint64_t)(uintptr_t)str_new(buf,len,line,col),K_STRING,line,col);
}
static int utf8_valid(const char*b,size_t len){
    for(size_t i=0;i<len;){unsigned char c=(unsigned char)b[i];uint32_t cp;size_t n;
        if(c<0x80){i++;continue;}
        else if(c>=0xC2&&c<=0xDF){n=2;cp=c&0x1F;}
        else if(c>=0xE0&&c<=0xEF){n=3;cp=c&0x0F;}
        else if(c>=0xF0&&c<=0xF4){n=4;cp=c&0x07;}
        else return 0;
        if(i+n>len)return 0;
        for(size_t j=1;j<n;j++){unsigned char d=(unsigned char)b[i+j];
            if((d&0xC0)!=0x80)return 0;cp=(cp<<6)|(d&0x3F);}
        if(n==3&&cp<0x800)return 0; if(n==4&&cp<0x10000)return 0;
        if(cp>0x10FFFF||(cp>=0xD800&&cp<=0xDFFF))return 0;
        i+=n;}
    return 1;
}
B(read_file)(uint64_t pv,int64_t line,int64_t col){
    omnix_string*ps=(omnix_string*)(uintptr_t)pv; if(memchr(ps->bytes,0,(size_t)ps->len))return result_err("path contains NUL",K_STRING,line,col); char*path=str_to_c(ps,line,col);
    FILE*f=fopen(path,"rb");
    if(!f){int e=errno;size_t ml=strlen(path)+128;char*msg=(char*)omnix_alloc(ml,line,col);
        snprintf(msg,ml,"cannot read %s: %s",path,strerror(e));
        return result_err(msg,K_STRING,line,col);}
    size_t cap=8192,len=0;char*buf=(char*)omnix_alloc(cap,line,col);size_t r;
    while((r=fread(buf+len,1,cap-len,f))>0){len+=r;
        if(len==cap){if(cap>SIZE_MAX/2)omnix_trap(5,line,col);char*nb=(char*)omnix_alloc(cap*2,line,col);memcpy(nb,buf,len);buf=nb;cap*=2;}}
    int read_bad=ferror(f); int read_errno=errno;
    fclose(f);
    if(read_bad){size_t ml=strlen(path)+128;char*msg=(char*)omnix_alloc(ml,line,col);
        snprintf(msg,ml,"cannot read %s: %s",path,strerror(read_errno?read_errno:EIO));
        return result_err(msg,K_STRING,line,col);}
    if(len>100000)return result_err("string size limit exceeded",K_STRING,line,col);
    if(!utf8_valid(buf,len)){size_t ml=strlen(path)+64;char*msg=(char*)omnix_alloc(ml,line,col);
        snprintf(msg,ml,"file is not valid UTF-8: %s",path);
        return result_err(msg,K_STRING,line,col);}
    return result_ok((uint64_t)(uintptr_t)str_new(buf,len,line,col),K_STRING,line,col);
}
static uint64_t write_impl(uint64_t pv,uint64_t cv,const char*mode,int64_t line,int64_t col){
    omnix_string*ps=(omnix_string*)(uintptr_t)pv; if(memchr(ps->bytes,0,(size_t)ps->len))return result_err("path contains NUL",K_INT,line,col); char*path=str_to_c(ps,line,col);
    omnix_string*content=(omnix_string*)(uintptr_t)cv;
    FILE*f=fopen(path,mode);
    if(!f){int e=errno;size_t ml=strlen(path)+128;char*msg=(char*)omnix_alloc(ml,line,col);
        snprintf(msg,ml,"cannot write %s: %s",path,strerror(e));
        return result_err(msg,K_INT,line,col);}
    size_t w=fwrite(content->bytes,1,(size_t)content->len,f);
    int write_errno=errno;
    int bad=fclose(f)!=0||w!=(size_t)content->len;
    if(bad){size_t ml=strlen(path)+128;char*msg=(char*)omnix_alloc(ml,line,col);
        snprintf(msg,ml,"cannot write %s: %s",path,strerror(write_errno?write_errno:EIO));
        return result_err(msg,K_INT,line,col);}
    return result_ok(content->len,K_INT,line,col);
}
B(write_file)(uint64_t p,uint64_t c,int64_t line,int64_t col){return write_impl(p,c,"wb",line,col);}
B(append_file)(uint64_t p,uint64_t c,int64_t line,int64_t col){return write_impl(p,c,"ab",line,col);}
B(file_exists)(uint64_t pv,int64_t line,int64_t col){
    omnix_string*ps=(omnix_string*)(uintptr_t)pv; if(memchr(ps->bytes,0,(size_t)ps->len))return 0; char*path=str_to_c(ps,line,col);
    /* A7: existence, not readability: unreadable file and directory
     * both exist, matching interp Path::exists / oracle os.path.exists. */
#ifdef _WIN32
    struct _stat st; return _stat(path,&st)==0;
#else
    struct stat st; return stat(path,&st)==0;
#endif
}
/* Option/Result constructors: codegen appends payload kind. */
uint64_t omnix_option_some(uint64_t v,uint64_t kind,int64_t line,int64_t col){return some_of(v,kind,line,col);}
uint64_t omnix_option_none(uint64_t kind,int64_t line,int64_t col){return none_of(kind,line,col);}
uint64_t omnix_result_ok(uint64_t v,uint64_t kind,int64_t line,int64_t col){return result_ok(v,kind,line,col);}
uint64_t omnix_result_err(uint64_t sv,uint64_t kind,int64_t line,int64_t col){
    return (uint64_t)(uintptr_t)tagged_new(0,sv,kind,line,col);}
uint64_t omnix_tagged_is(uint64_t tv,int64_t line,int64_t col){(void)line;(void)col;
    return ((omnix_tagged*)(uintptr_t)tv)->tag;}
uint64_t omnix_tagged_payload(uint64_t tv,int64_t line,int64_t col){
    omnix_tagged*t=(omnix_tagged*)(uintptr_t)tv;
    if(!t->tag)omnix_trap(4,line,col);return t->payload;}
uint64_t omnix_tagged_err(uint64_t tv,int64_t line,int64_t col){
    omnix_tagged*t=(omnix_tagged*)(uintptr_t)tv;
    if(t->tag)omnix_trap(4,line,col);return t->payload;}
/* Records/enums generic helpers for codegen. */
uint64_t omnix_record_make(uint64_t n,int64_t line,int64_t col){
    size_t bytes=omnix_checked_bytes(n,2*sizeof(uint64_t),sizeof(uint64_t),line,col);
    omnix_record*r=(omnix_record*)omnix_alloc(bytes,line,col);
    r->n=n;memset(r->fields,0,bytes-sizeof(uint64_t));
    return (uint64_t)(uintptr_t)r;}
void omnix_record_set(uint64_t rv,uint64_t idx,uint64_t v,uint64_t kind){
    omnix_record*r=(omnix_record*)(uintptr_t)rv;r->fields[idx]=v;r->fields[r->n+idx]=kind;}
uint64_t omnix_record_get(uint64_t rv,uint64_t idx){
    return ((omnix_record*)(uintptr_t)rv)->fields[idx];}
uint64_t omnix_enum_make(uint64_t tag,uint64_t payload,uint64_t kind,uint64_t has,int64_t line,int64_t col){
    omnix_enum*e=(omnix_enum*)omnix_alloc(sizeof(omnix_enum),line,col);
    e->tag=tag;e->payload=payload;e->kind=kind;e->has=has;
    return (uint64_t)(uintptr_t)e;}
uint64_t omnix_enum_tag(uint64_t ev){return ((omnix_enum*)(uintptr_t)ev)->tag;}
uint64_t omnix_enum_payload(uint64_t ev,int64_t line,int64_t col){
    omnix_enum*e=(omnix_enum*)(uintptr_t)ev;
    if(!e->has)omnix_trap(4,line,col);return e->payload;}
