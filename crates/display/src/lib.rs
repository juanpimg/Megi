#![forbid(unsafe_code)]
//! # CSS Display List Primitives
//!
//! A [`DisplayList`] represents a flat vector of deterministic drawing commands
//! extracted from the CSS layout tree according to CSS 2.1 Appendix E painting order.
//!
//! Coordinates are CSS px in device space (y-down). The rasterizer is free to
//! antialias any edge whose coordinate is fractional: the display list only
//! carries geometry, never pixel-rounded decisions.
//!
//! Besides the flat item vector, the list owns two side tables of reusable
//! nodes: [`SpatialNode`]s (transforms, scroll offsets, sticky adjustments) and
//! [`ClipNode`]s (rectangles with optional radii). Items reference them with
//! [`DisplayItem::PushSpatial`]/[`DisplayItem::PushClipNode`], while the older
//! [`DisplayItem::PushTransform`]/[`DisplayItem::PushClip`] forms remain the
//! fallback every existing producer can keep using.

use std::collections::HashMap;
use std::sync::Arc;

pub use megi_core::NodeId;
pub use megi_core::Rect;
pub use megi_css::{
    BorderRadii, BorderStyle, BoxShadow, Color, FilterFunction, Gradient, GradientKind,
    GradientStop, InterpolationSpace, Length, LinearDirection, MAX_FILTER_FUNCTIONS, MixBlendMode,
    RadialExtent, RadialGradient, RadialShape, Radius,
};

mod item;
mod list;
mod node;

pub use item::{BorderSide, DisplayItem, MarkerKind, TextMaskRun};
pub use list::{DisplayList, MAX_DISPLAY_LIST_ITEMS, MAX_NODE_TABLE_ENTRIES};
pub use node::{ClipId, ClipNode, SpatialId, SpatialKind, SpatialNode};

/// Decoded replaced-element images keyed by the DOM node that references them.
///
/// Built by the integration crate (`render`: `net` fetch + `megi_image::decode`) and
/// consumed by painting. A decoded image is straight-alpha RGBA8.
pub type ImageStore = HashMap<NodeId, Arc<megi_image::RgbaImage>>;

/// Decoded background/embedded images keyed by their **raw CSS URL string**.
///
/// CSS keeps `background-image: url(...)` and `list-style-image: url(...)` as
/// the unresolved URL text (`ComputedStyle::background_image` /
/// `ComputedStyle::list_style_image`). The integration crate (`render`) resolves
/// each URL against the document base URL, fetches it and decodes it, then puts
/// the bitmap here under the original (unresolved) URL string so paint can look
/// it up while walking the layout tree. A URL that is absent from the map simply
/// paints nothing (backgrounds) or falls back to the default list marker.
pub type BackgroundImages = HashMap<String, Arc<megi_image::RgbaImage>>;

/// Decoded `mask-image` bitmap carried by a mask group (CSS Masking 1 §6.1).
///
/// Named here so consumers that only depend on `megi-display` (notably the
/// rasterizer) can handle mask groups without taking a new image dependency.
pub type MaskImage = Arc<megi_image::RgbaImage>;

/// Hard cap on the blur radius (CSS px) honoured by the software painter.
///
/// Larger `box-shadow`/`text-shadow` blurs are clamped to this value so hostile
/// pages cannot force unbounded kernels. CSS itself allows any length.
pub const MAX_SHADOW_BLUR: f32 = 64.0;

/// Hard cap on the number of shadow layers painted per box/text run.
///
/// The CSS parser already truncates lists to 32; the painter applies the same
/// cap defensively for hand-built display lists.
pub const MAX_SHADOWS: usize = 32;

/// Hard cap on the number of text runs used to build a `background-clip: text` mask.
pub const MAX_TEXT_MASK_RUNS: usize = 4096;
pub const MAX_TEXT_RUN_CHARS: usize = 4096;

/// Hard cap on the pixel area of an offscreen rounded-clip group.
///
/// A background layer clipped to a huge rounded box is rendered through an
/// offscreen RGBA buffer; beyond this area the rounded clip is skipped (the
/// square background is kept) to bound memory (documented limitation).
pub const MAX_ROUNDED_GROUP_PIXELS: usize = 16_777_216;

pub mod hit_test;
pub use hit_test::{
    HitKind, HitLink, HitRegion, RegionCollector, find_link_at, hit_test, hit_test_all,
};
/// Owned CSS→raster geometry transform (DPR boundary).
pub mod scale;
pub use scale::{MAX_RASTER_SCALE, MIN_RASTER_SCALE, RasterScale};

pub use megi_image::RgbaImage;

#[cfg(test)]
mod shadow_bounds_tests;
