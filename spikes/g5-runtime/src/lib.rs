//! Experimental G5 memory runtime prototypes.
//!
//! Isolated research crate under `spikes/g5-runtime/`. Does NOT modify G4
//! production runtime (`crates/omnix-codegen/src/runtime.c`) or Astra's
//! experimental verifier (`spikes/g5-verifier/`).

pub mod collections;
pub mod ffi_contract;
pub mod owned;
pub mod rc;
pub mod region;
pub mod string;

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// Stable trap codes aligned with Omnix G4 `runtime.c` ABI v2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapCode {
    Overflow = 1,      // OMX-RUNTIME-001
    DivZero = 2,       // OMX-RUNTIME-002
    RuntimeError = 3,  // OMX-RUNTIME-003
    Bounds = 4,        // OMX-RUNTIME-004
    AllocFailure = 5,  // OMX-RUNTIME-005
    CallDepth = 7,     // OMX-LIMIT-007
    StringLimit = 30,  // OMX-LIMIT-003
    InvalidUtf8 = 31,  // OMX-UTF8-001
    RcOverflow = 32,   // OMX-RC-001
    DoubleDrop = 33,   // OMX-MEM-DOUBLE-DROP
}

/// Fallible allocation / validation error returned by experimental runtime APIs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    SizeOverflow,
    BudgetExceeded { requested: usize, live: usize, limit: usize },
    AllocFailed,
    InvalidAlignment(usize),
    InvalidLength { len: usize, limit: usize },
    InvalidUtf8,
    OutOfBounds { index: usize, len: usize },
    RcOverflow,
}

/// Configurable runtime memory limits for bounded execution.
#[derive(Clone, Copy, Debug)]
pub struct RuntimeLimits {
    pub max_live_bytes: usize,
    pub max_string_bytes: usize,
    pub max_region_bytes: usize,
}

impl Default for RuntimeLimits {
    fn default() -> Self {
        Self {
            max_live_bytes: 1024 * 1024 * 1024, // 1 GiB (matches G4 live budget)
            max_string_bytes: 100_000,          // matches G4 default string limit
            max_region_bytes: 64 * 1024 * 1024, // 64 MiB default region cap
        }
    }
}

/// Thread-safe allocation accounting ledger for benchmarking & leak checks.
#[derive(Default)]
pub struct AllocLedger {
    live_bytes: AtomicUsize,
    peak_live_bytes: AtomicUsize,
    alloc_count: AtomicU64,
    free_count: AtomicU64,
    total_bytes_allocated: AtomicU64,
    copy_bytes: AtomicU64,
}

impl AllocLedger {
    pub const fn new() -> Self {
        Self {
            live_bytes: AtomicUsize::new(0),
            peak_live_bytes: AtomicUsize::new(0),
            alloc_count: AtomicU64::new(0),
            free_count: AtomicU64::new(0),
            total_bytes_allocated: AtomicU64::new(0),
            copy_bytes: AtomicU64::new(0),
        }
    }

    pub fn try_charge(&self, bytes: usize, limit: usize) -> Result<(), RuntimeError> {
        let mut cur = self.live_bytes.load(Ordering::Relaxed);
        loop {
            let next = cur.checked_add(bytes).ok_or(RuntimeError::SizeOverflow)?;
            if next > limit {
                return Err(RuntimeError::BudgetExceeded {
                    requested: bytes,
                    live: cur,
                    limit,
                });
            }
            match self.live_bytes.compare_exchange_weak(
                cur,
                next,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    self.peak_live_bytes.fetch_max(next, Ordering::Relaxed);
                    self.alloc_count.fetch_add(1, Ordering::Relaxed);
                    self.total_bytes_allocated
                        .fetch_add(bytes as u64, Ordering::Relaxed);
                    return Ok(());
                }
                Err(actual) => cur = actual,
            }
        }
    }

    pub fn release(&self, bytes: usize) {
        self.live_bytes.fetch_sub(bytes, Ordering::AcqRel);
        self.free_count.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_copy(&self, bytes: usize) {
        self.copy_bytes.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> AllocSnapshot {
        AllocSnapshot {
            live_bytes: self.live_bytes.load(Ordering::Acquire),
            peak_live_bytes: self.peak_live_bytes.load(Ordering::Acquire),
            alloc_count: self.alloc_count.load(Ordering::Acquire),
            free_count: self.free_count.load(Ordering::Acquire),
            total_bytes_allocated: self.total_bytes_allocated.load(Ordering::Acquire),
            copy_bytes: self.copy_bytes.load(Ordering::Acquire),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocSnapshot {
    pub live_bytes: usize,
    pub peak_live_bytes: usize,
    pub alloc_count: u64,
    pub free_count: u64,
    pub total_bytes_allocated: u64,
    pub copy_bytes: u64,
}

/// Checked alignment rounding helper (power-of-two alignments only).
pub fn align_up(offset: usize, align: usize) -> Result<usize, RuntimeError> {
    if align == 0 || !align.is_power_of_two() {
        return Err(RuntimeError::InvalidAlignment(align));
    }
    let mask = align - 1;
    offset
        .checked_add(mask)
        .map(|v| v & !mask)
        .ok_or(RuntimeError::SizeOverflow)
}

/// Checked `count * elem_size` helper.
pub fn checked_array_bytes(count: usize, elem_size: usize) -> Result<usize, RuntimeError> {
    count.checked_mul(elem_size).ok_or(RuntimeError::SizeOverflow)
}
