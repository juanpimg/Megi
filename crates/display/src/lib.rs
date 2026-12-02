#![forbid(unsafe_code)]
//! # CSS Display List Primitives
//!
//! A [`DisplayList`] represents a flat vector of deterministic drawing commands
//! extracted from the CSS layout tree according to CSS 2.1 Appendix E painting order.
//!
//! Coordinates are CSS px in device space (y-down). The rasterizer is free to
//! antialias any edge whose coordinate is fractional: the display list only
//! carries geometry, never pixel-rounded decisions.

use std::collections::HashMap;
use std::sync::Arc;

pub use megi_core::NodeId;
pub use megi_core::Rect;
pub use megi_css::{
    BorderRadii, BorderStyle, BoxShadow, Color, FilterFunction, Gradient, GradientKind,
    GradientStop, InterpolationSpace, Length, LinearDirection, MAX_FILTER_FUNCTIONS, MixBlendMode,
    RadialExtent, RadialGradient, RadialShape, Radius,
};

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

/// One painted side of a CSS border box.
///
/// Widths are the computed `border-*-width` values in px; a side whose style is
/// `none` or `hidden` must have width `0` (CSS 2.2 §8.5.3: "the computed value
/// of the border width is `0` when the border style is `none` or `hidden`").
/// Painting treats a zero-width side as absent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderSide {
    /// Computed border width in CSS px.
    pub width: f32,

    pub style: BorderStyle,

    pub color: Color,
}

impl BorderSide {
    pub const NONE: Self = Self {
        width: 0.0,
        style: BorderStyle::None,
        color: Color::TRANSPARENT,
    };

    pub const fn new(width: f32, style: BorderStyle, color: Color) -> Self {
        Self {
            width,
            style,
            color,
        }
    }

    pub fn is_visible(&self) -> bool {
        self.width > 0.0
            && self.width.is_finite()
            && self.color.a > 0
            && !matches!(self.style, BorderStyle::None | BorderStyle::Hidden)
    }
}

/// Shape of a CSS list marker (CSS 2.2 §12.5, audit WP-4.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerKind {
    Disc,

    Circle,

    Square,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextMaskRun {
    pub text: String,
    /// Text fragment rectangle (CSS px, top-left).
    pub rect: Rect,
    /// Font size in CSS px.
    pub font_size: f32,
    /// Font family list.
    pub font_family: String,
    /// Font weight.
    pub font_weight: u16,

    pub font_italic: bool,

    pub advance: f32,

    pub baseline: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DisplayItem {
    SolidColor {
        rect: Rect,
        color: Color,
    },
    /// Draws a rectangular border around the outer edges of `rect`.
    ///
    /// `rect` is the border box. `sides` holds the four computed border sides in
    /// CSS order: **top, right, bottom, left**. Each side carries its own width,
    /// style and color; corners are joined with a mitre (the two adjacent sides
    /// partition the corner square along the outer→inner diagonal). Styles
    /// `solid`, `dashed`, `dotted`, `double` and `none`/`hidden` are painted;
    /// `groove`/`ridge`/`inset`/`outset` fall back to `solid` for now.
    Border {
        rect: Rect,
        sides: [BorderSide; 4],
    },

    Text {
        text: String,
        rect: Rect,
        color: Color,
        font_size: f32,
        font_family: String,
        font_weight: u16,
        font_italic: bool,
        advance: f32,

        baseline: f32,
        /// CSS `letter-spacing` in px, applied after every character/pair (CSS Text 3 §3).
        letter_spacing: f32,
        /// CSS `word-spacing` in px, added after whitespace characters.
        word_spacing: f32,
    },
    /// One glyph rendered rotated 90° clockwise for vertical writing modes
    /// (`text-orientation: mixed`, CSS Writing Modes 3 §3).
    RotatedText {
        text: String,
        rect: Rect,
        color: Color,
        font_size: f32,
        font_family: String,
        font_weight: u16,
        font_italic: bool,
        advance: f32,
        baseline: f32,
        letter_spacing: f32,
        word_spacing: f32,
    },
    /// One glyph rendered rotated 180° for CSS `transform: rotate(180deg)`.
    RotatedText180 {
        text: String,
        rect: Rect,
        color: Color,
        font_size: f32,
        font_family: String,
        font_weight: u16,
        font_italic: bool,
        advance: f32,
        baseline: f32,
        letter_spacing: f32,
        word_spacing: f32,
    },

    TextDecoration {
        rect: Rect,
        color: Color,
    },
    /// A CSS list marker (bullet/box glyph) painted with analytic coverage.
    Marker {
        rect: Rect,
        color: Color,
        kind: MarkerKind,
    },
    /// Applies a `backdrop-filter` to the already-painted backdrop inside `rect`
    /// (CSS Filter Effects 2 §3). The rasterizer copies the destination region,
    /// runs the filters on it and writes it back before the element paints.
    BackdropFilter {
        rect: Rect,
        filters: Vec<megi_css::FilterFunction>,
    },
    /// An offscreen filter/blend group (CSS `filter` / `mix-blend-mode`).
    ///
    /// The nested items are rasterized into a transparent buffer, the `filters`
    /// are applied in order to that buffer, and the result is composited over the
    /// destination with `blend` (CSS Filter Effects 1 §3 / Compositing 1 §5).
    /// Caps: at most [`megi_css::MAX_FILTER_FUNCTIONS`] functions, blur ≤64 px and a
    /// group area ≤16.7 Mpx (documented; larger groups paint unfiltered).
    EffectGroup {
        rect: Rect,
        filters: Vec<megi_css::FilterFunction>,
        blend: megi_css::MixBlendMode,
        items: Vec<DisplayItem>,
    },
    /// An offscreen compositing group.
    ///
    /// The nested `items` are rasterized into a transparent buffer covering
    /// `rect` and then composited over the destination with the extra `opacity`
    /// factor (CSS 2.1 §12.5 / css-color-3 §3.2: `opacity < 1` creates a
    /// stacking context). Grouping matters: overlapping children contribute
    /// once to the final alpha instead of compositing individually.
    OpacityGroup {
        rect: Rect,
        opacity: f32,
        items: Vec<DisplayItem>,
    },
    /// Paints one CSS gradient tile (`linear-gradient()`/`radial-gradient()` and
    /// their `repeating-` forms) into `rect`, clipped by the active clip stack.
    ///
    /// The painter resolves `background-size`/`position`/`repeat` before emitting
    /// the item, so the rasterizer only evaluates the gradient function per pixel
    /// with analytic edge antialiasing (CSS Images 3 §3).
    Gradient {
        rect: Rect,
        gradient: Arc<megi_css::Gradient>,
    },
    /// Draws a decoded replaced element (`<img>`) scaled into `rect`.
    ///
    /// The image is stretched to fill `rect` (`object-fit: fill`, the CSS 2.2
    /// initial behaviour); `contain`/`cover`/`none` are out of scope for Phase 4.
    /// Scaling uses bilinear filtering with clamped edge sampling and composites
    /// with straight-alpha source-over, clipped by the active clip stack.
    Image {
        rect: Rect,
        image: Arc<megi_image::RgbaImage>,
    },

    RoundedRect {
        rect: Rect,
        radii: BorderRadii,
        color: Color,
    },

    RoundedBorder {
        rect: Rect,
        sides: [BorderSide; 4],
        radii: BorderRadii,
    },

    PushRoundedGroup {
        rect: Rect,
        radii: BorderRadii,
    },

    PopRoundedGroup,

    BoxShadow {
        rect: Rect,
        radii: BorderRadii,
        shadow: BoxShadow,
    },

    TextShadow {
        text: String,
        rect: Rect,
        color: Color,
        font_size: f32,
        font_family: String,
        font_weight: u16,
        font_italic: bool,
        advance: f32,
        baseline: f32,
        offset_x: f32,
        offset_y: f32,
        blur: f32,
    },
    /// Opens a group masked by the glyph coverage of `runs` (CSS
    /// `background-clip: text` / `-webkit-background-clip: text`).
    ///
    /// The nested items (the element's background color and image layers) are
    /// rendered into a transparent buffer and composited through the glyph mask,
    /// so the background shows only inside the text ink. The glyphs themselves
    /// are still painted later by their [`Text`](Self::Text) items (typically with
    /// `color: transparent`, the common "gradient text" pattern).
    PushTextMaskGroup {
        rect: Rect,
        runs: std::sync::Arc<Vec<TextMaskRun>>,
    },

    PopTextMaskGroup,
    /// Opens a group masked by the alpha channel of a decoded `mask-image` (CSS
    /// Masking 1 §6.1). The nested items are rendered into a transparent buffer
    /// and composited through the mask stretched over `rect`.
    PushMaskGroup {
        rect: Rect,
        mask: MaskImage,
    },

    PopMaskGroup,

    PushClip {
        rect: Rect,
    },

    PopClip,

    PushTransform {
        matrix: [f32; 6],
    },

    PopTransform,
}

impl DisplayItem {
    /// Conservative bounds of the item, used for culling.
    ///
    /// Border sides that overflow the border box (they cannot in CSS) and glyph
    /// overflow (italic/overhang) are handled by the rasterizer's own clipping;
    /// these bounds only avoid touching pixels for fully off-screen items.
    pub fn bounds(&self) -> Option<Rect> {
        match self {
            Self::SolidColor { rect, .. }
            | Self::Border { rect, .. }
            | Self::RoundedRect { rect, .. }
            | Self::RoundedBorder { rect, .. }
            | Self::PushRoundedGroup { rect, .. }
            | Self::PushTextMaskGroup { rect, .. }
            | Self::PushMaskGroup { rect, .. }
            | Self::Text { rect, .. }
            | Self::RotatedText { rect, .. }
            | Self::RotatedText180 { rect, .. }
            | Self::TextDecoration { rect, .. }
            | Self::Marker { rect, .. }
            | Self::Gradient { rect, .. }
            | Self::Image { rect, .. }
            | Self::OpacityGroup { rect, .. }
            | Self::EffectGroup { rect, .. }
            | Self::BackdropFilter { rect, .. } => Some(*rect),
            Self::BoxShadow { rect, shadow, .. } => {
                let blur = shadow.blur.clamp(0.0, MAX_SHADOW_BLUR) * 1.5;
                let spread = shadow.spread.max(0.0);
                Some(Rect::new(
                    rect.x + shadow.offset_x.min(0.0) - blur - spread,
                    rect.y + shadow.offset_y.min(0.0) - blur - spread,
                    rect.width + shadow.offset_x.abs() + 2.0 * blur + 2.0 * spread,
                    rect.height + shadow.offset_y.abs() + 2.0 * blur + 2.0 * spread,
                ))
            }
            Self::TextShadow {
                rect,
                offset_x,
                offset_y,
                blur,
                ..
            } => {
                let blur = blur.clamp(0.0, MAX_SHADOW_BLUR) * 1.5;
                Some(Rect::new(
                    rect.x + offset_x.min(0.0) - blur,
                    rect.y + offset_y.min(0.0) - blur,
                    rect.width + offset_x.abs() + 2.0 * blur,
                    rect.height + offset_y.abs() + 2.0 * blur,
                ))
            }
            Self::PushClip { rect } => Some(*rect),
            Self::PopClip
            | Self::PopRoundedGroup
            | Self::PopTextMaskGroup
            | Self::PopMaskGroup
            | Self::PushTransform { .. }
            | Self::PopTransform => None,
        }
    }
}

pub const MAX_DISPLAY_LIST_ITEMS: usize = 5_000_000;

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

pub const MAX_TEXT_MASK_RUNS: usize = 4096;
pub const MAX_TEXT_RUN_CHARS: usize = 4096;

pub const MAX_ROUNDED_GROUP_PIXELS: usize = 16_777_216;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayList {
    pub items: Vec<DisplayItem>,
}

impl DisplayList {
    pub const fn new() -> Self {
        Self { items: Vec::new() }
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            items: Vec::with_capacity(capacity.min(MAX_DISPLAY_LIST_ITEMS)),
        }
    }

    pub fn push(&mut self, item: DisplayItem) {
        if self.items.len() < MAX_DISPLAY_LIST_ITEMS {
            self.items.push(item);
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, DisplayItem> {
        self.items.iter()
    }
}

impl<'a> IntoIterator for &'a DisplayList {
    type Item = &'a DisplayItem;
    type IntoIter = std::slice::Iter<'a, DisplayItem>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl IntoIterator for DisplayList {
    type Item = DisplayItem;
    type IntoIter = std::vec::IntoIter<DisplayItem>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}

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
