//! FxHash-style hasher for the font measurer's memo tables.
//!
//! Split out of `text.rs` (file-size cap, AGENTS.md §4): the measurer
//! caches keyed by short word/family strings pay a SipHash per lookup on
//! the IFC hot path, so they use this rotate-xor-multiply hasher over
//! 8-byte chunks instead. Bucket placement only affects lookup speed —
//! key equality still verifies every hit.

use std::hash::{BuildHasherDefault, Hasher};

/// Rotate-xor-multiply hasher (FxHash, as used by rustc): each word is
/// folded in with `hash = (hash.rotate_left(5) ^ word) * K`.
#[derive(Default)]
pub(super) struct FxHasher {
    hash: u64,
}

impl FxHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.hash = (self.hash.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, remainder) = bytes.as_chunks::<8>();
        for chunk in chunks {
            self.add(u64::from_le_bytes(*chunk));
        }
        if !remainder.is_empty() {
            let mut tail = [0u8; 8];
            tail[..remainder.len()].copy_from_slice(remainder);
            self.add(u64::from_le_bytes(tail));
        }
    }

    #[inline]
    fn write_u8(&mut self, n: u8) {
        self.add(u64::from(n));
    }

    #[inline]
    fn write_u32(&mut self, n: u32) {
        self.add(u64::from(n));
    }

    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }

    #[inline]
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }
}

/// `BuildHasher` for the measurer cache tables.
pub(super) type FxBuildHasher = BuildHasherDefault<FxHasher>;
