//! Process-wide glyph-mask cache with a byte budget and LRU-idle eviction.
//!
//! Before this cache every paint pass owned its glyph masks and cleared the
//! whole map on overflow (issue #656), so a text-heavy page and every
//! consecutive animation frame re-rasterized the same outlines. The masks are
//! now shared by the process: a pass rasterizes a `(face, glyph, size, subpixel
//! bucket)` tuple only the first time it is seen, the cache is bounded by bytes
//! instead of entries, and it evicts the least-recently-used mask when the budget is
//! exceeded. Masks that stay idle for many paint passes are dropped even when
//! the cache is under budget, so a page that stops using a face releases it.
//!
//! Subpixel positioning multiplies the keys of one glyph (up to one per
//! quarter-pixel bucket in use), but the byte budget stays authoritative: the
//! bucket entries are evicted LRU exactly like any other mask once their
//! coverage bytes would exceed it.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use megi_fonts::Font;

use super::GlyphMaskEntry;

/// Byte budget of the process-wide glyph-mask cache.
///
/// A mask costs its coverage buffer (`width * height` bytes) plus a small
/// per-entry overhead. 16 MiB holds tens of thousands of ordinary text masks
/// (or a handful of very large display glyphs) while staying well below the
/// 64 MiB transient offscreen budget one paint pass may use.
pub(crate) const MASK_CACHE_BUDGET_BYTES: usize = 16 * 1024 * 1024;

/// Bytes charged per entry on top of its coverage buffer: the `Arc` handle, the
/// key and the hash-map/`BTreeMap` nodes.
pub(crate) const MASK_ENTRY_OVERHEAD_BYTES: usize = 128;

/// Paint passes a mask may stay unused before it is dropped even when the
/// cache is under budget (5 s at 60 fps, one pass per frame).
pub(crate) const MASK_CACHE_IDLE_PASSES: u64 = 300;

/// Distinct faces the cache interns for the process lifetime.
///
/// The interner owns a [`Font`] handle per face so a cached mask can never
/// outlive the face it was rasterized from; the cap bounds that retention.
pub(crate) const MAX_INTERNED_FACES: usize = 64;

/// Horizontal subpixel buckets per pixel: glyph masks are positioned at
/// quarter-pixel resolution (Skia's default is 4).
pub(crate) const SUBPIXEL_X_BUCKETS: u8 = 4;

/// Splits a glyph origin into the whole pixel it belongs to and the nearest
/// subpixel bucket ([`SUBPIXEL_X_BUCKETS`] per pixel, i.e. a quarter pixel).
///
/// Sampling is nearest-bucket: the origin's fraction is rounded to the closest
/// multiple of `1 / SUBPIXEL_X_BUCKETS`, so the placement error is at most
/// `1 / (2 * SUBPIXEL_X_BUCKETS)` of a pixel. A fraction that rounds up to the
/// next whole pixel carries into the returned pixel, so the bucket is always
/// `< SUBPIXEL_X_BUCKETS`.
pub(crate) fn subpixel_origin(origin_x: f32) -> (i32, u8) {
    let floor = origin_x.floor();
    let mut base = floor as i32;
    let fraction = origin_x - floor;
    let mut bucket = (fraction * f32::from(SUBPIXEL_X_BUCKETS) + 0.5).floor() as u8;
    if bucket == SUBPIXEL_X_BUCKETS {
        bucket = 0;
        base = base.saturating_add(1);
    }
    (base, bucket)
}

/// Stable identity of a rasterized mask: interned face, glyph, size bits and
/// horizontal subpixel bucket.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct MaskKey {
    pub(crate) face: u32,
    pub(crate) glyph_id: u16,
    pub(crate) size_bits: u32,
    /// Horizontal subpixel bucket of the glyph origin ([`subpixel_origin`]);
    /// `0` is the unshifted integer fast path.
    pub(crate) x_bucket: u8,
}

/// Interner key for a [`Font`].
///
/// [`Font`] equality is metadata plus the `Arc` identity of the font bytes, but
/// the bytes are private, so the hash uses the metadata alone (equal fonts
/// always hash equal) while the map's `Eq` keeps two distinct files with equal
/// metadata in separate slots. The key owns a `Font` clone, which keeps the
/// bytes alive for as long as the identity is interned.
struct FontIdentity(Font);

impl PartialEq for FontIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Eq for FontIdentity {}

impl Hash for FontIdentity {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.info().hash(state);
    }
}

struct MaskEntry {
    mask: Arc<GlyphMaskEntry>,
    bytes: usize,
    /// Monotonic use counter; [`MaskCache::by_use`] keeps this in LRU order.
    last_used: u64,
    /// Paint pass that last used the mask, for idle expiry.
    last_pass: u64,
}

/// Byte-budgeted LRU cache of rasterized glyph masks shared by every paint pass.
pub(crate) struct MaskCache {
    /// Interned faces, indexed by [`MaskKey::face`]. Owned so identities never
    /// go stale while a mask that refers to them is cached.
    faces: Vec<Font>,
    face_ids: HashMap<FontIdentity, u32>,
    entries: HashMap<MaskKey, MaskEntry>,
    /// LRU index: use tick → key, oldest first.
    by_use: BTreeMap<u64, MaskKey>,
    bytes: usize,
    budget: usize,
    tick: u64,
    pass: u64,
}

impl MaskCache {
    /// Creates an empty cache with an explicit byte budget.
    pub(crate) fn new(budget: usize) -> Self {
        Self {
            faces: Vec::new(),
            face_ids: HashMap::new(),
            entries: HashMap::new(),
            by_use: BTreeMap::new(),
            bytes: 0,
            budget,
            tick: 0,
            pass: 0,
        }
    }

    /// Creates an empty cache with the documented process budget.
    pub(crate) fn with_default_budget() -> Self {
        Self::new(MASK_CACHE_BUDGET_BYTES)
    }

    /// Returns the process-stable id of `font`, interning it on first use.
    ///
    /// Returns `None` once [`MAX_INTERNED_FACES`] faces are interned: such a
    /// face is still rasterized, it just does not join the shared cache.
    pub(crate) fn intern_face(&mut self, font: &Font) -> Option<u32> {
        let identity = FontIdentity(font.clone());
        if let Some(&id) = self.face_ids.get(&identity) {
            return Some(id);
        }
        if self.faces.len() >= MAX_INTERNED_FACES {
            return None;
        }
        let id = self.faces.len() as u32;
        self.faces.push(font.clone());
        self.face_ids.insert(identity, id);
        Some(id)
    }

    /// Starts a new paint pass and drops masks idle for more than
    /// [`MASK_CACHE_IDLE_PASSES`] passes.
    pub(crate) fn begin_pass(&mut self) {
        self.pass = self.pass.saturating_add(1);
        let pass = self.pass;
        let idle: Vec<MaskKey> = self
            .entries
            .iter()
            .filter(|(_, entry)| pass.saturating_sub(entry.last_pass) > MASK_CACHE_IDLE_PASSES)
            .map(|(key, _)| key.clone())
            .collect();
        for key in idle {
            self.remove(&key);
        }
    }

    /// Returns the cached mask for `key`, refreshing its LRU position.
    pub(crate) fn get(&mut self, key: &MaskKey) -> Option<Arc<GlyphMaskEntry>> {
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        let pass = self.pass;
        let entry = self.entries.get_mut(key)?;
        let previous = entry.last_used;
        entry.last_used = tick;
        entry.last_pass = pass;
        let mask = Arc::clone(&entry.mask);
        self.by_use.remove(&previous);
        self.by_use.insert(tick, key.clone());
        Some(mask)
    }

    /// Inserts a rasterized mask, evicting least-recently-used entries until the
    /// byte budget holds. A mask larger than the whole budget is not cached.
    pub(crate) fn insert(&mut self, key: MaskKey, mask: Arc<GlyphMaskEntry>) {
        let bytes = mask
            .mask
            .data
            .len()
            .saturating_add(MASK_ENTRY_OVERHEAD_BYTES);
        if bytes > self.budget {
            return;
        }
        self.remove(&key);
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        self.by_use.insert(tick, key.clone());
        self.entries.insert(
            key,
            MaskEntry {
                mask,
                bytes,
                last_used: tick,
                last_pass: self.pass,
            },
        );
        self.bytes = self.bytes.saturating_add(bytes);
        while self.bytes > self.budget {
            let Some((tick, key)) = self
                .by_use
                .first_key_value()
                .map(|(&tick, key)| (tick, key.clone()))
            else {
                break;
            };
            self.by_use.remove(&tick);
            if let Some(entry) = self.entries.remove(&key) {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
            }
        }
    }

    /// Total coverage + overhead bytes currently held.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    /// Number of cached masks.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    fn remove(&mut self, key: &MaskKey) {
        if let Some(entry) = self.entries.remove(key) {
            self.by_use.remove(&entry.last_used);
            self.bytes = self.bytes.saturating_sub(entry.bytes);
        }
    }
}

/// Returns the process-wide mask cache shared by every paint pass.
pub(crate) fn global_mask_cache() -> &'static Mutex<MaskCache> {
    static GLOBAL: OnceLock<Mutex<MaskCache>> = OnceLock::new();
    GLOBAL.get_or_init(|| Mutex::new(MaskCache::with_default_budget()))
}

/// Starts a paint pass on the process-wide mask cache (idle expiry).
pub(crate) fn begin_mask_cache_pass() {
    let cache = global_mask_cache();
    lock_mask_cache(cache).begin_pass();
}

/// Locks `cache`, recovering from a poisoned mutex: a panic in an unrelated
/// paint must not turn every later pass into a panic.
pub(crate) fn lock_mask_cache(cache: &Mutex<MaskCache>) -> MutexGuard<'_, MaskCache> {
    cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use megi_fonts::GlyphMask;

    fn entry(width: u32, height: u32) -> Arc<GlyphMaskEntry> {
        let mask = GlyphMask {
            width,
            height,
            data: vec![0xFF; (width * height) as usize],
            ..GlyphMask::default()
        };
        Arc::new(GlyphMaskEntry::new(mask))
    }

    fn key(face: u32) -> MaskKey {
        bucket_key(face, 0)
    }

    fn bucket_key(face: u32, x_bucket: u8) -> MaskKey {
        MaskKey {
            face,
            glyph_id: 1,
            size_bits: 16,
            x_bucket,
        }
    }

    #[test]
    fn subpixel_origins_quantize_to_the_nearest_quarter_pixel() {
        assert_eq!(subpixel_origin(10.0), (10, 0));
        assert_eq!(subpixel_origin(10.1), (10, 0));
        assert_eq!(subpixel_origin(10.2), (10, 1));
        assert_eq!(subpixel_origin(10.5), (10, 2));
        // 0.9 rounds up to the next whole pixel, where the bucket wraps to 0.
        assert_eq!(subpixel_origin(10.9), (11, 0));
        assert_eq!(subpixel_origin(-0.1), (0, 0));
    }

    #[test]
    fn fractional_advances_land_in_different_buckets_but_whole_pixels_do_not() {
        assert_ne!(subpixel_origin(10.0).1, subpixel_origin(10.25).1);
        assert_eq!(subpixel_origin(10.0).1, subpixel_origin(11.0).1);
    }

    #[test]
    fn masks_with_different_subpixel_buckets_are_distinct_entries() {
        let mut cache = MaskCache::new(MASK_CACHE_BUDGET_BYTES);
        cache.insert(bucket_key(1, 0), entry(10, 10));
        cache.insert(bucket_key(1, 1), entry(10, 10));
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&bucket_key(1, 0)).is_some());
        assert!(cache.get(&bucket_key(1, 1)).is_some());
    }

    #[test]
    fn bucket_entries_respect_the_byte_budget() {
        let budget = 2 * one_mask_budget();
        let mut cache = MaskCache::new(budget);
        for bucket in 0..SUBPIXEL_X_BUCKETS {
            for face in 0..64 {
                cache.insert(bucket_key(face, bucket), entry(10, 10));
                assert!(cache.bytes() <= budget, "bytes = {}", cache.bytes());
            }
        }
    }

    /// Budget that fits exactly one 10×10 mask.
    fn one_mask_budget() -> usize {
        MASK_ENTRY_OVERHEAD_BYTES + 100
    }

    #[test]
    fn lru_evicts_the_least_recently_used_mask() {
        let mut cache = MaskCache::new(one_mask_budget());
        cache.insert(key(1), entry(10, 10));
        cache.insert(key(2), entry(10, 10));
        assert_eq!(cache.len(), 1);
        assert!(cache.get(&key(1)).is_none(), "the oldest mask is evicted");
        assert!(cache.get(&key(2)).is_some());
        assert!(cache.bytes() <= cache.budget);
    }

    #[test]
    fn hits_refresh_the_lru_order() {
        let mut cache = MaskCache::new(2 * one_mask_budget());
        cache.insert(key(1), entry(10, 10));
        cache.insert(key(2), entry(10, 10));
        assert!(
            cache.get(&key(1)).is_some(),
            "face 1 becomes the most recent"
        );
        cache.insert(key(3), entry(10, 10));
        assert!(cache.get(&key(1)).is_some());
        assert!(cache.get(&key(2)).is_none(), "face 2 is now the oldest");
        assert!(cache.get(&key(3)).is_some());
    }

    #[test]
    fn masks_idle_across_paint_passes_expire() {
        let mut cache = MaskCache::new(MASK_CACHE_BUDGET_BYTES);
        cache.insert(key(1), entry(10, 10));
        for _ in 0..=MASK_CACHE_IDLE_PASSES {
            cache.begin_pass();
        }
        assert!(cache.get(&key(1)).is_none());
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.bytes(), 0);
    }

    #[test]
    fn masks_used_every_pass_survive_idle_expiry() {
        let mut cache = MaskCache::new(MASK_CACHE_BUDGET_BYTES);
        cache.insert(key(1), entry(10, 10));
        for _ in 0..(MASK_CACHE_IDLE_PASSES * 2) {
            cache.begin_pass();
            assert!(cache.get(&key(1)).is_some());
        }
    }

    #[test]
    fn a_mask_larger_than_the_budget_is_not_cached() {
        let mut cache = MaskCache::new(one_mask_budget());
        cache.insert(key(1), entry(10, 10));
        assert_eq!(cache.len(), 1);
        // 20×20 = 400 coverage bytes + overhead > one-mask budget.
        cache.insert(key(2), entry(20, 20));
        assert_eq!(cache.len(), 1);
        assert!(cache.get(&key(2)).is_none());
    }

    #[test]
    fn the_byte_budget_is_never_exceeded() {
        let budget = 4 * one_mask_budget();
        let mut cache = MaskCache::new(budget);
        for face in 0..64 {
            cache.insert(key(face), entry(10, 10));
            assert!(cache.bytes() <= budget, "bytes = {}", cache.bytes());
        }
    }
}
