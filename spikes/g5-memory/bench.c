/* Isolated G5 memory spike. NOT linked to Omnix runtime/compiler.
 * Hand-specialised C upper bounds for each strategy; the compiler
 * analysis that would select a strategy does not exist yet.
 * "current" is a faithful-in-essence replica of ADR0003 addendum2:
 * 32B header, registry list, hash table rebuilt per collection,
 * conservative word scan of roots+heap, threshold max(32MiB,2*live),
 * size-class free buckets capped 32MiB. It scans an explicit root
 * array instead of stack/registers, which FAVOURS current (fewer
 * false retentions, less scan work). */
#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <time.h>
#include <stdatomic.h>
#include <sys/resource.h>

typedef struct Node { long a,b,c,d; void *p1,*p2; long e,f; } Node; /*64B*/
static long checksum; static volatile void* sink;
__attribute__((noinline)) static void* own_alloc(size_t n){ return malloc(n); }
__attribute__((noinline)) static void own_free(void*p){ free(p); } static long allocs, collections, leaked_bytes;
static double now_ms(void){ struct timespec t; clock_gettime(CLOCK_MONOTONIC,&t); return t.tv_sec*1e3+t.tv_nsec/1e6; }
static void touch(Node*n,long i){ n->a=i; n->b=i*3; n->c=i^0x5a5a; n->d=i+1; n->p1=0;n->p2=0;n->e=i*7;n->f=i-1; }
static long use(Node*n){ return n->a+n->b+n->c+n->d+n->e+n->f; }

/* ---- current conservative GC replica ---- */
typedef struct Blk{ struct Blk*next; size_t size; uint64_t mark,pad; } Blk;
static Blk *head=NULL,*buckets[257]={0};
static uint64_t live_b=0,since=0,free_b=0,threshold=33554432ULL;
static void **roots=NULL; static size_t nroots=0;
static Blk **table=NULL; static size_t tcap=0;
static size_t bucket_of(size_t n){ size_t i=n/16; return i<256?i:256; }
static size_t hashv(uintptr_t v){ v^=v>>33; v*=0xff51afd7ed558ccdULL; v^=v>>33; v*=0xc4ceb9fe1a85ec53ULL; v^=v>>33; return (size_t)(v>>32); }
static Blk **work=NULL; static size_t wlen=0,wcap=0;
static void pushw(Blk*b){ if(wlen==wcap){ wcap=wcap?wcap*2:1024; work=realloc(work,wcap*sizeof(void*)); } work[wlen++]=b; }
static void mark_ptr(uintptr_t v){
  if(!table||!v) return; size_t i=hashv(v)&(tcap-1);
  while(table[i]){ Blk*b=table[i]; uintptr_t lo=(uintptr_t)(b+1);
    if(v>=lo&&v<lo+b->size){ if(!b->mark){b->mark=1;pushw(b);} return; }
    i=(i+1)&(tcap-1); }
}
static void cur_collect(void){
  collections++; size_t slots=0;
  for(Blk*b=head;b;b=b->next){ b->mark=0; slots++; }
  size_t cap=1024; while(cap<slots*2) cap*=2;
  free(table); table=calloc(cap,sizeof(void*)); tcap=cap;
  for(Blk*b=head;b;b=b->next){ uintptr_t lo=(uintptr_t)(b+1); size_t i=hashv(lo)&(cap-1);
    while(table[i]) i=(i+1)&(cap-1); table[i]=b; }
  for(size_t i=0;i<nroots;i++) mark_ptr((uintptr_t)roots[i]);
  while(wlen){ Blk*b=work[--wlen]; uintptr_t*w=(uintptr_t*)(b+1);
    for(size_t i=0;i<b->size/sizeof(uintptr_t);i++) mark_ptr(w[i]); }
  live_b=0; Blk**pp=&head;
  while(*pp){ Blk*b=*pp;
    if(b->mark){ live_b+=b->size; pp=&b->next; }
    else { *pp=b->next;
      if(free_b+b->size<=33554432ULL){ size_t bi=bucket_of(b->size); b->next=buckets[bi]; buckets[bi]=b; free_b+=b->size; }
      else free(b); } }
  since=0; threshold=live_b>16777216ULL?live_b*2:33554432ULL;
}
static void *cur_alloc(size_t n){
  allocs++; if(since>threshold) cur_collect();
  Blk*b=NULL; size_t bi=bucket_of(n); Blk*h=buckets[bi];
  if(h&&h->size>=n&&h->size<=n+4096){ b=h; buckets[bi]=b->next; free_b-=b->size; }
  if(!b) b=malloc(sizeof(Blk)+n);
  b->size=n; b->mark=1; b->next=head; head=b; since+=n; live_b+=n;
  return b+1;
}

/* ---- region ---- */
typedef struct Chunk{ struct Chunk*next; size_t cap,used; char data[]; } Chunk;
static Chunk *rch=NULL,*rcur=NULL,*rtail=NULL;
static void *region_alloc(size_t n){
  allocs++; n=(n+15)&~(size_t)15;
  if(!rcur||rcur->used+n>rcur->cap){
    if(rcur&&rcur->next&&rcur->next->cap>=n){ rcur=rcur->next; rcur->used=0; }
    else { size_t cap=n>65536?n:65536; Chunk*c=malloc(sizeof(Chunk)+cap);
      c->cap=cap;c->used=0;c->next=NULL;
      if(rtail)rtail->next=c; else rch=c; rtail=c; rcur=c; } }
  void*p=rcur->data+rcur->used; rcur->used+=n; return p;
}
static void region_reset(void){ for(Chunk*c=rch;c;c=c->next)c->used=0; rcur=rch; }

/* ---- RC ---- */
typedef struct Rc{ long strong; _Atomic long astrong; Node n; } Rc;
static Rc* rc_new(long i){ allocs++; Rc*r=malloc(sizeof(Rc)); r->strong=1; atomic_init(&r->astrong,1); touch(&r->n,i); return r; }
static void rc_release(Rc*r){ if(--r->strong==0) free(r); }
__attribute__((noinline)) static void rc_retain_escaping(Rc*r){ r->strong++; }
__attribute__((noinline)) static void rc_release_escaping(Rc*r){ if(--r->strong==0) free(r); }

/* ---- selective precise GC (cycle-capable nodes only) ---- */
typedef struct Gc{ struct Gc*next; int mark; Node n; } Gc;
static Gc *ghead=NULL; static Gc **groots=NULL; static size_t ngroots=0;
static Gc* gc_new(long i){ allocs++; Gc*g=malloc(sizeof(Gc)); g->mark=0; g->next=ghead; ghead=g; touch(&g->n,i); return g; }
static void gc_mark(Gc*g){ if(!g||g->mark)return; g->mark=1; gc_mark(g->n.p1); gc_mark(g->n.p2); }
static void sel_collect(void){ collections++;
  for(Gc*g=ghead;g;g=g->next)g->mark=0;
  for(size_t i=0;i<ngroots;i++) gc_mark(groots[i]);
  Gc**pp=&ghead; while(*pp){ Gc*g=*pp; if(g->mark) pp=&g->next; else {*pp=g->next; free(g);} } }

/* ---- workloads ---- */
static int eq(const char*a,const char*b){ return !strcmp(a,b); }

static void w_churn(const char*s,long N){ /* non-escaping 64B churn */
  if(eq(s,"current")){ roots=calloc(1,sizeof(void*)); nroots=1;
    for(long i=0;i<N;i++){ Node*n=cur_alloc(64); touch(n,i); roots[0]=n; checksum+=use(n);} roots[0]=0; cur_collect(); }
  else if(eq(s,"stack")){ for(long i=0;i<N;i++){ Node n; touch(&n,i); checksum+=use(&n);} allocs=N; }
  else if(eq(s,"owned")){ for(long i=0;i<N;i++){ allocs++; Node*n=own_alloc(64); touch(n,i); sink=n; checksum+=use(n); own_free(n);} }
  else if(eq(s,"region")){ for(long i=0;i<N;i++){ if(i%1000==0)region_reset(); Node*n=region_alloc(64); touch(n,i); checksum+=use(n);} region_reset(); }
  else if(eq(s,"rc")){ for(long i=0;i<N;i++){ Rc*r=rc_new(i); checksum+=use(&r->n); rc_release(r);} }
}
static Node* tree_owned(long n,long i){ if(n==0)return 0; allocs++; Node*x=own_alloc(64); touch(x,i);
  x->p1=tree_owned(n/2,i+1); x->p2=tree_owned(n-n/2-1,i+2); return x; }
static long tree_sum(Node*x){ return x?x->a+tree_sum(x->p1)+tree_sum(x->p2):0; }
static void tree_free(Node*x){ if(!x)return; tree_free(x->p1); tree_free(x->p2); own_free(x); }
static Node* tree_cur(long n,long i){ if(n==0)return 0; Node*x=cur_alloc(64); touch(x,i);
  x->p1=tree_cur(n/2,i+1); x->p2=tree_cur(n-n/2-1,i+2); return x; }
static Node* tree_region(long n,long i){ if(n==0)return 0; Node*x=region_alloc(64); touch(x,i);
  x->p1=tree_region(n/2,i+1); x->p2=tree_region(n-n/2-1,i+2); return x; }
static void w_tree(const char*s,long N){ long reps=20, nodes=N;
  if(eq(s,"current")){ roots=calloc(1,sizeof(void*)); nroots=1;
    for(long r=0;r<reps;r++){ Node*t=tree_cur(nodes,r); roots[0]=t; checksum+=tree_sum(t); roots[0]=0; } cur_collect(); }
  else if(eq(s,"owned")) for(long r=0;r<reps;r++){ Node*t=tree_owned(nodes,r); checksum+=tree_sum(t); tree_free(t); }
  else if(eq(s,"region")) for(long r=0;r<reps;r++){ region_reset(); Node*t=tree_region(nodes,r); checksum+=tree_sum(t); }
}
static void w_request(const char*s,long N){ long per=200; /* N requests */
  if(eq(s,"current")){ roots=calloc(per,sizeof(void*)); nroots=per;
    for(long q=0;q<N;q++){ for(long i=0;i<per;i++){ Node*n=cur_alloc(64); touch(n,q+i); roots[i]=n; checksum+=use(n);} memset(roots,0,per*sizeof(void*)); } cur_collect(); }
  else if(eq(s,"region")) for(long q=0;q<N;q++){ region_reset(); for(long i=0;i<per;i++){ Node*n=region_alloc(64); touch(n,q+i); checksum+=use(n);} }
  else if(eq(s,"owned")){ Node**v=malloc(per*sizeof(void*));
    for(long q=0;q<N;q++){ for(long i=0;i<per;i++){ allocs++; v[i]=own_alloc(64); touch(v[i],q+i); checksum+=use(v[i]); }
      for(long i=0;i<per;i++) own_free(v[i]); } }
  else if(eq(s,"rc")){ Rc**v=malloc(per*sizeof(void*));
    for(long q=0;q<N;q++){ for(long i=0;i<per;i++){ v[i]=rc_new(q+i); checksum+=use(&v[i]->n); }
      for(long i=0;i<per;i++) rc_release(v[i]); } }
}
static void w_share(const char*s,long N){ /* shared DAG handle churn */
  if(eq(s,"current")){ roots=calloc(1,sizeof(void*)); nroots=1; Node*n=cur_alloc(64); touch(n,7); roots[0]=n;
    for(long i=0;i<N;i++){ Node*h=n; sink=h; checksum+=h->a; } }
  else if(eq(s,"rc")){ Rc*r=rc_new(7); for(long i=0;i<N;i++){ rc_retain_escaping(r); checksum+=r->n.a; rc_release_escaping(r); } rc_release(r); }
  else if(eq(s,"arc")){ Rc*r=rc_new(7); for(long i=0;i<N;i++){ atomic_fetch_add_explicit(&r->astrong,1,memory_order_relaxed);
      checksum+=r->n.a; atomic_fetch_sub_explicit(&r->astrong,1,memory_order_acq_rel); } free(r); }
  else if(eq(s,"clone")){ Node src; touch(&src,7); for(long i=0;i<N;i++){ allocs++; Node*n=own_alloc(64); *n=src; sink=n; checksum+=n->a; own_free(n);} }
}
static void w_cycle(const char*s,long N){ long reps=10; /* N 2-cycles per rep, then drop roots */
  if(eq(s,"current")){ roots=calloc(1,sizeof(void*)); nroots=1;
    for(long r=0;r<reps;r++){ for(long i=0;i<N;i++){ Node*a=cur_alloc(64),*b=cur_alloc(64);
      touch(a,i);touch(b,i); a->p1=b;b->p1=a; roots[0]=a; checksum+=a->a+b->a; } roots[0]=0; cur_collect(); } }
  else if(eq(s,"rc")){ for(long r=0;r<reps;r++) for(long i=0;i<N;i++){ Rc*a=rc_new(i),*b=rc_new(i);
      a->n.p1=b;b->n.p1=a; a->strong++; b->strong++; checksum+=a->n.a+b->n.a;
      rc_release(a); rc_release(b); leaked_bytes+=2*(long)sizeof(Rc); } }
  else if(eq(s,"selgc")){ groots=calloc(1,sizeof(void*)); ngroots=1;
    for(long r=0;r<reps;r++){ for(long i=0;i<N;i++){ Gc*a=gc_new(i),*b=gc_new(i);
        a->n.p1=b;b->n.p1=a; groots[0]=a; checksum+=a->n.a+b->n.a; } groots[0]=0; sel_collect(); } }
  else if(eq(s,"region")){ for(long r=0;r<reps;r++){ region_reset();
      for(long i=0;i<N;i++){ Node*a=region_alloc(64),*b=region_alloc(64); touch(a,i);touch(b,i);
        a->p1=b;b->p1=a; checksum+=a->a+b->a; } } region_reset(); }
}
static void w_live(const char*s,long N){ long live_n=200000; /* large live set + churn N */
  if(eq(s,"current")){ roots=calloc(live_n+1,sizeof(void*)); nroots=live_n+1;
    for(long i=0;i<live_n;i++){ Node*n=cur_alloc(64); touch(n,i); roots[i]=n; }
    for(long i=0;i<N;i++){ Node*n=cur_alloc(64); touch(n,i); roots[live_n]=n; checksum+=use(n); }
    checksum+=((Node*)roots[live_n-1])->a; }
  else if(eq(s,"hybrid")){ Node**v=malloc(live_n*sizeof(void*)); /* owned live + stack churn: no scan */
    for(long i=0;i<live_n;i++){ allocs++; v[i]=own_alloc(64); touch(v[i],i); }
    for(long i=0;i<N;i++){ Node n; touch(&n,i); checksum+=use(&n); }
    checksum+=v[live_n-1]->a; for(long i=0;i<live_n;i++)own_free(v[i]); }
  else if(eq(s,"region")){ Node**v=malloc(live_n*sizeof(void*));
    for(long i=0;i<live_n;i++){ v[i]=region_alloc(64); touch(v[i],i); }
    /* churn in a second region would need separate arena; reuse owned-stack hybrid path note */
    for(long i=0;i<N;i++){ Node n; touch(&n,i); checksum+=use(&n); }
    checksum+=v[live_n-1]->a; }
}

int main(int argc,char**argv){
  if(argc<4){ fprintf(stderr,"usage: bench <workload> <strategy> <N>\n"); return 2; }
  const char*w=argv[1],*s=argv[2]; long N=atol(argv[3]);
  double t0=now_ms();
  if(eq(w,"churn"))w_churn(s,N); else if(eq(w,"tree"))w_tree(s,N);
  else if(eq(w,"request"))w_request(s,N); else if(eq(w,"share"))w_share(s,N);
  else if(eq(w,"cycle"))w_cycle(s,N); else if(eq(w,"live"))w_live(s,N);
  else { fprintf(stderr,"unknown workload\n"); return 2; }
  double ms=now_ms()-t0; long hwm=0; FILE*f=fopen("/proc/self/status","r");
  if(f){ char line[256]; while(fgets(line,sizeof line,f)) if(sscanf(line,"VmHWM: %ld kB",&hwm)==1)break; fclose(f); }
  if(!hwm){ struct rusage ru; getrusage(RUSAGE_SELF,&ru); hwm=ru.ru_maxrss; }
  printf("{\"workload\":\"%s\",\"strategy\":\"%s\",\"n\":%ld,\"ms\":%.3f,\"peak_rss_kib\":%ld,\"allocs\":%ld,\"collections\":%ld,\"leaked_bytes\":%ld,\"checksum\":%ld}\n",
    w,s,N,ms,hwm,allocs,collections,leaked_bytes,checksum);
  return 0;
}
