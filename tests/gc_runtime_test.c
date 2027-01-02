/* Deterministic forced-GC tests for the native runtime collector.
 *
 * This harness #includes runtime.c so it can call the static collector
 * directly, inject a metadata-allocation failure, and inspect the
 * registry / free lists / live-byte accounting. Every collection here
 * is forced explicitly; nothing depends on the allocation threshold.
 *
 * Sole-reference discipline: helpers that allocate a target keep its
 * base address inside their own frame and hand the caller only a heap
 * holder (whose single word is the interior / one-past-the-end value)
 * plus a bitwise-complemented copy of the base for later registry
 * checks. scrub_stack() then overwrites the helper frames, so the
 * holder word is the only remaining reference when gc_collect() runs.
 * Clearing that word and collecting again must reclaim the target,
 * which proves the holder word was what retained it.
 *
 * Run via tests/run_gc_runtime_tests.sh (-O0/-O2/-O3 + ASan/UBSan). */
#define OMNIX_GC_TEST_HOOKS 1
#include "../crates/omnix-codegen/src/runtime.c"

#if defined(__unix__) || defined(__APPLE__)
#include <unistd.h>
#include <sys/wait.h>
#define GC_TEST_FORK 1
#endif
#if defined(_MSC_VER)
#define GC_NOINLINE __declspec(noinline)
#else
#define GC_NOINLINE __attribute__((noinline))
#endif

static int checks=0;
#define CHECK(cond) do{checks++;if(!(cond)){ \
    fprintf(stderr,"FAIL %s:%d: %s\n",__FILE__,__LINE__,#cond);exit(1);}}while(0)
#define LN 1 /* line/col for runtime calls */

static size_t registry_count(void){
    size_t n=0;for(gc_block*b=gc_head;b;b=b->next)n++;return n;
}
static uint64_t sum_registered(void){
    uint64_t s=0;for(gc_block*b=gc_head;b;b=b->next)s+=(uint64_t)b->size;return s;
}
static uint64_t sum_free(void){
    uint64_t s=0;
    for(int i=0;i<257;i++)for(gc_block*b=gc_free_buckets[i];b;b=b->next)s+=(uint64_t)b->size;
    return s;
}
static void check_invariants(void){
    CHECK(gc_live==sum_registered());
    CHECK(gc_free_bytes==sum_free());
    CHECK(gc_free_bytes<=GC_FREE_CAP);
    CHECK(gc_meta==NULL&&gc_index==NULL&&gc_work==NULL&&gc_index_count==0&&gc_work_len==0);
    CHECK(gc_threshold>=GC_THRESHOLD_MIN&&gc_threshold<=GC_THRESHOLD_MAX);
}
/* Overwrite dead helper frames below the caller. Several pads shift
 * the frame layout so redzone/gap slots (notably under ASan, whose
 * instrumentation spills pointer copies into stack slots) that one
 * layout leaves untouched are covered by another. */
#if defined(_WIN32)
#include <malloc.h>
#define GC_ALLOCA(n) _alloca(n)
#else
#include <alloca.h>
#define GC_ALLOCA(n) alloca(n)
#endif
GC_NOINLINE static void scrub_sink(unsigned char *buf){if(buf[0])printf("unreachable\n");}
GC_NOINLINE static void scrub_alloca(void){
    unsigned char *buf=(unsigned char*)GC_ALLOCA(65536);
    memset(buf,0,65536);
    scrub_sink(buf);
}
#define GC_SCRUB_PAD(pad) GC_NOINLINE static void scrub_pad_##pad(void){ \
    volatile unsigned char padbuf[pad]; \
    for(size_t i=0;i<sizeof padbuf;i++)padbuf[i]=0; \
    scrub_alloca(); }
GC_SCRUB_PAD(8)
GC_SCRUB_PAD(72)
GC_SCRUB_PAD(136)
GC_SCRUB_PAD(200)
GC_SCRUB_PAD(264)
GC_SCRUB_PAD(328)
GC_NOINLINE static void scrub_stack(void){
    scrub_pad_8();scrub_pad_72();scrub_pad_136();
    scrub_pad_200();scrub_pad_264();scrub_pad_328();
}
GC_NOINLINE static int registered_enc(uintptr_t enc){
    uintptr_t base=~enc;
    int found=0;
    for(gc_block*b=gc_head;b;b=b->next)if(gc_block_lo(b)==base)found=1;
    base=0; /* leave no copy of the base in this frame */
    return found;
}
static unsigned char pattern_byte(size_t i){return (unsigned char)(i*31u+7u);}
/* Allocate a patterned target of `size` bytes and a holder whose only
 * word is target+offset (offset may equal size: one-past-the-end).
 * The caller never sees the target base. */
GC_NOINLINE static uint64_t *make_holder(size_t offset,size_t size,uintptr_t *enc_target){
    unsigned char *target=(unsigned char*)omnix_alloc(size,LN,LN);
    for(size_t i=0;i<size;i++)target[i]=pattern_byte(i);
    uint64_t *holder=(uint64_t*)omnix_alloc(sizeof(uint64_t),LN,LN);
    holder[0]=(uint64_t)((uintptr_t)target+offset);
    *enc_target=~(uintptr_t)target;
    target=NULL; /* holder word is now the sole reference */
    return holder;
}
/* Allocate a patterned target with no reference at all (holder word
 * is zero); returns the holder as a live root. Negative control. */
GC_NOINLINE static uint64_t *make_unreferenced(size_t size,uintptr_t *enc_target){
    unsigned char *target=(unsigned char*)omnix_alloc(size,LN,LN);
    for(size_t i=0;i<size;i++)target[i]=pattern_byte(i);
    uint64_t *holder=(uint64_t*)omnix_alloc(sizeof(uint64_t),LN,LN);
    holder[0]=0;
    *enc_target=~(uintptr_t)target;
    target=NULL; /* no reference remains */
    return holder;
}
GC_NOINLINE static int pattern_ok(uint64_t *holder,size_t offset,size_t size){
    uintptr_t interior=(uintptr_t)holder[0];
    const unsigned char *base=(const unsigned char*)(interior-offset);
    int ok=1;
    for(size_t i=0;i<size;i++)if(base[i]!=pattern_byte(i))ok=0;
    interior=0;base=NULL; /* leave no copy in this frame */
    return ok;
}
/* One sole-reference case: survive a forced collection via the holder
 * word alone, then be reclaimed once that word is cleared. Phases run
 * in their own frames so no live frame ever held the interior value
 * (or a sanitizer spill of it) during the reclaiming collection. */
GC_NOINLINE static void phase_survive(uint64_t *holder,size_t offset,size_t size,uintptr_t enc){
    scrub_stack();
    uint64_t allocs=gc_test_metadata_allocs;
    CHECK(gc_collect()==1);
    CHECK(gc_test_metadata_allocs==allocs+1); /* exactly one metadata allocation */
    check_invariants();
    CHECK(registered_enc(enc));
    CHECK(pattern_ok(holder,offset,size));
}
GC_NOINLINE static void scrub_deep(int depth){
    volatile uintptr_t slots[64];
    for(size_t i=0;i<64;i++)slots[i]=0;
    if(depth>0)scrub_deep(depth-1);
    if(slots[63])printf("unreachable\n");
}
/* A stale copy of the address may survive in a dead frame slot or a
 * sanitizer spill and legitimately retain the block for one
 * collection (conservative retention). Retry with deeper stack
 * hygiene; the block must be reclaimed once no copy remains. */
GC_NOINLINE static int expect_reclaimed(uintptr_t enc){
    for(int attempt=0;attempt<8;attempt++){
        scrub_stack();
        scrub_deep(attempt);
        CHECK(gc_collect()==1);
        check_invariants();
        if(!registered_enc(enc))return 1;
    }
    return 0;
}
GC_NOINLINE static void phase_reclaimed(uintptr_t enc){
    CHECK(expect_reclaimed(enc)); /* clearing the sole ref reclaims it */
}
static void sole_ref_case(size_t offset,size_t size){
    uintptr_t enc=0;
    uint64_t *holder=make_holder(offset,size,&enc);
    scrub_stack(); /* overwrite make_holder's frame, from this level */
    phase_survive(holder,offset,size,enc);
    holder[0]=0;
    scrub_stack(); /* overwrite phase_survive/pattern_ok frames */
    phase_reclaimed(enc);
    /* No holder-reclaim assertion: a register copy of the dead holder
     * variable may legitimately retain the 16-byte holder block
     * (conservative retention); the target proof above is the point. */
    holder=NULL;
    scrub_stack();
    CHECK(gc_collect()==1);
    check_invariants();
}

static void test_empty_and_direct_index(void){
    /* Empty registry: collection succeeds with zero metadata allocs. */
    CHECK(registry_count()==0);
    CHECK(gc_collect()==1);
    CHECK(gc_test_metadata_attempts==0&&gc_test_metadata_allocs==0);
    check_invariants();

    /* Direct interval-index test with fabricated adjacent intervals:
     * A data = arena+32..arena+96, B data = arena+96..arena+160, so
     * arena+96 is simultaneously one-past-the-end of A and the start
     * of B and must mark both neighbours. */
    static _Alignas(16) unsigned char arena[512];
    gc_block *a=(gc_block*)arena;
    gc_block *b=(gc_block*)(arena+64);
    a->size=64;a->mark=0;a->next=b;
    b->size=64;b->mark=0;b->next=NULL;
    gc_head=a;
    gc_block **meta=gc_metadata_alloc(2);
    CHECK(meta!=NULL);
    CHECK(gc_test_metadata_allocs==1); /* single allocation: index + worklist */
    gc_index_build(meta,2);
    CHECK(gc_index_count==2);
    CHECK(gc_min_lo==(uintptr_t)(arena+32));
    CHECK(gc_max_hi==(uintptr_t)(arena+160));

    CHECK(gc_mark_ptr((uintptr_t)(arena+96))==1); /* neighbour boundary */
    CHECK(a->mark==1&&b->mark==1);
    a->mark=0;b->mark=0;gc_work_len=0;
    CHECK(gc_mark_ptr((uintptr_t)(arena+33))==1); /* unaligned interior */
    CHECK(a->mark==1&&b->mark==0);
    a->mark=0;gc_work_len=0;
    CHECK(gc_mark_ptr((uintptr_t)(arena+95))==1); /* last byte of A */
    CHECK(a->mark==1&&b->mark==0);
    a->mark=0;gc_work_len=0;
    CHECK(gc_mark_ptr((uintptr_t)(arena+160))==1); /* one-past-the-end of B (== max_hi) */
    CHECK(a->mark==0&&b->mark==1);
    b->mark=0;gc_work_len=0;
    CHECK(gc_mark_ptr((uintptr_t)(arena+161))==0); /* past the end: nothing */
    CHECK(gc_mark_ptr((uintptr_t)(arena+31))==0);  /* before the first interval */
    CHECK(gc_mark_ptr(0)==0);
    CHECK(gc_mark_ptr(gc_max_hi+1)==0);
    CHECK(gc_mark_ptr(gc_min_lo-1)==0);
    CHECK(a->mark==0&&b->mark==0);
    CHECK(gc_mark_overflow==0);
    gc_index_teardown();
    gc_head=NULL;
    /* Reset hook counters so later deltas are measured from zero. */
    gc_test_metadata_attempts=0;gc_test_metadata_allocs=0;
    check_invariants();
}

static void test_interior_and_one_past_end(void){
    for(size_t offset=0;offset<256;offset++)sole_ref_case(offset,512);
    sole_ref_case(512,512);   /* one-past-the-end, sole reference */
    sole_ref_case(16,16);
    sole_ref_case(31,32);
    sole_ref_case(255,256);
    sole_ref_case(4095,4096);
    sole_ref_case(4096,4096); /* one-past-the-end of a large block */
}

static void test_negative_control(void){
    uintptr_t enc=0;
    uint64_t *holder=make_unreferenced(256,&enc);
    scrub_stack(); /* overwrite make_unreferenced's frame, from this level */
    phase_reclaimed(enc); /* no reference: reclaimed */
    holder=NULL;(void)holder;
    scrub_stack();
    CHECK(gc_collect()==1);
    check_invariants();
}

static void test_metadata_failure(void){
    uintptr_t enc=0;
    uint64_t *holder=make_unreferenced(256,&enc); /* garbage target */
    scrub_stack();
    size_t count0=registry_count();
    uint64_t live0=gc_live,free0=gc_free_bytes;
    uint64_t coll0=gc_collections,abort0=gc_aborted_collections;
    uint64_t attempts0=gc_test_metadata_attempts,allocs0=gc_test_metadata_allocs;
    uint64_t threshold0=gc_threshold;

    gc_test_fail_next_metadata=1;
    CHECK(gc_collect()==0); /* aborted, fail-closed */
    CHECK(registry_count()==count0);          /* zero swept */
    CHECK(registered_enc(enc));               /* garbage still registered */
    CHECK(gc_live==live0&&gc_free_bytes==free0);
    CHECK(gc_collections==coll0);
    CHECK(gc_aborted_collections==abort0+1);
    CHECK(gc_test_metadata_attempts==attempts0+1);
    CHECK(gc_test_metadata_allocs==allocs0);  /* the one allocation failed */
    CHECK(gc_since==0);                       /* backoff */
    CHECK(gc_threshold==threshold0*2||gc_threshold==GC_THRESHOLD_MAX);
    CHECK(gc_meta_fail_streak==1);
    check_invariants();

    /* Backoff: a small allocation must not retry the metadata alloc. */
    void *volatile small=omnix_alloc(64,LN,LN);
    CHECK(gc_test_metadata_attempts==attempts0+1);
    CHECK(registered_enc(enc));

    /* Next forced collection succeeds and reclaims the garbage. */
    scrub_stack();
    CHECK(gc_collect()==1);
    CHECK(gc_test_metadata_allocs==allocs0+1);
    CHECK(expect_reclaimed(enc));
    CHECK(gc_meta_fail_streak==0);
    check_invariants();
    (void)small;

    /* Failure injected on the threshold path inside omnix_alloc:
     * allocation still succeeds under budget, nothing is swept. */
    uintptr_t enc2=0;
    uint64_t *holder2=make_unreferenced(256,&enc2);
    scrub_stack();
    gc_since=gc_threshold+1;
    gc_test_fail_next_metadata=1;
    void *volatile small2=omnix_alloc(64,LN,LN);
    CHECK(small2!=NULL);
    CHECK(registered_enc(enc2)); /* aborted collection swept nothing */
    CHECK(expect_reclaimed(enc2));
    check_invariants();
    holder=NULL;holder2=NULL;small=NULL;small2=NULL;
    (void)holder;(void)holder2;(void)small;(void)small2;
    scrub_stack();
    CHECK(gc_collect()==1);
    check_invariants();
}

GC_NOINLINE static void phase_big_block(uint64_t live0,uint64_t free0){
    unsigned char *volatile big=(unsigned char*)omnix_alloc(8192,LN,LN);
    memset(big,0x5a,8192);
    CHECK(gc_live==live0+8192);
    uintptr_t enc=~(uintptr_t)big;
    big=NULL;
    CHECK(expect_reclaimed(enc));
    /* <=/>=: hygiene retries may also reclaim older stale-retained
     * garbage; exact accounting is asserted at allocation above and
     * by check_invariants (gc_live == sum of registered capacities). */
    CHECK(gc_live<=live0);
    CHECK(gc_free_bytes>=free0+8192); /* swept to the free list */
}
GC_NOINLINE static void phase_reuse_block(uint64_t live0,uint64_t free0){
    /* Reuse the 8192-byte free block for a 4096-byte request: live
     * bytes must account the registered capacity (8192), not the
     * request, matching what sweep recomputes. */
    unsigned char *volatile small=(unsigned char*)omnix_alloc(4096,LN,LN);
    memset(small,0xa5,4096);
    CHECK(gc_live==live0+8192); /* capacity accounted, not the 4096 request */
    CHECK(gc_free_bytes==free0-8192);
    scrub_stack();
    CHECK(gc_collect()==1);
    CHECK(gc_live==live0+8192);
    check_invariants();
    uintptr_t enc=~(uintptr_t)small;
    small=NULL;
    CHECK(expect_reclaimed(enc));
    CHECK(gc_live<=live0);
    check_invariants();
}
static void test_live_accounting_reuse(void){
    scrub_stack();
    CHECK(gc_collect()==1);
    uint64_t live0=gc_live,free0=gc_free_bytes;
    phase_big_block(live0,free0);
    scrub_stack();
    CHECK(gc_collect()==1);
    CHECK(gc_live<=live0);
    /* Re-snapshot: the reuse phase must find the 8192-byte block at
     * the head of the large free bucket. */
    live0=gc_live;free0=gc_free_bytes;
    phase_reuse_block(live0,free0);
    scrub_stack();
    CHECK(gc_collect()==1);
    CHECK(gc_live<=live0);
    check_invariants();
}

static int str_eq_c(const omnix_string *s,const char *c){
    size_t n=strlen(c);
    return s->len==n&&(n==0||memcmp(s->bytes,c,n)==0);
}
static omnix_string *mkstr(const char *c){return str_new(c,strlen(c),LN,LN);}
static omnix_string *result_str(uint64_t r){
    CHECK(omnix_tagged_is(r,LN,LN)==1);
    return (omnix_string*)(uintptr_t)omnix_tagged_payload(r,LN,LN);
}
static omnix_string *list_str_at(uint64_t lv,uint64_t i){
    return (omnix_string*)(uintptr_t)L(lv)->elems[i];
}
GC_NOINLINE static void churn(int n,size_t size){
    for(int i=0;i<n;i++){
        unsigned char *volatile p=(unsigned char*)omnix_alloc(size,LN,LN);
        p[0]=(unsigned char)i;p[size-1]=(unsigned char)i;
        p=NULL;
    }
}

static void test_operations_forced_gc(void){
    /* Slicing + concat, forced GC between every operation. */
    omnix_string *a=mkstr("hello ");
    omnix_string *b=mkstr("world");
    CHECK(gc_collect()==1);
    omnix_string *c=omnix_string_concat(a,b,-1,LN,LN);
    CHECK(gc_collect()==1);
    CHECK(str_eq_c(c,"hello world"));
    omnix_string *s1=result_str(omnix_b_str_slice((uint64_t)(uintptr_t)c,0,5,LN,LN));
    CHECK(gc_collect()==1);
    omnix_string *s2=result_str(omnix_b_str_slice((uint64_t)(uintptr_t)c,6,11,LN,LN));
    CHECK(gc_collect()==1);
    CHECK(str_eq_c(s1,"hello")&&str_eq_c(s2,"world"));
    omnix_string *uni=mkstr("h\xc3\xa9llo"); /* héllo */
    omnix_string *e=result_str(omnix_b_str_slice((uint64_t)(uintptr_t)uni,1,2,LN,LN));
    CHECK(gc_collect()==1);
    CHECK(e->len==2&&memcmp(e->bytes,"\xc3\xa9",2)==0);
    check_invariants();

    /* List growth (string elems referenced only by the list), pop,
     * remove, snapshot. */
    uint64_t lv=omnix_b_list_string(LN,LN);
    for(int i=0;i<100;i++){
        char buf[32];snprintf(buf,sizeof buf,"item-%d",i);
        omnix_string *item=mkstr(buf);
        omnix_b_push_string(lv,(uint64_t)(uintptr_t)item,LN,LN);
        item=NULL;
        if(i%10==9){scrub_stack();CHECK(gc_collect()==1);check_invariants();}
    }
    CHECK(omnix_b_len_string(lv,LN,LN)==100);
    scrub_stack();CHECK(gc_collect()==1);
    for(int i=0;i<100;i++){
        char buf[32];snprintf(buf,sizeof buf,"item-%d",i);
        CHECK(str_eq_c(list_str_at(lv,(uint64_t)i),buf));
    }
    uint64_t popped=omnix_b_pop_string(lv,LN,LN);
    CHECK(gc_collect()==1);
    CHECK(omnix_tagged_is(popped,LN,LN)==1);
    CHECK(str_eq_c((omnix_string*)(uintptr_t)omnix_tagged_payload(popped,LN,LN),"item-99"));
    CHECK(omnix_b_len_string(lv,LN,LN)==99);
    uint64_t removed=omnix_b_remove_string(lv,0,LN,LN);
    CHECK(gc_collect()==1);
    CHECK(str_eq_c((omnix_string*)(uintptr_t)omnix_tagged_payload(removed,LN,LN),"item-0"));
    CHECK(omnix_b_len_string(lv,LN,LN)==98);
    CHECK(str_eq_c(list_str_at(lv,0),"item-1"));
    uint64_t snap=omnix_b_snapshot_string(lv,LN,LN);
    CHECK(gc_collect()==1);
    omnix_b_push_string(lv,(uint64_t)(uintptr_t)mkstr("extra"),LN,LN);
    CHECK(gc_collect()==1);
    CHECK(omnix_b_len_string(snap,LN,LN)==98);
    CHECK(omnix_b_len_string(lv,LN,LN)==99);
    CHECK(str_eq_c(list_str_at(snap,97),"item-98"));
    check_invariants();

    /* Int list growth + sort. */
    uint64_t iv=omnix_b_list_int(LN,LN);
    for(int i=999;i>=0;i--){
        omnix_b_push_int(iv,(uint64_t)i,LN,LN);
        if(i%128==0)CHECK(gc_collect()==1);
    }
    omnix_b_sort_int(iv,LN,LN);
    CHECK(gc_collect()==1);
    CHECK(omnix_b_len_int(iv,LN,LN)==1000);
    for(int i=0;i<1000;i++)CHECK(L(iv)->elems[i]==(uint64_t)i);
    check_invariants();

    /* Map growth, put (insert + overwrite), get, remove, keys.
     * Keys/values referenced only by the map after each put. */
    uint64_t mv=omnix_b_map_string_string(LN,LN);
    for(int i=0;i<100;i++){
        char kb[32],vb[32];
        snprintf(kb,sizeof kb,"key-%d",i);
        snprintf(vb,sizeof vb,"val-%d",i);
        omnix_string *k=mkstr(kb),*v=mkstr(vb);
        uint64_t old=omnix_b_map_put_string(mv,(uint64_t)(uintptr_t)k,(uint64_t)(uintptr_t)v,LN,LN);
        CHECK(omnix_tagged_is(old,LN,LN)==0); /* None: fresh key */
        k=NULL;v=NULL;
        if(i%10==9){scrub_stack();CHECK(gc_collect()==1);check_invariants();}
    }
    CHECK(omnix_b_map_len_string(mv,LN,LN)==100);
    scrub_stack();CHECK(gc_collect()==1);
    for(int i=0;i<100;i++){
        char kb[32],vb[32];
        snprintf(kb,sizeof kb,"key-%d",i);
        snprintf(vb,sizeof vb,"val-%d",i);
        uint64_t got=omnix_b_map_get_string(mv,(uint64_t)(uintptr_t)mkstr(kb),LN,LN);
        CHECK(omnix_tagged_is(got,LN,LN)==1);
        CHECK(str_eq_c((omnix_string*)(uintptr_t)omnix_tagged_payload(got,LN,LN),vb));
    }
    CHECK(gc_collect()==1);
    uint64_t old=omnix_b_map_put_string(mv,(uint64_t)(uintptr_t)mkstr("key-7"),
                                        (uint64_t)(uintptr_t)mkstr("val-seven"),LN,LN);
    CHECK(gc_collect()==1);
    CHECK(str_eq_c((omnix_string*)(uintptr_t)omnix_tagged_payload(old,LN,LN),"val-7"));
    CHECK(omnix_b_map_len_string(mv,LN,LN)==100);
    uint64_t rm=omnix_b_map_remove_string(mv,(uint64_t)(uintptr_t)mkstr("key-7"),LN,LN);
    CHECK(gc_collect()==1);
    CHECK(str_eq_c((omnix_string*)(uintptr_t)omnix_tagged_payload(rm,LN,LN),"val-seven"));
    CHECK(omnix_b_map_len_string(mv,LN,LN)==99);
    uint64_t gone=omnix_b_map_get_string(mv,(uint64_t)(uintptr_t)mkstr("key-7"),LN,LN);
    CHECK(omnix_tagged_is(gone,LN,LN)==0);
    uint64_t keys=omnix_b_map_keys_string(mv,LN,LN);
    CHECK(gc_collect()==1);
    CHECK(omnix_b_len_string(keys,LN,LN)==99);
    CHECK(str_eq_c(list_str_at(keys,0),"key-0"));
    check_invariants();

    /* Split + join. */
    omnix_string *csv=mkstr("a,b,,c,d");
    uint64_t parts=omnix_b_str_split((uint64_t)(uintptr_t)csv,(uint64_t)(uintptr_t)mkstr(","),LN,LN);
    CHECK(gc_collect()==1);
    CHECK(omnix_b_len_string(parts,LN,LN)==5);
    CHECK(str_eq_c(list_str_at(parts,0),"a"));
    CHECK(str_eq_c(list_str_at(parts,2),""));
    CHECK(str_eq_c(list_str_at(parts,4),"d"));
    omnix_string *joined=(omnix_string*)(uintptr_t)omnix_b_str_join(parts,(uint64_t)(uintptr_t)mkstr("-"),LN,LN);
    CHECK(gc_collect()==1);
    CHECK(str_eq_c(joined,"a-b--c-d"));
    uint64_t chars=omnix_b_str_split((uint64_t)(uintptr_t)mkstr("abc"),(uint64_t)(uintptr_t)mkstr(""),LN,LN);
    CHECK(gc_collect()==1);
    CHECK(omnix_b_len_string(chars,LN,LN)==3);
    omnix_string *rejoined=(omnix_string*)(uintptr_t)omnix_b_str_join(chars,(uint64_t)(uintptr_t)mkstr(""),LN,LN);
    CHECK(gc_collect()==1);
    CHECK(str_eq_c(rejoined,"abc"));
    check_invariants();

    /* Garbage churn: live set above must survive untouched and live
     * bytes must not grow beyond the pre-churn baseline (8 MiB of
     * churn garbage reclaimed). <=, not ==: the baseline itself may
     * include a block retained only by a stale stack slot, which the
     * churn then overwrites and the collection reclaims. */
    scrub_stack();
    CHECK(gc_collect()==1);
    uint64_t live0=gc_live;
    churn(2000,4096);
    scrub_stack();
    CHECK(gc_collect()==1);
    check_invariants();
    CHECK(gc_live<=live0);
    CHECK(str_eq_c(joined,"a-b--c-d"));
    CHECK(str_eq_c(list_str_at(lv,0),"item-1"));
    CHECK(omnix_b_map_len_string(mv,LN,LN)==99);
    uint64_t got=omnix_b_map_get_string(mv,(uint64_t)(uintptr_t)mkstr("key-42"),LN,LN);
    CHECK(str_eq_c((omnix_string*)(uintptr_t)omnix_tagged_payload(got,LN,LN),"val-42"));
    CHECK(gc_collect()==1);
    check_invariants();
}

#ifdef GC_TEST_FORK
static void expect_trap_101(void (*child_fn)(void)){
    pid_t pid=fork();
    CHECK(pid>=0);
    if(pid==0){
        if(!freopen("/dev/null","w",stderr))_exit(2);
        child_fn();
        _exit(0); /* must not reach: child_fn traps */
    }
    int status=0;
    CHECK(waitpid(pid,&status,0)==pid);
    CHECK(WIFEXITED(status)&&WEXITSTATUS(status)==101);
}
static void child_budget_trap(void){
    /* Metadata failure + over budget: fail-closed trap, no blind sweep. */
    gc_test_fail_next_metadata=1;
    gc_live=OMNIX_HEAP_BUDGET;
    (void)omnix_alloc(16,LN,LN);
}
static void child_record_overflow(void){(void)omnix_record_make(UINT64_MAX/4,LN,LN);}
static void child_list_overflow(void){(void)list_impl_new(UINT64_MAX/2,LN,LN);}
static void child_string_overflow(void){(void)str_new("x",UINT64_MAX,LN,LN);}
static void child_alloc_overflow(void){(void)omnix_alloc(SIZE_MAX-1,LN,LN);}
static void test_traps(void){
    expect_trap_101(child_budget_trap);
    expect_trap_101(child_record_overflow);
    expect_trap_101(child_list_overflow);
    expect_trap_101(child_string_overflow);
    expect_trap_101(child_alloc_overflow);
    check_invariants(); /* parent state untouched by children */
}
#endif

/* P0-3/P0-4 regression: popped/removed tails cleared, fresh slack
 * zeroed, swept slab payload poisoned under ASan. */
static void test_p0_tail_and_slack(void){
    uint64_t lv=omnix_b_list_string(LN,LN);
    omnix_b_push_string(lv,(uint64_t)(uintptr_t)str_new("dead",4,LN,LN),LN,LN);
    (void)omnix_b_pop_string(lv,LN,LN);
    CHECK(L(lv)->elems[0]==0);
    omnix_b_push_string(lv,(uint64_t)(uintptr_t)str_new("a",1,LN,LN),LN,LN);
    omnix_b_push_string(lv,(uint64_t)(uintptr_t)str_new("b",1,LN,LN),LN,LN);
    (void)omnix_b_remove_string(lv,0,LN,LN);
    CHECK(L(lv)->elems[1]==0);
    uint64_t mv=omnix_b_map_string_string(LN,LN);
    omnix_b_map_put_string(mv,(uint64_t)(uintptr_t)str_new("k",1,LN,LN),
                           (uint64_t)(uintptr_t)str_new("v",1,LN,LN),LN,LN);
    (void)omnix_b_map_remove_string(mv,(uint64_t)(uintptr_t)str_new("k",1,LN,LN),LN,LN);
    CHECK(M(mv)->entries[0].key==NULL&&M(mv)->entries[0].val==0);
    uint64_t fresh=omnix_b_list_string(LN,LN);
    for(int i=0;i<8;i++)CHECK(L(fresh)->elems[i]==0);
    CHECK(gc_collect()==1);
    check_invariants();
}
int main(int argc,char **argv){
    omnix_init_args(argc,argv);
    test_empty_and_direct_index();
    test_interior_and_one_past_end();
    test_negative_control();
    test_metadata_failure();
    test_live_accounting_reuse();
    test_operations_forced_gc();
#ifdef GC_TEST_FORK
    test_traps();
#endif
    test_p0_tail_and_slack();
    scrub_stack();
    CHECK(gc_collect()==1);
    check_invariants();
    /* P0-3 lifecycle: swept payloads are poisoned; gc_free_all must
     * unpoison before free so reallocating the same addresses does
     * not inherit stale ASan shadow. Runs last: free_all tears down
     * GC state. */
    scrub_stack();
    CHECK(gc_collect()==1);
    gc_free_all();
    {
        char *big=(char*)malloc(GC_CHUNK_BYTES);
        CHECK(big!=NULL);
        memset(big,0x5a,GC_CHUNK_BYTES);
        CHECK(big[0]==0x5a&&big[GC_CHUNK_BYTES-1]==0x5a);
        free(big);
        for(int i=0;i<256;i++){
            char *q=(char*)malloc(64);
            CHECK(q!=NULL);
            memset(q,0x3c,64);
            CHECK(q[63]==0x3c);
            free(q);
        }
    }
    printf("gc_runtime_test: %d checks passed, %llu collections, %llu aborted, "
           "%llu metadata allocs, live=%llu free=%llu registered=%zu\n",
           checks,(unsigned long long)gc_collections,
           (unsigned long long)gc_aborted_collections,
           (unsigned long long)gc_test_metadata_allocs,
           (unsigned long long)gc_live,(unsigned long long)gc_free_bytes,
           registry_count());
    return 0;
}
