//! Lexical Region (Arena) Allocator Prototype.
//!
//! Complexity & Lifetime Guarantees (corrected):
//! - Plain-data bump allocation: O(1) amortized (chunk growth allocates a new slab).
//! - Plain-data bulk `reset()` (`drops.is_empty()`): O(chunks), i.e., O(1) for a single chunk.
//! - Destructor-aware `reset()` / `Drop`: **O(chunks + k)** where `k = drops.len()`;
//!   each initialized resource-owning object executes its destructor individually in LIFO order.
//! - Chunk deallocation (`Drop`): O(chunks).
//! - Reference safety: `reset(&mut self)` requires exclusive access, so Rust's borrow checker
//!   prevents resetting a region while any `&mut T` / `&mut [T]` returned by it remains live.

use crate::{align_up, checked_array_bytes, RuntimeError};
use std::alloc::{alloc, dealloc, Layout};
use std::ptr::{self, NonNull};

const DEFAULT_CHUNK_BYTES: usize = 64 * 1024;

struct Chunk {
    ptr: NonNull<u8>,
    layout: Layout,
    cap: usize,
    offset: usize,
}

struct DropEntry {
    ptr: *mut u8,
    drop_fn: unsafe fn(*mut u8),
}

/// Bounded lexical arena supporting alignment, chunk growth, plain-data bump
/// allocation, and optional LIFO destructor registration.
pub struct Region {
    chunks: Vec<Chunk>,
    drops: Vec<DropEntry>,
    default_chunk_bytes: usize,
    allocated_bytes: usize,
    chunk_bytes_total: usize,
    max_bytes: usize,
    alloc_count: u64,
}

impl Region {
    pub fn new(max_bytes: usize) -> Self {
        Self::with_chunk_size(DEFAULT_CHUNK_BYTES, max_bytes)
    }

    pub fn with_chunk_size(default_chunk_bytes: usize, max_bytes: usize) -> Self {
        Self {
            chunks: Vec::new(),
            drops: Vec::new(),
            default_chunk_bytes: default_chunk_bytes.max(64),
            allocated_bytes: 0,
            chunk_bytes_total: 0,
            max_bytes,
            alloc_count: 0,
        }
    }

    pub fn allocated_bytes(&self) -> usize {
        self.allocated_bytes
    }

    pub fn chunk_bytes_total(&self) -> usize {
        self.chunk_bytes_total
    }

    pub fn alloc_count(&self) -> u64 {
        self.alloc_count
    }

    pub fn drop_entries_len(&self) -> usize {
        self.drops.len()
    }

    /// Low-level aligned bump allocation inside the region.
    pub fn alloc_bytes(&mut self, size: usize, align: usize) -> Result<NonNull<u8>, RuntimeError> {
        if align == 0 || !align.is_power_of_two() {
            return Err(RuntimeError::InvalidAlignment(align));
        }
        if size == 0 {
            return Ok(NonNull::dangling());
        }
        // Check region budget against requested bytes.
        let next_total = self
            .allocated_bytes
            .checked_add(size)
            .ok_or(RuntimeError::SizeOverflow)?;
        if next_total > self.max_bytes {
            return Err(RuntimeError::BudgetExceeded {
                requested: size,
                live: self.allocated_bytes,
                limit: self.max_bytes,
            });
        }

        if let Some(chunk) = self.chunks.last_mut() {
            let base = chunk.ptr.as_ptr() as usize;
            let cur = base
                .checked_add(chunk.offset)
                .ok_or(RuntimeError::SizeOverflow)?;
            let aligned = align_up(cur, align)?;
            let pad = aligned - cur;
            let needed = pad.checked_add(size).ok_or(RuntimeError::SizeOverflow)?;
            if chunk
                .offset
                .checked_add(needed)
                .is_some_and(|o| o <= chunk.cap)
            {
                let ptr = unsafe { chunk.ptr.as_ptr().add(chunk.offset + pad) };
                chunk.offset += needed;
                self.allocated_bytes = next_total;
                self.alloc_count += 1;
                return Ok(unsafe { NonNull::new_unchecked(ptr) });
            }
        }

        // Allocate a new chunk large enough for `size` with requested `align`.
        let chunk_cap = size
            .max(self.default_chunk_bytes)
            .checked_add(align - 1)
            .ok_or(RuntimeError::SizeOverflow)?;
        let chunk_align = align.max(16);
        let layout = Layout::from_size_align(chunk_cap, chunk_align)
            .map_err(|_| RuntimeError::SizeOverflow)?;
        let raw = unsafe { alloc(layout) };
        let ptr = NonNull::new(raw).ok_or(RuntimeError::AllocFailed)?;

        self.chunk_bytes_total = self
            .chunk_bytes_total
            .checked_add(chunk_cap)
            .ok_or(RuntimeError::SizeOverflow)?;
        self.chunks.push(Chunk {
            ptr,
            layout,
            cap: chunk_cap,
            offset: size,
        });
        self.allocated_bytes = next_total;
        self.alloc_count += 1;
        Ok(ptr)
    }

    /// Plain-data allocation (zero destructor overhead).
    pub fn alloc_plain<T: Copy>(&mut self, value: T) -> Result<&mut T, RuntimeError> {
        let p = self.alloc_bytes(std::mem::size_of::<T>(), std::mem::align_of::<T>())?;
        let tp = p.as_ptr() as *mut T;
        unsafe {
            ptr::write(tp, value);
            Ok(&mut *tp)
        }
    }

    /// Plain-data slice allocation (zero destructor overhead).
    pub fn alloc_plain_slice<T: Copy>(&mut self, src: &[T]) -> Result<&mut [T], RuntimeError> {
        let bytes = checked_array_bytes(src.len(), std::mem::size_of::<T>())?;
        let p = self.alloc_bytes(bytes, std::mem::align_of::<T>())?;
        let tp = p.as_ptr() as *mut T;
        unsafe {
            if !src.is_empty() {
                ptr::copy_nonoverlapping(src.as_ptr(), tp, src.len());
            }
            Ok(std::slice::from_raw_parts_mut(tp, src.len()))
        }
    }

    /// Resource-bearing allocation with LIFO destructor registration.
    ///
    /// Reserves drop-log capacity BEFORE moving `value` into the slab so an
    /// OOM in `self.drops` cannot leak `value`'s destructor.
    pub fn alloc_with_drop<T>(&mut self, value: T) -> Result<&mut T, RuntimeError> {
        unsafe fn drop_thunk<T>(p: *mut u8) {
            ptr::drop_in_place(p as *mut T);
        }
        let needs_drop = std::mem::needs_drop::<T>();
        if needs_drop {
            // Reserve before allocating/writing so failure cannot lose `value`.
            self.drops.reserve(1);
        }
        let p = self.alloc_bytes(std::mem::size_of::<T>(), std::mem::align_of::<T>())?;
        let tp = p.as_ptr() as *mut T;
        unsafe { ptr::write(tp, value) };
        if needs_drop {
            self.drops.push(DropEntry {
                ptr: p.as_ptr(),
                drop_fn: drop_thunk::<T>,
            });
        }
        Ok(unsafe { &mut *tp })
    }

    /// Runs registered destructors in LIFO order (O(k) for k resource objects)
    /// and resets chunk offsets (O(chunks)) for reuse across request/parse iterations.
    pub fn reset(&mut self) {
        while let Some(entry) = self.drops.pop() {
            unsafe { (entry.drop_fn)(entry.ptr) };
        }
        for c in &mut self.chunks {
            c.offset = 0;
        }
        self.allocated_bytes = 0;
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // 1. Run registered destructors in strict reverse (LIFO) order BEFORE freeing chunks.
        while let Some(entry) = self.drops.pop() {
            unsafe { (entry.drop_fn)(entry.ptr) };
        }
        // 2. Bulk-free all chunks.
        for c in self.chunks.drain(..) {
            unsafe { dealloc(c.ptr.as_ptr(), c.layout) };
        }
        self.chunk_bytes_total = 0;
        self.allocated_bytes = 0;
    }
}
