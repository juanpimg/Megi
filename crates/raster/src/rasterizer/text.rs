//! Glyph masks, the process-wide mask cache and text drawing.
//! Split out of `rasterizer.rs` (Task 1.2).

use std::sync::Mutex;

use super::*;

/// Key of a cached shaped run.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ShapeKey {
    pub(crate) text: String,
    pub(crate) family: String,
    pub(crate) weight: u16,
    pub(crate) italic: bool,
    pub(crate) size_bits: u32,
}

/// One cached glyph mask, trimmed to its inked bounding box.
pub(crate) struct GlyphMaskEntry {
    pub(crate) mask: GlyphMask,
    /// Ink bounds inside the mask, exclusive upper bounds. Empty when the mask
    /// has no coverage at all (e.g. a space).
    pub(crate) x0: u32,
    pub(crate) y0: u32,
    pub(crate) x1: u32,
    pub(crate) y1: u32,
}

/// Maximum distinct shaped runs cached per pass (issue #656).
pub(crate) const MAX_SHAPED_RUNS: usize = 512;

/// Maximum distinct parsed font-family lists cached per pass (issue #656).
pub(crate) const MAX_FAMILY_LISTS: usize = 256;

/// Maximum font faces resolved per pass (issue #656).
pub(crate) const MAX_FACES: usize = 64;

/// Per-pass text state: shaped runs, faces and the process-wide glyph masks.
///
/// The mask data itself lives in [`MaskCache`], shared by every pass; this
/// struct only keeps the per-pass face resolution and shaping caches.
pub(crate) struct TextCache {
    pub(crate) faces: Vec<Font>,
    /// `post_script_name` → index into `faces` (`u32::MAX` = resolution failed).
    pub(crate) face_ids: HashMap<String, u32>,
    /// Process-stable mask-cache face id per entry in `faces`; `None` when the
    /// interner is full and that face bypasses the shared cache.
    pub(crate) face_mask_ids: Vec<Option<u32>>,
    /// Process-wide glyph-mask cache shared with every paint pass.
    pub(crate) masks: &'static Mutex<MaskCache>,
    pub(crate) shaped: HashMap<ShapeKey, Arc<ShapedRun>>,
    pub(crate) families: HashMap<String, Vec<String>>,
    pub(crate) stats: RasterStats,
}

impl Default for TextCache {
    fn default() -> Self {
        Self {
            faces: Vec::new(),
            face_ids: HashMap::new(),
            face_mask_ids: Vec::new(),
            masks: global_mask_cache(),
            shaped: HashMap::new(),
            families: HashMap::new(),
            stats: RasterStats::default(),
        }
    }
}

impl TextCache {
    /// Advances the shared mask cache's pass counter (idle expiry).
    pub(crate) fn begin_pass(&mut self) {
        lock_mask_cache(self.masks).begin_pass();
    }
}

pub(crate) mod cache;
mod effects;
mod mask_cache;
#[cfg(test)]
mod tests;

pub use cache::bundled_font_database;
pub(crate) use cache::get_glyph_bitmap;
pub(crate) use effects::*;
pub(crate) use mask_cache::*;
