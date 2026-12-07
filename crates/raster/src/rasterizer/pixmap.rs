//! Framebuffer type and core pixel / buffer primitives.
//! Split out of `rasterizer.rs` (Task 1.2).

use super::*;

/// In-memory RGBA pixel buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<Color>,
    pub(super) clip_stack: Vec<Option<(Rect, Rect)>>,
    /// Active CSS transform stack (2x3 affine matrices). Identity when empty.
    pub(super) transform_stack: Vec<[f32; 6]>,
}

mod borders;
mod buffer;
mod clip;
mod image;
pub(crate) mod text;

pub(crate) use buffer::*;
pub(crate) use clip::compose_transform;
