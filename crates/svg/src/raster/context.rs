use super::*;

#[derive(Clone, Copy)]
pub(crate) struct PatternBudget {
    pub(crate) tiles: u64,
    pub(crate) pixels: u64,

    pub(crate) glyphs: u64,
}

impl Default for PatternBudget {
    fn default() -> Self {
        Self {
            tiles: MAX_PATTERN_TILES,
            pixels: MAX_PATTERN_TILE_PIXELS,
            glyphs: MAX_SVG_GLYPHS,
        }
    }
}

pub(crate) struct PaintContext<'a> {
    pub(crate) gradients: &'a [GradientSpec],
    pub(crate) patterns: &'a [PatternSpec],
    pub(crate) shape_transform: Transform,
    pub(crate) bbox: (f32, f32, f32, f32),
    pub(crate) viewport: Transform,
    pub(crate) depth: usize,

    pub(crate) budget: &'a Cell<PatternBudget>,
}
