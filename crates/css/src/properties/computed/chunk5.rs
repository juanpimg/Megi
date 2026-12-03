//! Sized submodule of the parent facade (verbatim move).

#[allow(unused_imports)]
use super::*;

impl ComputedStyle {
    /// Computes the `background-image` layers (CSS Backgrounds 3 §3).
    ///
    /// Returns the layers **top-first** and whether any background geometry was
    /// authored (repeat/size/position/origin/clip/attachment longhands, the
    /// `background` shorthand, or more than one image layer). Documents that only
    /// declare a single `background-image` keep
    /// [`background_geometry_explicit`](Self::background_geometry_explicit) `false`
    /// so the painter keeps the legacy stretch behaviour of the existing goldens.
    ///
    /// The number of layers is determined by the `background-image` list; other
    /// longhand lists are repeated cyclically (CSS Backgrounds 3 §3.1).
    pub(crate) fn compute_background_layers(
        entries: &Declarations<'_>,
        font_size: f32,
        root_font_size: f32,
        current_color: Color,
    ) -> (Vec<BackgroundLayer>, bool, Vec<MaskLayer>) {
        let image_decl = find_declaration(entries, "background-image");
        let repeat_decl = find_declaration(entries, "background-repeat");
        let size_decl = find_declaration(entries, "background-size");
        let position_decl = find_declaration(entries, "background-position");
        let origin_decl = find_declaration(entries, "background-origin");
        let clip_decl = find_declaration(entries, "background-clip")
            .or_else(|| find_declaration(entries, "-webkit-background-clip"));
        let attachment_decl = find_declaration(entries, "background-attachment");
        let shorthand = find_declaration(entries, "background");

        // Each comma-separated image may be a plain `url()` or a gradient.
        let image_values: Vec<(Option<String>, Option<std::sync::Arc<Gradient>>)> = image_decl
            .map(|decl| {
                split_top_level_commas(&decl.raw_value)
                    .iter()
                    .map(|component| {
                        parse_background_image_component(
                            component,
                            font_size,
                            root_font_size,
                            current_color,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        const MAX_BACKGROUND_LAYERS: usize = 32;
        let image_values: Vec<_> = image_values
            .into_iter()
            .take(MAX_BACKGROUND_LAYERS)
            .collect();
        let layers_count = image_values.len().max(1);
        // The `background` shorthand is expanded before the cascade; this fallback
        // keeps direct `ComputedStyle::compute` callers working (single layer).
        let shorthand_tokens =
            shorthand.and_then(|decl| parse_background_shorthand_tokens(&decl.raw_value));

        let explicit = repeat_decl.is_some()
            || size_decl.is_some()
            || position_decl.is_some()
            || origin_decl.is_some()
            || clip_decl.is_some()
            || find_declaration(entries, "-webkit-background-clip").is_some()
            || attachment_decl.is_some()
            || shorthand.is_some()
            || layers_count > 1
            || image_values.iter().any(|(_, gradient)| gradient.is_some());

        let repeats = cycle_property_list(
            repeat_decl,
            BackgroundRepeat::parse,
            layers_count,
            BackgroundRepeat::REPEAT,
        );
        let sizes = cycle_property_list(
            size_decl,
            |value| BackgroundSize::parse(value, font_size, root_font_size),
            layers_count,
            BackgroundSize::Auto,
        );
        let positions = cycle_property_list(
            position_decl,
            |value| BackgroundPosition::parse(value, font_size, root_font_size),
            layers_count,
            BackgroundPosition::ZERO,
        );
        let origins = cycle_property_list(
            origin_decl,
            BackgroundOrigin::parse,
            layers_count,
            BackgroundOrigin::PaddingBox,
        );
        let clips = cycle_property_list(
            clip_decl,
            BackgroundClip::parse,
            layers_count,
            BackgroundClip::BorderBox,
        );
        let attachments = cycle_property_list(
            attachment_decl,
            BackgroundAttachment::parse,
            layers_count,
            BackgroundAttachment::Scroll,
        );

        // CSS Masking 1 §6.1: `mask-image` is a layer list independent of the
        // background layers, so it is computed once for the whole box.
        let mask_layers = super::super::mask::compute_mask_layers(
            entries,
            font_size,
            root_font_size,
            current_color,
        );
        let mut layers = Vec::with_capacity(layers_count);
        let mut gradient_count = 0usize;
        for index in 0..layers_count {
            let (image, mut gradient) = image_values
                .get(index.min(image_values.len().saturating_sub(1)))
                .cloned()
                .unwrap_or((None, None));
            // Cap the number of gradient layers per computed style.
            if gradient.is_some() {
                gradient_count += 1;
                if gradient_count > MAX_GRADIENTS {
                    gradient = None;
                }
            }
            let image = image.or_else(|| {
                shorthand_tokens
                    .as_ref()
                    .and_then(|tokens| tokens.image.clone())
                    .and_then(|value| parse_image_value(&value))
            });
            layers.push(BackgroundLayer {
                image,
                gradient,
                repeat: repeats[index],
                size: sizes[index],
                position: positions[index],
                origin: origins[index],
                clip: clips[index],
                attachment: attachments[index],
            });
        }
        (layers, explicit, mask_layers)
    }

    /// Extracts the background color from `background-color` or the `background` shorthand.
    ///
    /// The `background` shorthand accepts a `<color>` in any position (CSS Backgrounds 3 §3:
    /// e.g. `background: #eee`, `background: url(bg.png) no-repeat red`); a missing or
    /// unsupported color component computes to `transparent`.
    pub(crate) fn compute_background_color(
        entries: &Declarations<'_>,
        current_color: Color,
    ) -> Color {
        if let Some(decl) = find_declaration(entries, "background-color")
            && let Some(color) = parse_color_component(&decl.raw_value, current_color)
        {
            return color;
        }
        if let Some(decl) = find_declaration(entries, "background")
            && let Some(color) = split_components(&decl.raw_value)
                .iter()
                .find_map(|component| parse_color_component(component, current_color))
        {
            return color;
        }
        Color::TRANSPARENT
    }

    /// Computes the four border widths, colors and styles per CSS 2.2 §8.5.
    ///
    /// Supported syntax, in cascade-precedence order (highest last):
    ///
    /// 1. `border: <width> || <style> || <color>` (any order).
    /// 2. `border-width` / `border-style` / `border-color` with one to four values,
    ///    expanded in top/right/bottom/left order.
    /// 3. `border-{top,right,bottom,left}: <width> || <style> || <color>` (any order).
    /// 4. `border-{side}-width` / `border-{side}-style` / `border-{side}-color` longhands.
    ///
    /// Shorthands are normally expanded before the cascade (see [`crate::shorthand`]); the
    /// shorthand handling here keeps direct [`ComputedStyle::compute`] callers working.
    ///
    /// The initial border width is `medium` (3 px); finally, CSS 2.2 §8.5.3 requires a computed
    /// width of zero when the computed style of that side is `none` or `hidden`, which
    /// suppresses the phantom borders previously painted for `border-style: none` elements.
    pub(crate) fn compute_borders(
        entries: &Declarations<'_>,
        font_size: f32,
        root_font_size: f32,
        current_color: Color,
    ) -> (RectEdges<f32>, RectEdges<Color>, RectEdges<BorderStyle>) {
        /// CSS 2.2 §8.5.1 initial `border-width` value (`medium`).
        const INITIAL_BORDER_WIDTH: f32 = 3.0;
        let mut widths = [INITIAL_BORDER_WIDTH; 4];
        let mut styles = [BorderStyle::None; 4];
        let mut colors = [current_color; 4];

        // 1. The four-sided `border` shorthand.
        if let Some(decl) = find_declaration(entries, "border")
            && let Some(spec) =
                parse_border_shorthand(&decl.raw_value, font_size, root_font_size, current_color)
        {
            if let Some(width) = spec.width {
                widths = [width; 4];
            }
            if let Some(style) = spec.style {
                styles = [style; 4];
            }
            if let Some(color) = spec.color {
                colors = [color; 4];
            }
        }

        // 2. One-to-four-value `border-width` / `border-style` / `border-color` shorthands.
        if let Some(decl) = find_declaration(entries, "border-width")
            && let Some(edges) =
                parse_border_width_edges(&decl.raw_value, font_size, root_font_size)
        {
            widths = [edges.top, edges.right, edges.bottom, edges.left];
        }
        if let Some(decl) = find_declaration(entries, "border-style")
            && let Some(edges) = parse_border_style_edges(&decl.raw_value)
        {
            styles = [edges.top, edges.right, edges.bottom, edges.left];
        }
        if let Some(decl) = find_declaration(entries, "border-color")
            && let Some(edges) = parse_border_color_edges(&decl.raw_value, current_color)
        {
            colors = [edges.top, edges.right, edges.bottom, edges.left];
        }

        // 3. Per-side shorthands and longhands (the latter win, as they are more specific).
        for (index, side) in BORDER_SIDE_PROPERTIES.iter().enumerate() {
            if let Some(decl) = find_declaration(entries, side.shorthand)
                && let Some(spec) = parse_border_shorthand(
                    &decl.raw_value,
                    font_size,
                    root_font_size,
                    current_color,
                )
            {
                if let Some(width) = spec.width {
                    widths[index] = width;
                }
                if let Some(style) = spec.style {
                    styles[index] = style;
                }
                if let Some(color) = spec.color {
                    colors[index] = color;
                }
            }
            if let Some(decl) = find_declaration(entries, side.width)
                && let Some(width) = parse_border_width(&decl.raw_value, font_size, root_font_size)
            {
                widths[index] = width;
            }
            if let Some(decl) = find_declaration(entries, side.style)
                && let Some(style) = BorderStyle::parse(&decl.raw_value)
            {
                styles[index] = style;
            }
            if let Some(decl) = find_declaration(entries, side.color)
                && let Some(color) = parse_color_component(&decl.raw_value, current_color)
            {
                colors[index] = color;
            }
        }

        // 4. `border-style: none | hidden` => computed border width is zero (CSS 2.2 §8.5.3).
        let width_or_zero = |style: BorderStyle, width: f32| match style {
            BorderStyle::None | BorderStyle::Hidden => 0.0,
            _ => width,
        };
        let widths = RectEdges {
            top: width_or_zero(styles[0], widths[0]),
            right: width_or_zero(styles[1], widths[1]),
            bottom: width_or_zero(styles[2], widths[2]),
            left: width_or_zero(styles[3], widths[3]),
        };

        (
            widths,
            RectEdges {
                top: colors[0],
                right: colors[1],
                bottom: colors[2],
                left: colors[3],
            },
            RectEdges {
                top: styles[0],
                right: styles[1],
                bottom: styles[2],
                left: styles[3],
            },
        )
    }

    /// Computes the CSS UI 4 §3 `outline` properties.
    ///
    /// Returns `(style, width, color, offset)`. The initial width is `medium`
    /// (3 px) but CSS UI 4 §3.3 computes it as zero when the style is `none` or
    /// `hidden`, so an outline declared without `outline-style` paints nothing.
    /// `outline-color` defaults to `currentcolor`; `auto` (the native focus
    /// ring keyword) and `-webkit-focus-ring-color` are approximated as a
    /// `solid` outline in the element's `color`. `outline-offset` accepts any
    /// length (negative offsets draw the ring inside the border box).
    ///
    /// Longhands win over the `outline` shorthand. Shorthands are normally
    /// expanded before the cascade; this keeps direct
    /// [`ComputedStyle::compute`] callers working, like
    /// [`Self::compute_borders`].
    pub(crate) fn compute_outline(
        entries: &Declarations<'_>,
        font_size: f32,
        root_font_size: f32,
        current_color: Color,
    ) -> (BorderStyle, f32, Color, f32) {
        /// CSS UI 4 §3.3 initial `outline-width` (`medium`).
        const INITIAL_OUTLINE_WIDTH: f32 = 3.0;
        let mut style = BorderStyle::None;
        let mut width = INITIAL_OUTLINE_WIDTH;
        let mut color = current_color;
        let mut offset = 0.0;

        // 1. The `outline` shorthand: `[ <'outline-color'> || <'outline-style'> ||
        //    <'outline-width'> ]`. `auto` and `-webkit-focus-ring-color` (the
        //    native focus-ring spellings) are mapped to forms this engine models.
        if let Some(decl) = find_declaration(entries, "outline") {
            let normalized = normalize_outline_value(&decl.raw_value);
            if let Some(spec) =
                parse_border_shorthand(&normalized, font_size, root_font_size, current_color)
            {
                if let Some(value) = spec.width {
                    width = value;
                }
                if let Some(value) = spec.style {
                    style = value;
                }
                if let Some(value) = spec.color {
                    color = value;
                }
            }
        }

        // 2. Longhands (higher precedence than the shorthand above).
        if let Some(decl) = find_declaration(entries, "outline-style")
            && let Some(value) = BorderStyle::parse(&decl.raw_value)
        {
            style = value;
        }
        if let Some(decl) = find_declaration(entries, "outline-width") {
            let value = decl.raw_value.trim().to_ascii_lowercase();
            if value == "auto" {
                width = INITIAL_OUTLINE_WIDTH;
            } else if let Some(value) = parse_border_width(&value, font_size, root_font_size) {
                width = value;
            }
        }
        if let Some(decl) = find_declaration(entries, "outline-color") {
            let component = decl.raw_value.trim();
            let component = if component.eq_ignore_ascii_case("-webkit-focus-ring-color") {
                "currentcolor"
            } else {
                component
            };
            if let Some(value) = parse_color_component(component, current_color) {
                color = value;
            }
        }
        if let Some(decl) = find_declaration(entries, "outline-offset")
            && let Some(Length::Px(px)) = Length::parse(&decl.raw_value, font_size, root_font_size)
        {
            offset = px;
        }

        // 3. `outline-style: none | hidden` computes `outline-width` as zero.
        let width = match style {
            BorderStyle::None | BorderStyle::Hidden => 0.0,
            _ => width,
        };
        (style, width, color, offset)
    }

    /// Returns `true` when this element establishes a CSS `transform` value.
    pub fn has_transform(&self) -> bool {
        self.transform.is_some()
    }
}
