//! Computed `mask-image` layer values (CSS Masking 1 §6.1).

use std::sync::Arc;

use super::Gradient;

/// One `<image>` layer of a computed `mask-image` list.
///
/// The layers keep the authored order (first layer is painted last, on top).
/// `url()` layers are resolved to bitmaps by the render crate; gradient layers
/// are rasterized by the painter. Both contribute their alpha channel, which is
/// what `mask-mode: match-source` uses for raster images and CSS gradients.
#[derive(Clone, Debug, PartialEq)]
pub enum MaskLayer {
    /// `url(...)` layer; holds the raw (unresolved) URL, exactly like
    /// [`BackgroundLayer::image`](super::BackgroundLayer::image).
    Image(String),
    /// `linear-gradient()`/`radial-gradient()`/`conic-gradient()` layer.
    Gradient(Arc<Gradient>),
}
