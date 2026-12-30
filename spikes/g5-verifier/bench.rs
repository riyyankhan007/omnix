use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    mem::size_of,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    time::Instant,
};

struct Counter;
static CALLS: AtomicUsize = AtomicUsize::new(0);
#[global_allocator]
static COUNTER: Counter = Counter;
// Forward layouts and pointers unchanged. The instrumentation never allocates.
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        System.realloc(p, l, n)
    }
}

#[cfg(windows)]
fn peak() -> usize {
    #[link(name = "kernel32")]
    extern "system" {
        fn K32GetProcessMemoryInfo(p: isize, buf: *mut usize, size: u32) -> i32;
    }
    // PROCESS_MEMORY_COUNTERS on Win64: two DWORDs then PeakWorkingSetSize.
    let mut counters = [0usize; 10];
    let n = std::mem::size_of_val(&counters) as u32;
    assert_eq!(size_of::<usize>(), 8);
    assert_ne!(
        unsafe { K32GetProcessMemoryInfo(-1, counters.as_mut_ptr(), n) },
        0
    );
    counters[1]
}
#[cfg(not(windows))]
fn peak() -> usize {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .find(|l| l.starts_with("VmHWM:"))
        .and_then(|l| l.split_whitespace().nth(1)?.parse::<usize>().ok())
        .unwrap_or(0)
        * 1024
}
enum Small {
    Inline([u8; 22], usize),
    Heap(String),
}
impl Small {
    fn make(s: &str) -> Self {
        if s.len() > 22 {
            return Self::Heap(s.into());
        }
        let mut buf = [0; 22];
        buf[..s.len()].copy_from_slice(s.as_bytes());
        Self::Inline(buf, s.len())
    }
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Inline(b, n) => &b[..*n],
            Self::Heap(s) => s.as_bytes(),
        }
    }
}
fn fill(out: &mut [u8], s: &str) {
    out[..s.len()].copy_from_slice(s.as_bytes())
}
const N: usize = 1000;
fn measure<T>(
    mut build: impl FnMut(usize) -> T,
    mut observe: impl FnMut(&T) -> usize,
    copies: usize,
) {
    let mut buffer = Vec::with_capacity(N);
    for batch in 0..100 {
        let before = CALLS.load(Relaxed);
        let start = Instant::now();
        let mut sum = 0;
        for i in 0..N {
            buffer.push(black_box(build(i)));
            sum += observe(buffer.last().unwrap());
        }
        let drop_start = Instant::now();
        buffer.clear();
        let drop_ns = drop_start.elapsed().as_nanos();
        let ns = start.elapsed().as_nanos();
        let calls = CALLS.load(Relaxed) - before;
        let rss = peak();
        println!(
            "{batch},{ns},{drop_ns},{calls},{copies},{},{rss},{sum}",
            size_of::<T>()
        );
    }
}
fn score(b: &[u8]) -> usize {
    b.iter().map(|&v| v as usize).sum()
}
fn main() {
    let arg = std::env::args().nth(1).unwrap();
    let s = black_box("ownership");
    let bytes = N * s.len();
    assert_eq!(
        Small::make("01234567890123456789012").bytes(),
        b"01234567890123456789012"
    );
    match arg.as_str() {
        "owned" => measure(|_| s.to_owned(), |x| score(x.as_bytes()), bytes),
        "borrow" => measure(|_| s, |x| score(x.as_bytes()), 0),
        "small" => measure(|_| Small::make(s), |x| score(x.bytes()), bytes),
        "stack" => measure(
            |_| {
                let mut temp = [0; 22];
                fill(&mut temp, s);
                black_box(score(&temp[..s.len()]))
            },
            |x| *x,
            bytes,
        ),
        "clone" => measure(
            |_| {
                let tmp = s.to_owned();
                black_box(&tmp).clone()
            },
            |x| score(x.as_bytes()),
            2 * bytes,
        ),
        "elide" => measure(
            |_| {
                let tmp = s.to_owned();
                black_box(tmp)
            },
            |x| score(x.as_bytes()),
            bytes,
        ),
        "destination" => measure(
            |_| {
                let mut dst = Box::new([0; 22]);
                fill(&mut *dst, s);
                dst
            },
            |x| score(&x[..s.len()]),
            bytes,
        ),
        "temporary" => measure(
            |_| {
                let mut tmp = [0; 22];
                fill(&mut tmp, s);
                Box::new(*black_box(&tmp))
            },
            |x| score(&x[..s.len()]),
            bytes + 22 * N,
        ),
        "region" => {
            // One backing store per group of eight strings.
            measure(
                |_| {
                    let mut region = Vec::with_capacity(8 * s.len());
                    for _ in 0..8 {
                        region.extend_from_slice(s.as_bytes())
                    }
                    region
                },
                |x| x.chunks_exact(s.len()).map(score).sum(),
                8 * bytes,
            )
        }
        "separate" => measure(
            |_| std::array::from_fn::<_, 8, _>(|_| s.to_owned()),
            |x| x.iter().map(|v| score(v.as_bytes())).sum(),
            8 * bytes,
        ),
        "grow" | "reserve" => measure(
            |i| {
                let mut v = Vec::with_capacity(if arg == "reserve" { 8 } else { 0 });
                for j in 0..8 {
                    v.push((i + j) as u64)
                }
                v
            },
            |x| (x[0] + x[7] + 8) as usize,
            0,
        ),
        "churn" => {
            let start = Instant::now();
            let mut total = 0u64;
            let before = CALLS.load(Relaxed);
            for i in 0..2_000_000u64 {
                let xs = black_box(vec![i, i + 1, i + 2, i + 3, i + 4, i + 5, i + 6, i + 7]);
                total += xs[0] + xs[7] + xs.len() as u64;
            }
            assert_eq!(total, 4000028000000);
            let ns = start.elapsed().as_nanos();
            let calls = CALLS.load(Relaxed) - before;
            println!(
                "0,{ns},,{calls},0,{},{},{total}",
                size_of::<Vec<u64>>(),
                peak()
            );
        }
        _ => panic!("unknown experiment"),
    }
}
