//! Single-owner heap allocation prototype with deterministic destruction,
//! checked size arithmetic, and bounded live-memory accounting.

use crate::{AllocLedger, RuntimeError};
use std::alloc::{alloc, dealloc, Layout};
use std::ptr::{self, NonNull};

/// Single-owner heap box tracked against an `AllocLedger`.
/// Prevents double-free structurally via Rust ownership and supports
/// explicit `into_inner` consumption compatible with verifier `move`/`drop`.
pub struct Owned<'a, T> {
    ptr: NonNull<T>,
    layout: Layout,
    charged: usize,
    ledger: &'a AllocLedger,
}

impl<'a, T> Owned<'a, T> {
    pub fn try_new(value: T, ledger: &'a AllocLedger, limit: usize) -> Result<Self, RuntimeError> {
        let layout = Layout::new::<T>();
        let charged = layout.size();
        if charged == 0 {
            // ZST: no heap allocation, still track zero-byte owner safely.
            return Ok(Self {
                ptr: NonNull::dangling(),
                layout,
                charged: 0,
                ledger,
            });
        }
        ledger.try_charge(charged, limit)?;
        // SAFETY: `layout.size() > 0` checked above.
        let raw = unsafe { alloc(layout) } as *mut T;
        let ptr = match NonNull::new(raw) {
            Some(p) => p,
            None => {
                ledger.release(charged);
                return Err(RuntimeError::AllocFailed);
            }
        };
        // SAFETY: `ptr` is uniquely owned, aligned for `T`, and uninitialized.
        unsafe { ptr::write(ptr.as_ptr(), value) };
        Ok(Self {
            ptr,
            layout,
            charged,
            ledger,
        })
    }

    /// Consumes the owner, returns the inner value, and releases heap storage once.
    pub fn into_inner(self) -> T {
        let this = std::mem::ManuallyDrop::new(self);
        // SAFETY: `ptr` holds a live initialized `T`; `ManuallyDrop` prevents Drop from re-running.
        let value = unsafe { ptr::read(this.ptr.as_ptr()) };
        if this.charged > 0 {
            // SAFETY: allocated with `this.layout` and never freed elsewhere.
            unsafe { dealloc(this.ptr.as_ptr() as *mut u8, this.layout) };
            this.ledger.release(this.charged);
        }
        value
    }
}

impl<'a, T> AsRef<T> for Owned<'a, T> {
    fn as_ref(&self) -> &T {
        // SAFETY: `ptr` is valid and initialized for the lifetime of `self`.
        unsafe { self.ptr.as_ref() }
    }
}

impl<'a, T> AsMut<T> for Owned<'a, T> {
    fn as_mut(&mut self) -> &mut T {
        // SAFETY: `self` holds unique ownership.
        unsafe { self.ptr.as_mut() }
    }
}

impl<'a, T> Drop for Owned<'a, T> {
    fn drop(&mut self) {
        if self.charged > 0 {
            // SAFETY: `ptr` is initialized, uniquely owned, and dropped exactly once.
            unsafe {
                ptr::drop_in_place(self.ptr.as_ptr());
                dealloc(self.ptr.as_ptr() as *mut u8, self.layout);
            }
            self.ledger.release(self.charged);
        } else {
            // SAFETY: ZST dangling pointer is valid for `drop_in_place`.
            unsafe { ptr::drop_in_place(self.ptr.as_ptr()) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct DropCounter<'c>(&'c AtomicUsize);
    impl<'c> Drop for DropCounter<'c> {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn owned_deterministic_drop_and_budget() {
        let ledger = AllocLedger::new();
        let drops = AtomicUsize::new(0);
        {
            let o = Owned::try_new(DropCounter(&drops), &ledger, 1024).unwrap();
            assert_eq!(ledger.snapshot().live_bytes, std::mem::size_of::<DropCounter>());
            let _ = o.as_ref();
        }
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert_eq!(ledger.snapshot().live_bytes, 0);
        assert_eq!(ledger.snapshot().alloc_count, ledger.snapshot().free_count);

        let err = Owned::try_new([0u8; 64], &ledger, 32);
        assert!(matches!(err, Err(RuntimeError::BudgetExceeded { .. })));
    }

    #[test]
    fn owned_into_inner_drops_once() {
        let ledger = AllocLedger::new();
        let drops = AtomicUsize::new(0);
        let val = {
            let o = Owned::try_new(DropCounter(&drops), &ledger, 1024).unwrap();
            o.into_inner()
        };
        assert_eq!(drops.load(Ordering::Relaxed), 0);
        assert_eq!(ledger.snapshot().live_bytes, 0);
        drop(val);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }
}
