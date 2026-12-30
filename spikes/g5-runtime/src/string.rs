//! String representation prototypes for G5 ABI evaluation.
//!
//! IMPORTANT: `Sso16`, `Sso24`, and `Sso32` below are **safe Rust tagged-enum
//! prototypes**, NOT frozen packed C-ABI layouts. On 64-bit targets, enum
//! discriminant + alignment padding makes `std::mem::size_of` larger than the
//! type name (measured explicitly in `runtime_tests.rs`). A future packed C-ABI
//! layout must be prototyped with niche-tagged pointers/unions and verified
//! with compile-time size assertions before freezing ABI v3.
//!
//! Prototypes included:
//! - `G4HeapString` (header accounting: 32 B GC header + 8 B length + payload)
//! - `Sso16` (inline capacity: 15 UTF-8 bytes)
//! - `Sso24` (inline capacity: 23 UTF-8 bytes — Blood-style capacity target)
//! - `Sso32` (inline capacity: 23 UTF-8 bytes + cached 64-bit hash)
//! - `StrView<'a>` (borrowed UTF-8 slice)
//! - `StrBuilder` (geometric growth + destination-in-place construction)

use crate::RuntimeError;
use std::str;

pub const G4_GC_HEADER_BYTES: usize = 32;
pub const G4_STR_LEN_HEADER_BYTES: usize = 8;

/// Borrowed immutable UTF-8 view (`view str`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StrView<'a> {
    bytes: &'a [u8],
}

impl<'a> StrView<'a> {
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &'a str) -> Self {
        Self { bytes: s.as_bytes() }
    }

    pub fn from_utf8(bytes: &'a [u8]) -> Result<Self, RuntimeError> {
        let _ = str::from_utf8(bytes).map_err(|_| RuntimeError::InvalidUtf8)?;
        Ok(Self { bytes })
    }

    pub fn as_str(&self) -> &'a str {
        // SAFETY: validated on construction.
        unsafe { str::from_utf8_unchecked(self.bytes) }
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Checked UTF-8 byte-range slice.
    pub fn slice(&self, start: usize, end: usize) -> Result<StrView<'a>, RuntimeError> {
        if start > end || end > self.bytes.len() {
            return Err(RuntimeError::OutOfBounds {
                index: end,
                len: self.bytes.len(),
            });
        }
        let s = self.as_str();
        if !s.is_char_boundary(start) || !s.is_char_boundary(end) {
            return Err(RuntimeError::InvalidUtf8);
        }
        Ok(Self {
            bytes: &self.bytes[start..end],
        })
    }
}

/// Accounting model for G4 heap-backed immutable strings (32B GC header + 8B len).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct G4HeapString {
    data: Box<[u8]>,
}

impl G4HeapString {
    pub fn try_new(s: &str, max_len: usize) -> Result<Self, RuntimeError> {
        if s.len() > max_len {
            return Err(RuntimeError::InvalidLength {
                len: s.len(),
                limit: max_len,
            });
        }
        Ok(Self {
            data: s.as_bytes().to_vec().into_boxed_slice(),
        })
    }

    pub fn footprint_bytes(&self) -> usize {
        G4_GC_HEADER_BYTES + G4_STR_LEN_HEADER_BYTES + self.data.len()
    }

    pub fn as_str(&self) -> &str {
        // SAFETY: constructed from valid UTF-8 `&str`.
        unsafe { str::from_utf8_unchecked(&self.data) }
    }

    pub fn concat(&self, other: &Self, max_len: usize) -> Result<Self, RuntimeError> {
        let total = self
            .data
            .len()
            .checked_add(other.data.len())
            .ok_or(RuntimeError::SizeOverflow)?;
        if total > max_len {
            return Err(RuntimeError::InvalidLength {
                len: total,
                limit: max_len,
            });
        }
        let mut buf = Vec::with_capacity(total);
        buf.extend_from_slice(&self.data);
        buf.extend_from_slice(&other.data);
        Ok(Self {
            data: buf.into_boxed_slice(),
        })
    }
}

/// 16-byte SSO candidate: max 15 inline UTF-8 bytes.
#[derive(Clone, Debug)]
pub struct Sso16 {
    repr: Sso16Repr,
}

#[derive(Clone, Debug)]
enum Sso16Repr {
    Inline { len: u8, buf: [u8; 15] },
    Heap(Box<[u8]>),
}

impl Sso16 {
    pub fn try_new(s: &str, max_len: usize) -> Result<Self, RuntimeError> {
        if s.len() > max_len {
            return Err(RuntimeError::InvalidLength {
                len: s.len(),
                limit: max_len,
            });
        }
        if s.len() <= 15 {
            let mut buf = [0u8; 15];
            buf[..s.len()].copy_from_slice(s.as_bytes());
            Ok(Self {
                repr: Sso16Repr::Inline {
                    len: s.len() as u8,
                    buf,
                },
            })
        } else {
            Ok(Self {
                repr: Sso16Repr::Heap(s.as_bytes().to_vec().into_boxed_slice()),
            })
        }
    }

    pub fn is_inline(&self) -> bool {
        matches!(self.repr, Sso16Repr::Inline { .. })
    }

    pub fn as_str(&self) -> &str {
        let bytes = match &self.repr {
            Sso16Repr::Inline { len, buf } => &buf[..*len as usize],
            Sso16Repr::Heap(b) => b,
        };
        unsafe { str::from_utf8_unchecked(bytes) }
    }

    pub fn concat(&self, other: &Self, max_len: usize) -> Result<Self, RuntimeError> {
        let a = self.as_str().as_bytes();
        let b = other.as_str().as_bytes();
        let total = a.len().checked_add(b.len()).ok_or(RuntimeError::SizeOverflow)?;
        if total > max_len {
            return Err(RuntimeError::InvalidLength {
                len: total,
                limit: max_len,
            });
        }
        if total <= 15 {
            let mut buf = [0u8; 15];
            buf[..a.len()].copy_from_slice(a);
            buf[a.len()..total].copy_from_slice(b);
            Ok(Self {
                repr: Sso16Repr::Inline {
                    len: total as u8,
                    buf,
                },
            })
        } else {
            let mut out = Vec::with_capacity(total);
            out.extend_from_slice(a);
            out.extend_from_slice(b);
            Ok(Self {
                repr: Sso16Repr::Heap(out.into_boxed_slice()),
            })
        }
    }
}

/// 24-byte SSO candidate: max 23 inline UTF-8 bytes (matches Blood `str` capacity).
#[derive(Clone, Debug)]
pub enum Sso24 {
    Inline { len: u8, buf: [u8; 23] },
    Heap(Box<[u8]>),
}

impl Sso24 {
    pub const MAX_INLINE: usize = 23;

    pub fn try_new(s: &str, max_len: usize) -> Result<Self, RuntimeError> {
        if s.len() > max_len {
            return Err(RuntimeError::InvalidLength {
                len: s.len(),
                limit: max_len,
            });
        }
        if s.len() <= Self::MAX_INLINE {
            let mut buf = [0u8; Self::MAX_INLINE];
            buf[..s.len()].copy_from_slice(s.as_bytes());
            Ok(Self::Inline {
                len: s.len() as u8,
                buf,
            })
        } else {
            Ok(Self::Heap(s.as_bytes().to_vec().into_boxed_slice()))
        }
    }

    pub fn is_inline(&self) -> bool {
        matches!(self, Self::Inline { .. })
    }

    pub fn as_str(&self) -> &str {
        let bytes = match self {
            Self::Inline { len, buf } => &buf[..*len as usize],
            Self::Heap(b) => b,
        };
        unsafe { str::from_utf8_unchecked(bytes) }
    }

    pub fn len(&self) -> usize {
        self.as_str().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn concat(&self, other: &Self, max_len: usize) -> Result<Self, RuntimeError> {
        let a = self.as_str().as_bytes();
        let b = other.as_str().as_bytes();
        let total = a.len().checked_add(b.len()).ok_or(RuntimeError::SizeOverflow)?;
        if total > max_len {
            return Err(RuntimeError::InvalidLength {
                len: total,
                limit: max_len,
            });
        }
        if total <= Self::MAX_INLINE {
            let mut buf = [0u8; Self::MAX_INLINE];
            buf[..a.len()].copy_from_slice(a);
            buf[a.len()..total].copy_from_slice(b);
            Ok(Self::Inline {
                len: total as u8,
                buf,
            })
        } else {
            let mut out = Vec::with_capacity(total);
            out.extend_from_slice(a);
            out.extend_from_slice(b);
            Ok(Self::Heap(out.into_boxed_slice()))
        }
    }
}

/// 32-byte SSO candidate: 23-byte inline storage + cached 64-bit hash for map lookups.
#[derive(Clone, Debug)]
pub struct Sso32 {
    hash: u64,
    inner: Sso24,
}

impl Sso32 {
    pub fn try_new(s: &str, max_len: usize, seed: u64) -> Result<Self, RuntimeError> {
        let inner = Sso24::try_new(s, max_len)?;
        Ok(Self {
            hash: fnv1a_seeded(s.as_bytes(), seed),
            inner,
        })
    }

    pub fn cached_hash(&self) -> u64 {
        self.hash
    }

    pub fn as_str(&self) -> &str {
        self.inner.as_str()
    }
}

/// Seeded FNV-1a helper (research prototype; production must use CSPRNG seed per A8).
pub fn fnv1a_seeded(bytes: &[u8], seed: u64) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ seed;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Growable UTF-8 string builder supporting destination-in-place construction
/// and overlap-safe self-appends.
pub struct StrBuilder {
    buf: Vec<u8>,
    max_len: usize,
}

impl StrBuilder {
    pub fn with_capacity(cap: usize, max_len: usize) -> Result<Self, RuntimeError> {
        if cap > max_len {
            return Err(RuntimeError::InvalidLength {
                len: cap,
                limit: max_len,
            });
        }
        Ok(Self {
            buf: Vec::with_capacity(cap),
            max_len,
        })
    }

    pub fn push_str(&mut self, s: &str) -> Result<(), RuntimeError> {
        let next = self
            .buf
            .len()
            .checked_add(s.len())
            .ok_or(RuntimeError::SizeOverflow)?;
        if next > self.max_len {
            return Err(RuntimeError::InvalidLength {
                len: next,
                limit: self.max_len,
            });
        }
        self.buf.extend_from_slice(s.as_bytes());
        Ok(())
    }

    /// Overlap-safe append of a subslice of the builder's own contents.
    pub fn push_self_slice(&mut self, start: usize, end: usize) -> Result<(), RuntimeError> {
        if start > end || end > self.buf.len() {
            return Err(RuntimeError::OutOfBounds {
                index: end,
                len: self.buf.len(),
            });
        }
        let s = self.as_str();
        if !s.is_char_boundary(start) || !s.is_char_boundary(end) {
            return Err(RuntimeError::InvalidUtf8);
        }
        let extra = end - start;
        let next = self
            .buf
            .len()
            .checked_add(extra)
            .ok_or(RuntimeError::SizeOverflow)?;
        if next > self.max_len {
            return Err(RuntimeError::InvalidLength {
                len: next,
                limit: self.max_len,
            });
        }
        self.buf.reserve(extra);
        // Copy via indices without aliasing `&mut` and `&`.
        for i in start..end {
            let b = self.buf[i];
            self.buf.push(b);
        }
        Ok(())
    }

    /// Destination-in-place construction directly into `Sso24` (avoids intermediate String copy).
    pub fn finish_sso24(self) -> Result<Sso24, RuntimeError> {
        if self.buf.len() <= Sso24::MAX_INLINE {
            let mut inline = [0u8; Sso24::MAX_INLINE];
            inline[..self.buf.len()].copy_from_slice(&self.buf);
            Ok(Sso24::Inline {
                len: self.buf.len() as u8,
                buf: inline,
            })
        } else {
            Ok(Sso24::Heap(self.buf.into_boxed_slice()))
        }
    }

    pub fn as_str(&self) -> &str {
        unsafe { str::from_utf8_unchecked(&self.buf) }
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }
}
