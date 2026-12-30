//! Optimized collection prototypes for G5:
//! - `TypedVec<T>` (contiguous, geometric growth, reserve, bounds checks)
//! - `FixedArray<T, N>` (exact-length invariant, zero heap allocation)
//! - `SpecializedIntVec` (contiguous `i64`, checked sum, specialized sort)
//! - `FlatMap<K, V>` (open-addressing linear-probe + backward-shift delete,
//!   eliminating G4's `map_reindex` allocation per remove)
//! - `StrMap<V>` (zero-temp-key lookup via `&str`)

use crate::string::fnv1a_seeded;
use crate::RuntimeError;
use std::hash::{Hash, Hasher};

/// Contiguous dynamic vector with geometric growth and checked bounds.
pub struct TypedVec<T> {
    inner: Vec<T>,
    max_elems: usize,
    alloc_events: u64,
}

impl<T> TypedVec<T> {
    pub fn new(max_elems: usize) -> Self {
        Self {
            inner: Vec::new(),
            max_elems,
            alloc_events: 0,
        }
    }

    pub fn with_capacity(cap: usize, max_elems: usize) -> Result<Self, RuntimeError> {
        if cap > max_elems {
            return Err(RuntimeError::InvalidLength {
                len: cap,
                limit: max_elems,
            });
        }
        Ok(Self {
            inner: Vec::with_capacity(cap),
            max_elems,
            alloc_events: u64::from(cap > 0),
        })
    }

    pub fn reserve_exact(&mut self, additional: usize) -> Result<(), RuntimeError> {
        let next = self
            .inner
            .len()
            .checked_add(additional)
            .ok_or(RuntimeError::SizeOverflow)?;
        if next > self.max_elems {
            return Err(RuntimeError::InvalidLength {
                len: next,
                limit: self.max_elems,
            });
        }
        let prev_cap = self.inner.capacity();
        self.inner.reserve_exact(additional);
        if self.inner.capacity() != prev_cap {
            self.alloc_events += 1;
        }
        Ok(())
    }

    pub fn push(&mut self, val: T) -> Result<(), RuntimeError> {
        if self.inner.len() >= self.max_elems {
            return Err(RuntimeError::InvalidLength {
                len: self.inner.len().saturating_add(1),
                limit: self.max_elems,
            });
        }
        let prev_cap = self.inner.capacity();
        self.inner.push(val);
        if self.inner.capacity() != prev_cap {
            self.alloc_events += 1;
        }
        Ok(())
    }

    pub fn get(&self, idx: usize) -> Result<&T, RuntimeError> {
        self.inner.get(idx).ok_or(RuntimeError::OutOfBounds {
            index: idx,
            len: self.inner.len(),
        })
    }

    pub fn get_mut(&mut self, idx: usize) -> Result<&mut T, RuntimeError> {
        let len = self.inner.len();
        self.inner
            .get_mut(idx)
            .ok_or(RuntimeError::OutOfBounds { index: idx, len })
    }

    pub fn len(&self) -> usize {
        self.inner.len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    pub fn clear(&mut self) {
        self.inner.clear();
    }

    pub fn alloc_events(&self) -> u64 {
        self.alloc_events
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.inner.iter()
    }
}

/// Exact-length stack-backed fixed array (enforces `B2`-style length invariant statically).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixedArray<T, const N: usize> {
    data: [T; N],
}

impl<T, const N: usize> FixedArray<T, N> {
    pub fn new(data: [T; N]) -> Self {
        Self { data }
    }

    pub const fn len(&self) -> usize {
        N
    }

    pub const fn is_empty(&self) -> bool {
        N == 0
    }

    pub fn get(&self, idx: usize) -> Result<&T, RuntimeError> {
        self.data.get(idx).ok_or(RuntimeError::OutOfBounds {
            index: idx,
            len: N,
        })
    }

    pub fn set(&mut self, idx: usize, val: T) -> Result<(), RuntimeError> {
        let slot = self.data.get_mut(idx).ok_or(RuntimeError::OutOfBounds {
            index: idx,
            len: N,
        })?;
        *slot = val;
        Ok(())
    }

    pub fn as_slice(&self) -> &[T] {
        &self.data
    }
}

/// Specialized contiguous `i64` vector (cache-friendly, no boxing per element).
#[derive(Clone, Debug, Default)]
pub struct SpecializedIntVec {
    data: Vec<i64>,
}

impl SpecializedIntVec {
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            data: Vec::with_capacity(cap),
        }
    }

    pub fn push(&mut self, v: i64) {
        self.data.push(v);
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn sort(&mut self) {
        self.data.sort_unstable();
    }

    /// Allocation-free checked sum (preserves Omnix checked-overflow semantics).
    pub fn checked_sum(&self) -> Result<i64, RuntimeError> {
        let mut acc = 0i64;
        for &v in &self.data {
            acc = acc.checked_add(v).ok_or(RuntimeError::SizeOverflow)?;
        }
        Ok(acc)
    }

    pub fn as_slice(&self) -> &[i64] {
        &self.data
    }
}

/// Open-addressing hash map with linear probing and backward-shift deletion.
/// Unlike G4's `map_reindex`, `remove` never allocates a replacement slot table.
pub struct FlatMap<K, V> {
    slots: Vec<Option<(u64, K, V)>>,
    len: usize,
    seed: u64,
    alloc_events: u64,
}

impl<K: Eq + Hash, V> FlatMap<K, V> {
    pub fn with_capacity(cap: usize, seed: u64) -> Self {
        let slot_cap = cap.max(8).next_power_of_two();
        let mut slots = Vec::with_capacity(slot_cap);
        slots.resize_with(slot_cap, || None);
        Self {
            slots,
            len: 0,
            seed,
            alloc_events: 1,
        }
    }

    fn hash_key(&self, k: &K) -> u64 {
        let mut s = std::collections::hash_map::DefaultHasher::new();
        self.seed.hash(&mut s);
        k.hash(&mut s);
        s.finish()
    }

    fn maybe_grow(&mut self) {
        // Load factor <= 0.70
        if (self.len + 1) * 10 <= self.slots.len() * 7 {
            return;
        }
        let new_cap = self.slots.len() * 2;
        let old = std::mem::replace(&mut self.slots, {
            let mut v = Vec::with_capacity(new_cap);
            v.resize_with(new_cap, || None);
            v
        });
        self.alloc_events += 1;
        let mask = new_cap - 1;
        for entry in old.into_iter().flatten() {
            let mut idx = (entry.0 as usize) & mask;
            while self.slots[idx].is_some() {
                idx = (idx + 1) & mask;
            }
            self.slots[idx] = Some(entry);
        }
    }

    pub fn insert(&mut self, key: K, val: V) -> Option<V> {
        self.maybe_grow();
        let h = self.hash_key(&key);
        let mask = self.slots.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            match &mut self.slots[idx] {
                Some((eh, ek, ev)) if *eh == h && *ek == key => {
                    return Some(std::mem::replace(ev, val));
                }
                Some(_) => idx = (idx + 1) & mask,
                None => {
                    self.slots[idx] = Some((h, key, val));
                    self.len += 1;
                    return None;
                }
            }
        }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        let h = self.hash_key(key);
        let mask = self.slots.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            match &self.slots[idx] {
                Some((eh, ek, ev)) if *eh == h && *ek == *key => return Some(ev),
                Some(_) => idx = (idx + 1) & mask,
                None => return None,
            }
        }
    }

    /// Backward-shift deletion: zero allocations on remove!
    pub fn remove(&mut self, key: &K) -> Option<V> {
        let h = self.hash_key(key);
        let mask = self.slots.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            match &self.slots[idx] {
                Some((eh, ek, _)) if *eh == h && *ek == *key => break,
                Some(_) => idx = (idx + 1) & mask,
                None => return None,
            }
        }
        let removed = self.slots[idx].take().map(|(_, _, v)| v);
        self.len -= 1;

        let mut empty = idx;
        let mut scan = (idx + 1) & mask;
        while let Some((eh, _, _)) = &self.slots[scan] {
            let home = (*eh as usize) & mask;
            let dist_scan = scan.wrapping_sub(home) & mask;
            let dist_empty = empty.wrapping_sub(home) & mask;
            if dist_empty < dist_scan {
                self.slots[empty] = self.slots[scan].take();
                empty = scan;
            }
            scan = (scan + 1) & mask;
        }
        removed
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn alloc_events(&self) -> u64 {
        self.alloc_events
    }
}

/// String-key map supporting zero-allocation heterogeneous `&str` lookup.
pub struct StrMap<V> {
    slots: Vec<Option<(u64, Box<str>, V)>>,
    len: usize,
    seed: u64,
    alloc_events: u64,
}

impl<V> StrMap<V> {
    pub fn with_capacity(cap: usize, seed: u64) -> Self {
        let slot_cap = cap.max(8).next_power_of_two();
        let mut slots = Vec::with_capacity(slot_cap);
        slots.resize_with(slot_cap, || None);
        Self {
            slots,
            len: 0,
            seed,
            alloc_events: 1,
        }
    }

    pub fn get(&self, key: &str) -> Option<&V> {
        let h = fnv1a_seeded(key.as_bytes(), self.seed);
        let mask = self.slots.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            match &self.slots[idx] {
                Some((eh, ek, ev)) if *eh == h && ek.as_ref() == key => return Some(ev),
                Some(_) => idx = (idx + 1) & mask,
                None => return None,
            }
        }
    }

    pub fn insert(&mut self, key: &str, val: V) -> Option<V> {
        if (self.len + 1) * 10 > self.slots.len() * 7 {
            let new_cap = self.slots.len() * 2;
            let old = std::mem::replace(&mut self.slots, {
                let mut v = Vec::with_capacity(new_cap);
                v.resize_with(new_cap, || None);
                v
            });
            self.alloc_events += 1;
            let mask = new_cap - 1;
            for entry in old.into_iter().flatten() {
                let mut idx = (entry.0 as usize) & mask;
                while self.slots[idx].is_some() {
                    idx = (idx + 1) & mask;
                }
                self.slots[idx] = Some(entry);
            }
        }
        let h = fnv1a_seeded(key.as_bytes(), self.seed);
        let mask = self.slots.len() - 1;
        let mut idx = (h as usize) & mask;
        loop {
            match &mut self.slots[idx] {
                Some((eh, ek, ev)) if *eh == h && ek.as_ref() == key => {
                    return Some(std::mem::replace(ev, val));
                }
                Some(_) => idx = (idx + 1) & mask,
                None => {
                    self.slots[idx] = Some((h, key.into(), val));
                    self.len += 1;
                    self.alloc_events += 1;
                    return None;
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn alloc_events(&self) -> u64 {
        self.alloc_events
    }
}
