//! Painted display-list primitives.
//!
//! [`DisplayItem`] is the atomic drawing command of a [`DisplayList`]; the
//! list, its node side tables and the size limits live in [`crate::list`].

use crate::{ClipId, SpatialId};
use megi_core::Rect;
use megi_css::{BorderRadii, BorderStyle, BoxShadow, Color, Gradient};
use megi_image::RgbaImage;
use std::sync::Arc;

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
    /// Computed border style (`solid`, `dashed`, `dotted`, `double`, ...).
    pub style: BorderStyle,
    /// Computed border color for this side.
    pub color: Color,
}

impl BorderSide {
    /// A side that paints nothing.
    pub const NONE: Self = Self {
        width: 0.0,
        style: BorderStyle::None,
        color: Color::TRANSPARENT,
    };

    /// Creates an explicitly painted side.
    pub const fn new(width: f32, style: BorderStyle, color: Color) -> Self {
        Self {
            width,
            style,
            color,
        }
    }

    /// True when this side contributes pixels: non-zero width, non-zero alpha
    /// and a style that actually paints.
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
    /// Filled circle/ellipse (`list-style-type: disc`).
    Disc,
    /// Hollow circle (`list-style-type: circle`).
    Circle,
    /// Filled square (`list-style-type: square`).
    Square,
}

/// One shaped text run participating in a `background-clip: text` glyph mask.
///
/// Mirrors the font/geometry information of [`DisplayItem::Text`] without the
/// paint color: the painter collects these runs from the clipping box's
/// descendants and the rasterizer renders them as a monochrome coverage mask.
#[derive(Clone, Debug, PartialEq)]
pub struct TextMaskRun {
    /// Text to shape for the mask.
    pub text: String,
    /// Text fragment rectangle (CSS px, top-left).
    pub rect: Rect,
    /// Font size in CSS px.
    pub font_size: f32,
    /// Font family list.
    pub font_family: String,
    /// Font weight.
    pub font_weight: u16,
    /// Italic/oblique flag.
    pub font_italic: bool,
    /// Reserved per-character advance (bitmap fallback only).
    pub advance: f32,
    /// Distance from `rect.y` to the glyph baseline.
    pub baseline: f32,
}

/// A single atomic painting instruction.
#[derive(Clone, Debug, PartialEq)]
pub enum DisplayItem {
    /// Fills a solid rectangle with a specified RGBA color.
    ///
    /// Edges are antialiased when the coordinates are fractional.
    SolidColor { rect: Rect, color: Color },
    /// Draws a rectangular border around the outer edges of `rect`.
    ///
    /// `rect` is the border box. `sides` holds the four computed border sides in
    /// CSS order: **top, right, bottom, left**. Each side carries its own width,
    /// style and color; corners are joined with a mitre (the two adjacent sides
    /// partition the corner square along the outer→inner diagonal). Styles
    /// `solid`, `dashed`, `dotted`, `double` and `none`/`hidden` are painted;
    /// `groove`/`ridge`/`inset`/`outset` fall back to `solid` for now.
    Border { rect: Rect, sides: [BorderSide; 4] },
    /// Renders a text run within a bounding box using the real font engine.
    ///
    /// `baseline` is the distance from `rect.y` (top of the text fragment) down
    /// to the glyph baseline, propagated by the IFC for every line fragment.
    /// `advance` is the per-character advance layout reserved for this run
    /// (`rect.width / char_count`); the real rasterizer uses the shaped glyph
    /// advances and keeps `advance` for diagnostics/fallback.
    Text {
        text: String,
        rect: Rect,
        color: Color,
        font_size: f32,
        font_family: String,
        font_weight: u16,
        font_italic: bool,
        advance: f32,
        /// Distance from `rect.y` to the glyph baseline, in px.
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
    /// A thin solid rectangle for a text decoration line (underline,
    /// overline or line-through), painted with antialiased edges.
    TextDecoration { rect: Rect, color: Color },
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
    Gradient { rect: Rect, gradient: Arc<Gradient> },
    /// Draws a decoded replaced element (`<img>`) scaled into `rect`.
    ///
    /// The image is stretched to fill `rect` (`object-fit: fill`, the CSS 2.2
    /// initial behaviour); `contain`/`cover`/`none` are out of scope for Phase 4.
    /// Scaling uses bilinear filtering with clamped edge sampling and composites
    /// with straight-alpha source-over, clipped by the active clip stack.
    Image { rect: Rect, image: Arc<RgbaImage> },
    /// Fills an antialiased rounded rectangle.
    ///
    /// Used for `background-color` when `border-radius` is authored: coverage is
    /// analytic (signed distance to the rounded box) and clipped by the active
    /// clip stack.
    RoundedRect {
        rect: Rect,
        radii: BorderRadii,
        color: Color,
    },
    /// Draws an antialiased rounded border ring (solid sides only).
    ///
    /// The painter only emits this variant when every visible side has
    /// `border-style: solid`; other styles fall back to the square `Border`
    /// inside a rounded clip group (documented limitation).
    RoundedBorder {
        rect: Rect,
        sides: [BorderSide; 4],
        radii: BorderRadii,
    },
    /// Opens an offscreen group masked by an antialiased rounded rectangle.
    ///
    /// Nested items are rendered into a transparent buffer and composited through
    /// the rounded mask, so backgrounds (color + images) are clipped to
    /// `border-radius` with antialiasing without changing every primitive.
    PushRoundedGroup { rect: Rect, radii: BorderRadii },
    /// Closes and composites the topmost rounded group.
    PopRoundedGroup,
    /// One `box-shadow` layer painted behind (outer) or above (inset) the box.
    ///
    /// Blur is a deterministic three-pass separable box blur (Gaussian
    /// approximation) with radius `blur/2`, clamped to
    /// [`crate::MAX_SHADOW_BLUR`]/[`crate::MAX_SHADOWS`].
    BoxShadow {
        rect: Rect,
        radii: BorderRadii,
        shadow: BoxShadow,
    },
    /// One `text-shadow` layer, painted before the corresponding glyphs.
    ///
    /// The glyph coverage is rasterized offscreen, blurred with the same
    /// deterministic box-blur kernel and composited in `color`.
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
        runs: Arc<Vec<TextMaskRun>>,
    },
    /// Closes and composites the topmost text-mask group.
    PopTextMaskGroup,
    /// Opens a group masked by the alpha channel of a decoded `mask-image` (CSS
    /// Masking 1 §6.1). The nested items are rendered into a transparent buffer
    /// and composited through the mask stretched over `rect`.
    PushMaskGroup { rect: Rect, mask: crate::MaskImage },
    /// Closes and composites the topmost `mask-image` group.
    PopMaskGroup,
    /// Pushes a rectangular clipping boundary onto the clip stack.
    ///
    /// Retained as the fallback form: node-aware producers emit
    /// [`PushClipNode`](Self::PushClipNode) when the clip is in the list's side
    /// table, and every existing producer keeps working unchanged.
    PushClip { rect: Rect },
    /// Pops the top clipping boundary from the clip stack.
    PopClip,
    /// Pushes a 2D affine transform onto the transform stack. Matrix is
    /// `[a, b, c, d, e, f]` mapping `(x, y) -> (a*x + c*y + e, b*x + d*y + f)`.
    ///
    /// Retained as the fallback form for [`PushSpatial`](Self::PushSpatial).
    PushTransform { matrix: [f32; 6] },
    /// Pops the topmost transform from the transform stack.
    PopTransform,
    /// Pushes spatial node `id` from the display list's spatial side table.
    ///
    /// The node's transform and scroll offset compose into one matrix, so
    /// scrolling or moving a transform reuses the node instead of rewriting
    /// every painted rectangle. A missing id is pushed as the identity.
    PushSpatial { id: SpatialId },
    /// Pops the topmost spatial node.
    PopSpatial,
    /// Pushes clip node `id` from the display list's clip side table.
    ///
    /// The clip rectangle is mapped through the current transform when it is
    /// pushed, exactly like [`PushClip`](Self::PushClip). A missing id pushes
    /// the canvas bounds (an empty clip). Rounded radii are carried by the node
    /// for future producers; the rect clip stack resolves the rectangle.
    PushClipNode { id: ClipId },
    /// Pops the topmost clip node.
    PopClipNode,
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
                // #1716: the three-pass box blur reaches ~1.5 * blur; use
                // that support so culling does not clip the shadow tail.
                // #2143: the rasterizer also expands the shape by `spread`
                // on every side — include it here or culling drops visible
                // rings whose original rect lies outside the viewport.
                let blur = shadow.blur.clamp(0.0, crate::MAX_SHADOW_BLUR) * 1.5;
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
                let blur = blur.clamp(0.0, crate::MAX_SHADOW_BLUR) * 1.5;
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
            | Self::PopTransform
            | Self::PushSpatial { .. }
            | Self::PopSpatial
            | Self::PushClipNode { .. }
            | Self::PopClipNode => None,
        }
    }
}
