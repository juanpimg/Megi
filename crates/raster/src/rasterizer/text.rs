use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ShapeKey {
    pub(crate) text: String,
    pub(crate) family: String,
    pub(crate) weight: u16,
    pub(crate) italic: bool,
    pub(crate) size_bits: u32,
}

pub(crate) struct GlyphMaskEntry {
    pub(crate) mask: GlyphMask,

    pub(crate) x0: u32,
    pub(crate) y0: u32,
    pub(crate) x1: u32,
    pub(crate) y1: u32,
}

pub(crate) const MAX_TEXT_CACHE_ENTRIES: usize = 1024;

pub(crate) const MAX_SHAPED_RUNS: usize = 512;

pub(crate) const MAX_FAMILY_LISTS: usize = 256;

pub(crate) const MAX_FACES: usize = 64;

#[derive(Default)]
pub(crate) struct TextCache {
    pub(crate) faces: Vec<Font>,

    pub(crate) face_ids: HashMap<String, u32>,

    pub(crate) masks: HashMap<(u32, u16, u32), GlyphMaskEntry>,
    pub(crate) shaped: HashMap<ShapeKey, Arc<ShapedRun>>,
    pub(crate) families: HashMap<String, Vec<String>>,
    pub(crate) stats: RasterStats,
}

pub(crate) mod cache;
mod effects;

pub use cache::bundled_font_database;
pub(crate) use cache::get_glyph_bitmap;
pub(crate) use effects::*;
