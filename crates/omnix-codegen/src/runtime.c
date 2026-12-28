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
#include <setjmp.h>
#if defined(__linux__)
#include <pthread.h>
#elif defined(__APPLE__)
#include <pthread.h>
#elif defined(_WIN32)
#include <windows.h>
#endif
#ifdef _WIN32
#include <io.h>
#include <fcntl.h>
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
/* Conservative mark-sweep reclamation (hybrid foundation, ADR 0003).
 * Every heap block carries a header and is in a registry list. When
 * allocation since the last collection exceeds max(16 MiB, 2x live bytes),
 * roots are scanned: callee-saved registers (setjmp), the whole main
 * stack, and every word of every registered block (conservative: any
 * word equal to a block start, or pointing inside a block, marks it).
 * Unmarked blocks go to size-class free lists (capped; excess returns
 * to the OS) and are reused, so RSS tracks live data, not history.
 * Allocation budget applies to live bytes after collection. */
typedef struct gc_block { struct gc_block *next; size_t size; uint64_t mark; uint64_t pad; } gc_block; /* 32B: data 16-aligned */
static gc_block *gc_head=NULL;
static gc_block *gc_free_buckets[257]={0}; /* size/16 classes to 4KiB, [256]=large */
static uint64_t gc_live=0, gc_since=0, gc_free_bytes=0, gc_collections=0, gc_threshold=33554432;
static void *gc_stack_base=NULL;
#define OMNIX_HEAP_BUDGET (1ULL<<30)
#define GC_FREE_CAP (32ULL<<20)
static void gc_free_all(void){
    while(gc_head){gc_block*n=gc_head->next;free(gc_head);gc_head=n;}
    for(int i=0;i<257;i++)while(gc_free_buckets[i]){gc_block*n=gc_free_buckets[i]->next;free(gc_free_buckets[i]);gc_free_buckets[i]=n;}
}
static size_t gc_bucket(size_t n){ size_t i=n/16; return i<256?i:256; }
static gc_block **gc_table=NULL; static size_t gc_table_cap=0;
static gc_block **gc_work=NULL; static size_t gc_work_len=0, gc_work_cap=0;
static void gc_push_work(gc_block*b){ if(gc_work_len==gc_work_cap){ gc_work_cap=gc_work_cap?gc_work_cap*2:1024; gc_work=(gc_block**)realloc(gc_work,gc_work_cap*sizeof(gc_block*)); } if(gc_work)gc_work[gc_work_len++]=b; }
static size_t gc_hash(uintptr_t v){ v^=v>>33; v*=0xff51afd7ed558ccdULL; v^=v>>33; v*=0xc4ceb9fe1a85ec53ULL; v^=v>>33; return (size_t)(v>>32); }
static void gc_table_build(void){
    size_t slots=1024;
    for(gc_block*b=gc_head;b;b=b->next) slots+=1;
    size_t cap=1024; while(cap<slots*2)cap*=2;
    free(gc_table); gc_table=(gc_block**)calloc(cap,sizeof(gc_block*)); gc_table_cap=gc_table?cap:0;
    if(!gc_table)return;
    for(gc_block*b=gc_head;b;b=b->next){
        uintptr_t lo=(uintptr_t)(b+1);
        size_t i=gc_hash(lo)&(cap-1);
        while(gc_table[i])i=(i+1)&(cap-1);
        gc_table[i]=b;
    }
}
static int gc_mark_ptr(uintptr_t v){
    if(!v||(v&7))return 0;
    if(gc_table){
        size_t i=gc_hash(v)&(gc_table_cap-1);
        while(gc_table[i]){ gc_block*b=gc_table[i];
            uintptr_t lo=(uintptr_t)(b+1);
            if(v>=lo&&v<lo+b->size){ if(b->mark)return 0; b->mark=1; gc_push_work(b); return 1; }
            i=(i+1)&(gc_table_cap-1);
        }
    }
    return 0;
}
static void gc_scan_words(const uintptr_t*lo,const uintptr_t*hi){
    for(const uintptr_t*p=lo;p<hi;p++) gc_mark_ptr(*p);
}
static void gc_collect(void){
    gc_collections++;
    for(gc_block*b=gc_head;b;b=b->next)b->mark=0;
    gc_table_build();     jmp_buf regs; setjmp(regs);
    gc_scan_words((const uintptr_t*)regs,(const uintptr_t*)((char*)regs+sizeof regs));
    volatile char marker=0; (void)marker;
    const uintptr_t *sp=(const uintptr_t*)((uintptr_t)&marker&~(uintptr_t)7);
    const uintptr_t *base=(const uintptr_t*)gc_stack_base;
    if(base&&base>sp) gc_scan_words(sp,base);
    else gc_scan_words(sp,sp+65536/sizeof(uintptr_t));
    while(gc_work_len){ gc_block*b=gc_work[--gc_work_len];
        const uintptr_t*w=(const uintptr_t*)(b+1);
        size_t words=b->size/sizeof(uintptr_t);
        for(size_t i=0;i<words;i++) gc_mark_ptr(w[i]);
    }
        gc_live=0;
    gc_block **pp=&gc_head;
    while(*pp){ gc_block*b=*pp;
        if(b->mark){ gc_live+=b->size; pp=&b->next; }
        else { *pp=b->next;
            if(gc_free_bytes+b->size<=GC_FREE_CAP){ size_t bi=gc_bucket(b->size); b->next=gc_free_buckets[bi]; gc_free_buckets[bi]=b; gc_free_bytes+=b->size; }
            else free(b);
        }
    }
    gc_since=0;
    gc_threshold=gc_live>16777216?gc_live*2:33554432;
}
static void *omnix_alloc(size_t n,int64_t line,int64_t col){
    if(n==0)n=8;
    if(n>SIZE_MAX-47) omnix_trap(5,line,col);
    n=(n+15)&~(size_t)15;
    static int gc_atexit_done=0; if(!gc_atexit_done){gc_atexit_done=1;atexit(gc_free_all);}
    if(gc_since>gc_threshold) gc_collect();
    if(gc_live+n>OMNIX_HEAP_BUDGET){ gc_collect();
        if(gc_live+n>OMNIX_HEAP_BUDGET) omnix_trap(5,line,col); }
    gc_block *b=NULL;
    { size_t bi=gc_bucket(n);
      gc_block *head=gc_free_buckets[bi];
      if(head&&head->size>=n&&head->size<=n+4096){ b=head; gc_free_buckets[bi]=b->next; gc_free_bytes-=b->size; }
    }
    if(!b){ b=(gc_block*)malloc(sizeof(gc_block)+n);
        if(!b){ gc_collect(); b=(gc_block*)malloc(sizeof(gc_block)+n); }
        if(!b) omnix_trap(5,line,col);
        b->size=n;
    }
    b->mark=1; /* newborn: never swept by a collection it triggers later in same expression without a root scan seeing it via caller frame */
    b->next=gc_head; gc_head=b;
    gc_since+=n; gc_live+=n;
    return (void*)(b+1);
}
static omnix_string *str_new(const char *bytes,uint64_t len,int64_t line,int64_t col){
    omnix_string *s=(omnix_string*)omnix_alloc(sizeof(uint64_t)+(size_t)len,line,col);
    s->len=len; if(len)memcpy(s->bytes,bytes,(size_t)len); return s;
}
static int g_argc=0; static char **g_argv=NULL;
void omnix_init_args(int argc,char **argv){
#if defined(__linux__)
    { pthread_attr_t at; void*addr=NULL; size_t sz=0;
      if(pthread_getattr_np(pthread_self(),&at)==0){
        if(pthread_attr_getstack(&at,&addr,&sz)==0&&addr) gc_stack_base=(char*)addr+sz;
        pthread_attr_destroy(&at); } }
#elif defined(__APPLE__)
    gc_stack_base=pthread_get_stackaddr_np(pthread_self());
#elif defined(_WIN32)
    { MEMORY_BASIC_INFORMATION mbi; char probe=0;
      if(VirtualQuery(&probe,&mbi,sizeof mbi)) gc_stack_base=(char*)mbi.BaseAddress+mbi.RegionSize; }
#endif
    if(!gc_stack_base){ volatile char probe=0; gc_stack_base=(void*)((char*)&probe+1048576); }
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
    uint64_t total=a->len+b->len;
    if(limit>=0&&total>(uint64_t)limit)omnix_trap(3,line,col);
    omnix_string *out=(omnix_string*)omnix_alloc(sizeof(uint64_t)+(size_t)total,line,col);
    out->len=total;
    if(a->len)memcpy(out->bytes,a->bytes,(size_t)a->len);
    if(b->len)memcpy(out->bytes+a->len,b->bytes,(size_t)b->len);
    return out;
}
int8_t omnix_string_eq(const omnix_string *a,const omnix_string *b){
    if(a==b)return 1;
    if(a->len!=b->len)return 0;
    if(a->len==0)return 1;
    return memcmp(a->bytes,b->bytes,(size_t)a->len)==0?1:0;
}
/* ---- G4 builtins: uint64_t omnix_b_<name>(args..., line, col) ---- */
#define B(name) uint64_t omnix_b_##name
static omnix_list *list_impl_new(uint64_t cap,int64_t line,int64_t col){
    omnix_list *l=(omnix_list*)omnix_alloc(sizeof(omnix_list)+cap*sizeof(uint64_t),line,col);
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
    uint64_t nc=l->cap?l->cap*2:8;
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
    list_grow(lv,line,col); omnix_list *l=L(lv);
    l->elems[l->len++]=v; return 0;
}
static uint64_t list_snapshot(uint64_t lv,int64_t line,int64_t col){
    omnix_list*l=L(lv); uint64_t nv=list_new(l->len?l->len:8,line,col);
    omnix_list*n=L(nv); n->len=l->len; memcpy(n->elems,l->elems,l->len*sizeof(uint64_t)); return nv;}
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
B(pop_int)(uint64_t lv,int64_t line,int64_t col){omnix_list*l=L(lv);
    return l->len?some_of(l->elems[--l->len],K_INT,line,col):none_of(K_INT,line,col);}
B(pop_string)(uint64_t lv,int64_t line,int64_t col){omnix_list*l=L(lv);
    return l->len?some_of(l->elems[--l->len],K_STRING,line,col):none_of(K_STRING,line,col);}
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
    l->len--; return some_of(v,kind,line,col);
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
B(sort_int)(uint64_t lv,int64_t line,int64_t col){(void)line;(void)col;omnix_list*l=L(lv);
    if(l->len>1)qsort(l->elems,(size_t)l->len,sizeof(uint64_t),cmp_i64);return 0;}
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
    static uint64_t seed=0;
    if(!seed){ seed=(uint64_t)(uintptr_t)&seed^((uint64_t)(uintptr_t)gc_head<<17);
        seed^=seed>>33; seed*=0xff51afd7ed558ccdULL; seed^=seed>>33; if(!seed)seed=1; }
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
    uint64_t*slots=(uint64_t*)omnix_alloc(slot_cap*sizeof(uint64_t),line,col);
    memset(slots,0,slot_cap*sizeof(uint64_t));
    for(uint64_t i=0;i<m->len;i++){
        uint64_t pos=map_hash(m->entries[i].key)&(slot_cap-1);
        while(slots[pos])pos=(pos+1)&(slot_cap-1);
        slots[pos]=i+1;
    }
    m->slots=slots;m->slot_cap=slot_cap;
}
static omnix_map *map_new(int64_t line,int64_t col){
    omnix_map*m=(omnix_map*)omnix_alloc(sizeof(omnix_map)+8*sizeof(omnix_entry),line,col);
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
    if((m->len+1)*10>=m->slot_cap*7)map_reindex(m,m->slot_cap?m->slot_cap*2:16,line,col);
    if(m->len==m->cap){
        uint64_t nc=m->cap?m->cap*2:8;
        omnix_map*n=(omnix_map*)omnix_alloc(sizeof(omnix_map)+nc*sizeof(omnix_entry),line,col);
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
    m->len--;
    /* Reindex in place reusing the slot array: allocating a fresh index
     * per remove retained slot_cap*8 bytes per call in the arena. */
    memset(m->slots,0,m->slot_cap*sizeof(uint64_t));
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
    for(uint64_t i=0;i<l->len;i++){total+=((omnix_string*)(uintptr_t)l->elems[i])->len;if(i)total+=sep->len;}
    omnix_string*out=(omnix_string*)omnix_alloc(sizeof(uint64_t)+(size_t)total,line,col);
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
B(int_to_string)(uint64_t v,int64_t line,int64_t col){char b[32];snprintf(b,sizeof b,"%lld",(long long)(int64_t)v);return str_from_c(b,line,col);}
B(uint_to_string)(uint64_t v,int64_t line,int64_t col){char b[32];snprintf(b,sizeof b,"%llu",(unsigned long long)v);return str_from_c(b,line,col);}
B(float_to_string)(uint64_t v,int64_t line,int64_t col){char b[512];fmt_float(bits_f64(v),b,sizeof b);return str_from_c(b,line,col);}
B(bool_to_string)(uint64_t v,int64_t line,int64_t col){return str_from_c(v?"true":"false",line,col);}
static char *str_to_c(const omnix_string*s,int64_t line,int64_t col){
    char*b=(char*)omnix_alloc((size_t)s->len+1,line,col);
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
        if(len+1>=cap){char*nb=(char*)omnix_alloc(cap*2,line,col);memcpy(nb,buf,len);buf=nb;cap*=2;}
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
    if(!f){char msg[512];snprintf(msg,sizeof msg,"cannot read %s: No such file or directory",path);
        return result_err(msg,K_STRING,line,col);}
    size_t cap=8192,len=0;char*buf=(char*)omnix_alloc(cap,line,col);size_t r;
    while((r=fread(buf+len,1,cap-len,f))>0){len+=r;
        if(len==cap){char*nb=(char*)omnix_alloc(cap*2,line,col);memcpy(nb,buf,len);buf=nb;cap*=2;}}
    int read_bad=ferror(f);
    fclose(f);
    if(read_bad){char msg[512];snprintf(msg,sizeof msg,"cannot read %s: No such file or directory",path);
        return result_err(msg,K_STRING,line,col);}
    if(!utf8_valid(buf,len)){char msg[512];snprintf(msg,sizeof msg,"file is not valid UTF-8: %s",path);
        return result_err(msg,K_STRING,line,col);}
    return result_ok((uint64_t)(uintptr_t)str_new(buf,len,line,col),K_STRING,line,col);
}
static uint64_t write_impl(uint64_t pv,uint64_t cv,const char*mode,int64_t line,int64_t col){
    omnix_string*ps=(omnix_string*)(uintptr_t)pv; if(memchr(ps->bytes,0,(size_t)ps->len))return result_err("path contains NUL",K_INT,line,col); char*path=str_to_c(ps,line,col);
    omnix_string*content=(omnix_string*)(uintptr_t)cv;
    FILE*f=fopen(path,mode);
    if(!f){char msg[512];snprintf(msg,sizeof msg,"cannot write %s: No such file or directory",path);
        return result_err(msg,K_INT,line,col);}
    size_t w=fwrite(content->bytes,1,(size_t)content->len,f);
    int bad=fclose(f)!=0||w!=(size_t)content->len;
    if(bad){char msg[512];snprintf(msg,sizeof msg,"cannot write %s: I/O error",path);
        return result_err(msg,K_INT,line,col);}
    return result_ok(content->len,K_INT,line,col);
}
B(write_file)(uint64_t p,uint64_t c,int64_t line,int64_t col){return write_impl(p,c,"wb",line,col);}
B(append_file)(uint64_t p,uint64_t c,int64_t line,int64_t col){return write_impl(p,c,"ab",line,col);}
B(file_exists)(uint64_t pv,int64_t line,int64_t col){
    omnix_string*ps=(omnix_string*)(uintptr_t)pv; if(memchr(ps->bytes,0,(size_t)ps->len))return 0; char*path=str_to_c(ps,line,col);
    FILE*f=fopen(path,"rb");if(f){fclose(f);return 1;}return 0;}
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
    omnix_record*r=(omnix_record*)omnix_alloc(sizeof(uint64_t)+2*n*sizeof(uint64_t),line,col);
    r->n=n;memset(r->fields,0,2*n*sizeof(uint64_t));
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
