#[allow(unused_imports)]
use super::*;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct StyleFingerprint(pub(crate) u64);

impl StyleFingerprint {
    pub(crate) fn new(fingerprint: u64) -> Self {
        Self(if fingerprint == 0 { 1 } else { fingerprint })
    }
}

impl PartialEq for StyleFingerprint {
    #[inline(always)]
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// Complete computed style for an element in the DOM tree.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    pub display: Display,
    pub position: Position,
    pub float: Float,
    pub clear: Clear,
    pub box_sizing: BoxSizing,
    pub top: Length,
    pub right: Length,
    pub bottom: Length,
    pub left: Length,
    pub z_index: Option<i32>,
    /// `overflow-x`: clipping/scroll behaviour of the inline axis (CSS Overflow 3 §3).
    pub overflow_x: Overflow,
    /// `overflow-y`: clipping/scroll behaviour of the block axis (CSS Overflow 3 §3).
    pub overflow_y: Overflow,

    pub overflow: Overflow,

    pub width: Length,
    pub height: Length,
    pub min_width: Length,
    pub max_width: Length,
    /// `true` when the cascaded winner for `max-width` came from the UA stylesheet
    /// (WHATWG HTML §15.3.2). The cascade sets this after `compute`, because the
    /// cascaded declaration map itself does not carry origin. Layout uses it to
    /// distinguish the UA form-control cap from an author `max-width:100%` (#2247).
    pub max_width_from_ua: bool,
    pub min_height: Length,
    pub max_height: Length,

    pub margin: RectEdges<Length>,
    pub padding: RectEdges<Length>,
    pub border_width: RectEdges<f32>,
    pub border_color: RectEdges<Color>,
    pub border_style: RectEdges<BorderStyle>,

    // Tables (CSS 2.1 §17); none of these properties are inherited.
    /// `border-spacing` as `(horizontal, vertical)` CSS pixels; initial `(0.0, 0.0)`.
    pub border_spacing: (f32, f32),
    pub border_collapse: BorderCollapse,
    pub table_layout: TableLayout,
    pub caption_side: CaptionSide,
    pub empty_cells: EmptyCells,

    pub color: Color,
    pub background_color: Color,
    /// `background-image` URL as authored (outer quotes removed) for the first plain
    /// `url(...)` layer; `None` for `none`, gradients and other unsupported image types.
    ///
    /// Contract: `render` resolves this URL against the document base URL and caches the
    /// decoded bitmap; `paint` stretches it to the element's padding box. The shorthand
    /// (`background: <color> url(...)`) populates both color and image. `background-repeat`,
    /// `-size`, `-position`, `-clip` and multiple layers are out of scope.
    pub background_image: Option<String>,
    /// `background-repeat` (initial `repeat`; CSS Backgrounds 3 §2.3).
    pub background_repeat: BackgroundRepeat,
    /// `background-size` (initial `auto`; CSS Backgrounds 3 §2.4).
    pub background_size: BackgroundSize,
    /// `background-position` (initial `0% 0%`; CSS Backgrounds 3 §2.5).
    pub background_position: BackgroundPosition,
    /// `true` when `background-repeat`, `background-size` or `background-position`
    /// (or the `background` shorthand) were declared for this element.
    ///
    /// `paint` uses this to keep the legacy "stretch the bitmap to the padding
    /// box" behaviour for documents that only set `background-image` (all Phase
    /// 4/5/6 golden fixtures), while applying full CSS tiling as soon as the new
    /// background properties are authored. See [`crate::ComputedStyle::background_image`].
    pub background_geometry_explicit: bool,
    /// Computed `background-image` layers (CSS Backgrounds 3 §3.1).
    ///
    /// Stored **top layer first**, exactly as authored
    /// (`background-image: url(top), url(bottom)`), so the painter paints them in
    /// reverse order (bottom-to-top). Empty when only the legacy scalar fields
    /// are used; [`ComputedStyle::background_image`] and the scalar
    /// repeat/size/position fields mirror the first layer for compatibility with
    /// the `render` image loader and the Phase 4/5/6 golden fixtures.
    pub background_layers: Vec<BackgroundLayer>,
    /// Computed `mask-image` layers, top-first (CSS Masking 1 §6.1; initial: empty).
    pub mask_layers: Vec<MaskLayer>,

    pub border_radius: BorderRadii,

    pub box_shadows: Vec<BoxShadow>,

    pub text_shadows: Vec<TextShadow>,

    pub filter: Vec<FilterFunction>,

    pub mix_blend_mode: MixBlendMode,

    pub backdrop_filter: Vec<FilterFunction>,

    pub aspect_ratio: Option<AspectRatio>,

    pub container_type: ContainerType,

    pub container_names: Vec<String>,

    pub object_fit: ObjectFit,

    pub object_position: BackgroundPosition,

    // Flexbox (CSS Flexbox 1); none of these properties are inherited.
    pub flex_direction: crate::flex::FlexDirection,
    pub flex_wrap: crate::flex::FlexWrap,
    pub justify_content: crate::flex::JustifyContent,
    pub align_items: crate::flex::AlignItems,
    pub align_self: crate::flex::AlignSelf,

    pub row_gap: Length,
    /// `column-count` (initial `auto` = 1); CSS Multi-column Layout §5 (#1932).
    pub column_count: u32,

    pub column_gap: Length,

    pub flex_grow: f32,

    pub flex_shrink: f32,

    pub flex_basis: Length,

    pub is_inline_flex: bool,

    // CSS Grid MVP (none of these properties are inherited).
    /// `grid-template-columns` tracks (empty = `none`).
    pub grid_template_columns: crate::grid::GridTemplate,

    pub grid_template_rows: crate::grid::GridTemplate,

    pub grid_auto_rows: crate::grid::GridTemplate,

    pub justify_items: crate::flex::AlignItems,

    pub justify_self: crate::flex::AlignSelf,

    pub is_inline_grid: bool,

    // CSS Grid explicit placement and item order.
    /// `grid-column-start` (`grid-column` shorthand/longhand).
    pub grid_column_start: crate::grid::GridLine,

    pub grid_column_end: crate::grid::GridLine,

    pub grid_row_start: crate::grid::GridLine,

    pub grid_row_end: crate::grid::GridLine,

    pub order: i32,

    pub grid_auto_flow: crate::grid::GridAutoFlow,

    pub grid_template_areas: Option<crate::grid::GridTemplateAreas>,

    pub grid_area: Option<String>,

    pub grid_justify_content: crate::grid::GridContentDistribution,

    pub grid_align_content: crate::grid::GridContentDistribution,

    pub calc_lengths: CalcLengths,

    pub font_size: f32,
    pub font_weight: u16,
    pub font_style: FontStyle,
    pub font_family: String,

    pub custom_properties: Option<std::sync::Arc<std::collections::HashMap<String, String>>>,
    pub line_height: Option<f32>,
    /// Unitless `<number>` factor when `line-height` was declared as a number (`1.5`).
    ///
    /// `line_height` keeps the computed px value for backwards compatibility; layout uses this
    /// factor to re-resolve the used value as `factor * font-size` for every descendant, as
    /// required by CSS 2.2 §10.8.1 when a numeric `line-height` is inherited.
    pub line_height_factor: Option<f32>,
    pub text_align: TextAlign,
    /// CSS `text-overflow` (#1929): how clipped inline content signals truncation.
    pub text_overflow: TextOverflow,
    pub direction: Direction,
    pub unicode_bidi: UnicodeBidi,
    pub white_space: WhiteSpace,
    /// CSS Writing Modes 3 §3: inline advance direction (#1931). Inherited.
    pub writing_mode: WritingMode,
    pub vertical_align: VerticalAlign,
    pub text_decoration: TextDecoration,
    pub list_style_type: ListStyleType,
    /// `list-style-image` URL as authored (outer quotes removed) for a plain `url(...)`; `None`
    /// for `none`/gradients. `render` resolves the URL; `paint` draws it as the list marker.
    /// Not inherited; populated by the `list-style` shorthand too.
    pub list_style_image: Option<String>,

    pub visibility: Visibility,
    /// CSS  (CSS Color Adjustment 1). Not inherited by default (initial: normal).
    pub color_scheme: crate::media::ColorScheme,
    pub opacity: f32,
    /// CSS `transform` (2D, #1539). `None` means `none`/no transform. Not inherited.
    pub transform: Option<crate::transform::Transform>,
    /// CSS `transform-origin` (#1934), relative to the border box. Not inherited.
    pub transform_origin: crate::transform_origin::TransformOrigin,

    // Typography: text transformation and spacing (CSS Text 3). All inherited.
    /// `text-transform` (initial `none`); applied by layout while shaping text.
    pub text_transform: TextTransform,

    pub word_spacing: Length,

    pub letter_spacing: Length,

    pub content: Content,

    pub counter_reset: Vec<(String, i32)>,

    pub counter_increment: Vec<(String, i32)>,

    // CSS Animations 1 / CSS Transitions 1: longhand lists resolved into one entry per
    // animation name / transitioned property. Not inherited.
    /// Animations declared on this element (initial: empty).
    pub animations: Vec<crate::animation::AnimationSpec>,

    pub transitions: Vec<crate::animation::TransitionSpec>,

    pub width_fit_content: bool,

    pub height_fit_content: bool,

    pub backdrop_color: Option<Color>,

    pub(crate) style_fingerprint: StyleFingerprint,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        Self::initial()
    }
}

pub(crate) fn find_declaration<'a>(
    entries: &Declarations<'a>,
    name: &str,
) -> Option<&'a Declaration> {
    entries.get(name)
}

impl super::wide::WideKeywordTarget for ComputedStyle {
    fn apply_initial(&mut self, property: &str) {
        let initial = Self::initial();
        match property {
            "color" => self.color = initial.color,
            "font-size" => self.font_size = initial.font_size,
            "font-weight" => self.font_weight = initial.font_weight,
            "font-style" => self.font_style = initial.font_style,
            "font-family" => self.font_family = initial.font_family.clone(),
            "line-height" => {
                self.line_height = initial.line_height;
                self.line_height_factor = initial.line_height_factor;
            }
            "text-align" => self.text_align = initial.text_align,
            "text-overflow" => self.text_overflow = initial.text_overflow,
            "text-transform" => self.text_transform = initial.text_transform,
            "white-space" => self.white_space = initial.white_space,
            "word-spacing" => self.word_spacing = initial.word_spacing,
            "letter-spacing" => self.letter_spacing = initial.letter_spacing,
            "visibility" => self.visibility = initial.visibility,
            "color-scheme" => self.color_scheme = initial.color_scheme,
            "list-style-type" => self.list_style_type = initial.list_style_type,
            "list-style-image" => self.list_style_image = initial.list_style_image.clone(),
            "writing-mode" => self.writing_mode = initial.writing_mode,
            "direction" => self.direction = initial.direction,
            "unicode-bidi" => self.unicode_bidi = initial.unicode_bidi,
            "text-shadow" => self.text_shadows = initial.text_shadows.clone(),
            "column-count" => self.column_count = initial.column_count,
            "border-collapse" => self.border_collapse = initial.border_collapse,
            "border-spacing" => self.border_spacing = initial.border_spacing,
            "caption-side" => self.caption_side = initial.caption_side,
            "empty-cells" => self.empty_cells = initial.empty_cells,
            _ => {}
        }
    }

    fn apply_inherit(&mut self, parent: &Self, property: &str) {
        match property {
            "display" => self.display = parent.display,
            "position" => self.position = parent.position,
            "float" => self.float = parent.float,
            "clear" => self.clear = parent.clear,
            "box-sizing" => self.box_sizing = parent.box_sizing,
            "top" => self.top = parent.top,
            "right" => self.right = parent.right,
            "bottom" => self.bottom = parent.bottom,
            "left" => self.left = parent.left,
            "z-index" => self.z_index = parent.z_index,
            "overflow-x" => self.overflow_x = parent.overflow_x,
            "overflow-y" => self.overflow_y = parent.overflow_y,
            "overflow" => {
                self.overflow = parent.overflow;
                self.overflow_x = parent.overflow_x;
                self.overflow_y = parent.overflow_y;
            }
            "width" => self.width = parent.width,
            "height" => self.height = parent.height,
            "min-width" => self.min_width = parent.min_width,
            "max-width" => self.max_width = parent.max_width,
            "min-height" => self.min_height = parent.min_height,
            "max-height" => self.max_height = parent.max_height,
            "margin-top" => self.margin.top = parent.margin.top,
            "margin-right" => self.margin.right = parent.margin.right,
            "margin-bottom" => self.margin.bottom = parent.margin.bottom,
            "margin-left" => self.margin.left = parent.margin.left,
            "padding-top" => self.padding.top = parent.padding.top,
            "padding-right" => self.padding.right = parent.padding.right,
            "padding-bottom" => self.padding.bottom = parent.padding.bottom,
            "padding-left" => self.padding.left = parent.padding.left,
            "border-top-width" => self.border_width.top = parent.border_width.top,
            "border-right-width" => self.border_width.right = parent.border_width.right,
            "border-bottom-width" => self.border_width.bottom = parent.border_width.bottom,
            "border-left-width" => self.border_width.left = parent.border_width.left,
            "border-top-style" => self.border_style.top = parent.border_style.top,
            "border-right-style" => self.border_style.right = parent.border_style.right,
            "border-bottom-style" => self.border_style.bottom = parent.border_style.bottom,
            "border-left-style" => self.border_style.left = parent.border_style.left,
            "border-top-color" => self.border_color.top = parent.border_color.top,
            "border-right-color" => self.border_color.right = parent.border_color.right,
            "border-bottom-color" => self.border_color.bottom = parent.border_color.bottom,
            "border-left-color" => self.border_color.left = parent.border_color.left,
            "background-color" => self.background_color = parent.background_color,
            "opacity" => self.opacity = parent.opacity,
            "visibility" => self.visibility = parent.visibility,
            "color-scheme" => self.color_scheme = parent.color_scheme,
            "transform" => self.transform = parent.transform,
            "transform-origin" => self.transform_origin = parent.transform_origin,
            "aspect-ratio" => self.aspect_ratio = parent.aspect_ratio,
            "object-fit" => self.object_fit = parent.object_fit,
            "object-position" => self.object_position = parent.object_position,
            "flex-direction" => self.flex_direction = parent.flex_direction,
            "flex-wrap" => self.flex_wrap = parent.flex_wrap,
            "flex-grow" => self.flex_grow = parent.flex_grow,
            "flex-shrink" => self.flex_shrink = parent.flex_shrink,
            "flex-basis" => self.flex_basis = parent.flex_basis,
            "justify-content" => self.justify_content = parent.justify_content,
            "align-items" => self.align_items = parent.align_items,
            "align-self" => self.align_self = parent.align_self,
            "row-gap" => self.row_gap = parent.row_gap,
            "column-gap" => self.column_gap = parent.column_gap,
            "text-decoration" | "text-decoration-line" => {
                self.text_decoration = parent.text_decoration
            }
            "box-shadow" => self.box_shadows = parent.box_shadows.clone(),
            "border-radius" => self.border_radius = parent.border_radius,
            "order" => self.order = parent.order,
            "table-layout" => self.table_layout = parent.table_layout,
            "vertical-align" => self.vertical_align = parent.vertical_align,
            _ => {}
        }
    }
}
