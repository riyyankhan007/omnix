//! Explicit reference counting experiments:
//! - `LocalRc<T>` / `LocalWeak<T>`: non-atomic, single-threaded, overflow-checked
//! - `SharedArc<T>` / `SharedWeak<T>`: atomic Acquire/Release + fence before Drop
//!
//! Research prototype only — NOT authorized for production language inclusion.

use crate::RuntimeError;
use std::cell::Cell;
use std::ptr::NonNull;
use std::sync::atomic::{fence, AtomicUsize, Ordering};

struct LocalInner<T> {
    strong: Cell<usize>,
    weak: Cell<usize>, // includes 1 implicit weak representing all strong refs
    value: std::mem::ManuallyDrop<T>,
}

/// Non-atomic single-threaded RC with overflow checking and weak refs.
pub struct LocalRc<T> {
    ptr: NonNull<LocalInner<T>>,
}

pub struct LocalWeak<T> {
    ptr: NonNull<LocalInner<T>>,
}

impl<T> LocalRc<T> {
    pub fn new(value: T) -> Self {
        let boxed = Box::new(LocalInner {
            strong: Cell::new(1),
            weak: Cell::new(1),
            value: std::mem::ManuallyDrop::new(value),
        });
        Self {
            ptr: NonNull::new(Box::into_raw(boxed)).expect("Box pointer non-null"),
        }
    }

    pub fn strong_count(&self) -> usize {
        unsafe { self.ptr.as_ref().strong.get() }
    }

    pub fn weak_count(&self) -> usize {
        unsafe { self.ptr.as_ref().weak.get().saturating_sub(1) }
    }

    pub fn try_clone(&self) -> Result<Self, RuntimeError> {
        let inner = unsafe { self.ptr.as_ref() };
        let next = inner
            .strong
            .get()
            .checked_add(1)
            .ok_or(RuntimeError::RcOverflow)?;
        inner.strong.set(next);
        Ok(Self { ptr: self.ptr })
    }

    pub fn downgrade(&self) -> Result<LocalWeak<T>, RuntimeError> {
        let inner = unsafe { self.ptr.as_ref() };
        let next = inner
            .weak
            .get()
            .checked_add(1)
            .ok_or(RuntimeError::RcOverflow)?;
        inner.weak.set(next);
        Ok(LocalWeak { ptr: self.ptr })
    }
}

impl<T> AsRef<T> for LocalRc<T> {
    fn as_ref(&self) -> &T {
        unsafe { &self.ptr.as_ref().value }
    }
}

impl<T> Drop for LocalRc<T> {
    fn drop(&mut self) {
        let inner = unsafe { self.ptr.as_ref() };
        let prev = inner.strong.get();
        inner.strong.set(prev - 1);
        if prev == 1 {
            // Strong count is now 0 before drop runs (re-entrant weak upgrades see None).
            unsafe {
                std::mem::ManuallyDrop::drop(&mut (*self.ptr.as_ptr()).value);
            }
            let wprev = inner.weak.get();
            inner.weak.set(wprev - 1);
            if wprev == 1 {
                unsafe { drop(Box::from_raw(self.ptr.as_ptr())) };
            }
        }
    }
}

impl<T> LocalWeak<T> {
    pub fn upgrade(&self) -> Option<LocalRc<T>> {
        let inner = unsafe { self.ptr.as_ref() };
        let s = inner.strong.get();
        if s == 0 {
            return None;
        }
        inner.strong.set(s.checked_add(1)?);
        Some(LocalRc { ptr: self.ptr })
    }
}

impl<T> Drop for LocalWeak<T> {
    fn drop(&mut self) {
        let inner = unsafe { self.ptr.as_ref() };
        let wprev = inner.weak.get();
        inner.weak.set(wprev - 1);
        if wprev == 1 {
            unsafe { drop(Box::from_raw(self.ptr.as_ptr())) };
        }
    }
}

struct SharedInner<T> {
    strong: AtomicUsize,
    weak: AtomicUsize,
    value: std::mem::ManuallyDrop<T>,
}

/// Atomic cross-thread RC with explicit Acquire/Release memory ordering.
pub struct SharedArc<T> {
    ptr: NonNull<SharedInner<T>>,
}

pub struct SharedWeak<T> {
    ptr: NonNull<SharedInner<T>>,
}

unsafe impl<T: Send + Sync> Send for SharedArc<T> {}
unsafe impl<T: Send + Sync> Sync for SharedArc<T> {}
unsafe impl<T: Send + Sync> Send for SharedWeak<T> {}
unsafe impl<T: Send + Sync> Sync for SharedWeak<T> {}

impl<T> SharedArc<T> {
    pub fn new(value: T) -> Self {
        let boxed = Box::new(SharedInner {
            strong: AtomicUsize::new(1),
            weak: AtomicUsize::new(1),
            value: std::mem::ManuallyDrop::new(value),
        });
        Self {
            ptr: NonNull::new(Box::into_raw(boxed)).expect("Box pointer non-null"),
        }
    }

    pub fn strong_count(&self) -> usize {
        unsafe { self.ptr.as_ref().strong.load(Ordering::Acquire) }
    }

    pub fn try_clone(&self) -> Result<Self, RuntimeError> {
        let inner = unsafe { self.ptr.as_ref() };
        // Use a CAS loop so a racing thread can NEVER observe a wrapped `strong == 0`
        // (unlike `fetch_add` followed by rollback).
        let mut cur = inner.strong.load(Ordering::Relaxed);
        loop {
            let next = cur.checked_add(1).ok_or(RuntimeError::RcOverflow)?;
            match inner.strong.compare_exchange_weak(
                cur,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(Self { ptr: self.ptr }),
                Err(actual) => cur = actual,
            }
        }
    }

    pub fn downgrade(&self) -> Result<SharedWeak<T>, RuntimeError> {
        let inner = unsafe { self.ptr.as_ref() };
        let mut cur = inner.weak.load(Ordering::Relaxed);
        loop {
            let next = cur.checked_add(1).ok_or(RuntimeError::RcOverflow)?;
            match inner.weak.compare_exchange_weak(
                cur,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(SharedWeak { ptr: self.ptr }),
                Err(actual) => cur = actual,
            }
        }
    }
}

impl<T> AsRef<T> for SharedArc<T> {
    fn as_ref(&self) -> &T {
        unsafe { &self.ptr.as_ref().value }
    }
}

impl<T> Drop for SharedArc<T> {
    fn drop(&mut self) {
        let inner = unsafe { self.ptr.as_ref() };
        if inner.strong.fetch_sub(1, Ordering::Release) == 1 {
            // Synchronize with all prior Release decrements before dropping `value`.
            fence(Ordering::Acquire);
            unsafe {
                std::mem::ManuallyDrop::drop(&mut (*self.ptr.as_ptr()).value);
            }
            if inner.weak.fetch_sub(1, Ordering::Release) == 1 {
                fence(Ordering::Acquire);
                unsafe { drop(Box::from_raw(self.ptr.as_ptr())) };
            }
        }
    }
}

impl<T> SharedWeak<T> {
    pub fn upgrade(&self) -> Option<SharedArc<T>> {
        let inner = unsafe { self.ptr.as_ref() };
        let mut cur = inner.strong.load(Ordering::Relaxed);
        loop {
            if cur == 0 || cur == usize::MAX {
                return None;
            }
            match inner.strong.compare_exchange_weak(
                cur,
                cur + 1,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Some(SharedArc { ptr: self.ptr }),
                Err(actual) => cur = actual,
            }
        }
    }
}

impl<T> Drop for SharedWeak<T> {
    fn drop(&mut self) {
        let inner = unsafe { self.ptr.as_ref() };
        if inner.weak.fetch_sub(1, Ordering::Release) == 1 {
            fence(Ordering::Acquire);
            unsafe { drop(Box::from_raw(self.ptr.as_ptr())) };
        }
    }
}
