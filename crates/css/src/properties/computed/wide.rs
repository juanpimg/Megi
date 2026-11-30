//! CSS-wide keywords (`initial`, `inherit`, `unset`, `revert`) and their effect on
//! computed values (CSS Cascading and Inheritance 4 §7.3, #2323).

use super::*;

/// A CSS-wide keyword declaration value.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum WideKeyword {
    Initial,
    Inherit,
    Unset,
    /// `revert` / `revert-layer`: approximated by dropping the declaration.
    Revert,
}

/// Parses a declaration value that is a CSS-wide keyword (case-insensitive).
pub(crate) fn keyword(value: &str) -> Option<WideKeyword> {
    match value.trim().to_ascii_lowercase().as_str() {
        "initial" => Some(WideKeyword::Initial),
        "inherit" => Some(WideKeyword::Inherit),
        "unset" => Some(WideKeyword::Unset),
        "revert" | "revert-layer" => Some(WideKeyword::Revert),
        _ => None,
    }
}

/// Properties this engine computes by inheriting the parent's value.
///
/// `unset` and `inherit` on these need no explicit copy: dropping the declaration
/// already produces inheritance, and `initial` is the only keyword that must be
/// forced back to the initial value.
fn is_inherited(property: &str) -> bool {
    matches!(
        property,
        "color"
            | "font-family"
            | "font-size"
            | "font-style"
            | "font-weight"
            | "line-height"
            | "text-align"
            | "text-overflow"
            | "text-transform"
            | "white-space"
            | "word-spacing"
            | "letter-spacing"
            | "visibility"
            | "list-style-type"
            | "list-style-image"
            | "writing-mode"
            | "direction"
            | "unicode-bidi"
            | "text-shadow"
            | "column-count"
            | "border-collapse"
            | "border-spacing"
            | "caption-side"
            | "empty-cells"
    )
}

/// Per-property overrides that must run after the regular computation.
#[derive(Default)]
pub(crate) struct WideOverrides {
    initial: Vec<String>,
    inherit: Vec<String>,
}

/// Removes CSS-wide keyword declarations from `entries` and records the ones that
/// must be applied after the rest of the style is computed.
pub(crate) fn filter<'a>(
    entries: Vec<(&'a str, &'a Declaration)>,
    overrides: &mut WideOverrides,
) -> Vec<(&'a str, &'a Declaration)> {
    entries
        .into_iter()
        .filter(|(name, declaration)| {
            let Some(keyword) = keyword(&declaration.raw_value) else {
                return true;
            };
            match keyword {
                // `unset` is exactly the default computation: inherited properties
                // inherit and everything else starts from its initial value.
                WideKeyword::Unset => false,
                // Approximated by falling back to the lower cascade / initial value.
                WideKeyword::Revert => false,
                WideKeyword::Initial => {
                    if is_inherited(name) {
                        overrides.initial.push((*name).to_owned());
                    }
                    false
                }
                WideKeyword::Inherit => {
                    if !is_inherited(name) {
                        overrides.inherit.push((*name).to_owned());
                    }
                    false
                }
            }
        })
        .collect()
}

/// Applies the recorded overrides to a freshly computed style.
pub(crate) fn apply(
    style: &mut ComputedStyle,
    parent: Option<&ComputedStyle>,
    overrides: &WideOverrides,
) {
    if overrides.initial.is_empty() && overrides.inherit.is_empty() {
        return;
    }
    let initial = ComputedStyle::initial();
    let parent = parent.unwrap_or(&initial);
    for property in &overrides.initial {
        apply_initial(style, &initial, property);
    }
    for property in &overrides.inherit {
        apply_inherit(style, parent, property);
    }
}

fn apply_initial(style: &mut ComputedStyle, initial: &ComputedStyle, property: &str) {
    match property {
        "color" => style.color = initial.color,
        "font-size" => style.font_size = initial.font_size,
        "font-weight" => style.font_weight = initial.font_weight,
        "font-style" => style.font_style = initial.font_style,
        "font-family" => style.font_family = initial.font_family.clone(),
        "line-height" => {
            style.line_height = initial.line_height;
            style.line_height_factor = initial.line_height_factor;
        }
        "text-align" => style.text_align = initial.text_align,
        "text-overflow" => style.text_overflow = initial.text_overflow,
        "text-transform" => style.text_transform = initial.text_transform,
        "white-space" => style.white_space = initial.white_space,
        "word-spacing" => style.word_spacing = initial.word_spacing,
        "letter-spacing" => style.letter_spacing = initial.letter_spacing,
        "visibility" => style.visibility = initial.visibility,
        "list-style-type" => style.list_style_type = initial.list_style_type,
        "list-style-image" => style.list_style_image = initial.list_style_image.clone(),
        "writing-mode" => style.writing_mode = initial.writing_mode,
        "direction" => style.direction = initial.direction,
        "unicode-bidi" => style.unicode_bidi = initial.unicode_bidi,
        "text-shadow" => style.text_shadows = initial.text_shadows.clone(),
        "column-count" => style.column_count = initial.column_count,
        "border-collapse" => style.border_collapse = initial.border_collapse,
        "border-spacing" => style.border_spacing = initial.border_spacing,
        "caption-side" => style.caption_side = initial.caption_side,
        "empty-cells" => style.empty_cells = initial.empty_cells,
        _ => {}
    }
}

/// Copies a non-inherited property from the parent (explicit `inherit`).
///
/// Only the properties with a direct field mapping are covered; the rest keep their
/// initial value, which is documented as a limitation of the keyword support.
fn apply_inherit(style: &mut ComputedStyle, parent: &ComputedStyle, property: &str) {
    match property {
        "display" => style.display = parent.display,
        "position" => style.position = parent.position,
        "float" => style.float = parent.float,
        "clear" => style.clear = parent.clear,
        "box-sizing" => style.box_sizing = parent.box_sizing,
        "top" => style.top = parent.top,
        "right" => style.right = parent.right,
        "bottom" => style.bottom = parent.bottom,
        "left" => style.left = parent.left,
        "z-index" => style.z_index = parent.z_index,
        "overflow-x" => style.overflow_x = parent.overflow_x,
        "overflow-y" => style.overflow_y = parent.overflow_y,
        "overflow" => {
            style.overflow = parent.overflow;
            style.overflow_x = parent.overflow_x;
            style.overflow_y = parent.overflow_y;
        }
        "width" => style.width = parent.width,
        "height" => style.height = parent.height,
        "min-width" => style.min_width = parent.min_width,
        "max-width" => style.max_width = parent.max_width,
        "min-height" => style.min_height = parent.min_height,
        "max-height" => style.max_height = parent.max_height,
        "margin-top" => style.margin.top = parent.margin.top,
        "margin-right" => style.margin.right = parent.margin.right,
        "margin-bottom" => style.margin.bottom = parent.margin.bottom,
        "margin-left" => style.margin.left = parent.margin.left,
        "padding-top" => style.padding.top = parent.padding.top,
        "padding-right" => style.padding.right = parent.padding.right,
        "padding-bottom" => style.padding.bottom = parent.padding.bottom,
        "padding-left" => style.padding.left = parent.padding.left,
        "border-top-width" => style.border_width.top = parent.border_width.top,
        "border-right-width" => style.border_width.right = parent.border_width.right,
        "border-bottom-width" => style.border_width.bottom = parent.border_width.bottom,
        "border-left-width" => style.border_width.left = parent.border_width.left,
        "border-top-style" => style.border_style.top = parent.border_style.top,
        "border-right-style" => style.border_style.right = parent.border_style.right,
        "border-bottom-style" => style.border_style.bottom = parent.border_style.bottom,
        "border-left-style" => style.border_style.left = parent.border_style.left,
        "border-top-color" => style.border_color.top = parent.border_color.top,
        "border-right-color" => style.border_color.right = parent.border_color.right,
        "border-bottom-color" => style.border_color.bottom = parent.border_color.bottom,
        "border-left-color" => style.border_color.left = parent.border_color.left,
        "background-color" => style.background_color = parent.background_color,
        "opacity" => style.opacity = parent.opacity,
        "visibility" => style.visibility = parent.visibility,
        "transform" => style.transform = parent.transform,
        "transform-origin" => style.transform_origin = parent.transform_origin,
        "aspect-ratio" => style.aspect_ratio = parent.aspect_ratio,
        "object-fit" => style.object_fit = parent.object_fit,
        "object-position" => style.object_position = parent.object_position,
        "flex-direction" => style.flex_direction = parent.flex_direction,
        "flex-wrap" => style.flex_wrap = parent.flex_wrap,
        "flex-grow" => style.flex_grow = parent.flex_grow,
        "flex-shrink" => style.flex_shrink = parent.flex_shrink,
        "flex-basis" => style.flex_basis = parent.flex_basis,
        "justify-content" => style.justify_content = parent.justify_content,
        "align-items" => style.align_items = parent.align_items,
        "align-self" => style.align_self = parent.align_self,
        "row-gap" => style.row_gap = parent.row_gap,
        "column-gap" => style.column_gap = parent.column_gap,
        "text-decoration" | "text-decoration-line" => {
            style.text_decoration = parent.text_decoration
        }
        "box-shadow" => style.box_shadows = parent.box_shadows.clone(),
        "border-radius" => style.border_radius = parent.border_radius,
        "order" => style.order = parent.order,
        "table-layout" => style.table_layout = parent.table_layout,
        "vertical-align" => style.vertical_align = parent.vertical_align,
        _ => {}
    }
}

/// Computes the `overflow` axes (CSS Overflow 3 §3). `overflow` mirrors the inline axis.
pub(crate) fn overflow_axes(entries: &[(&str, &Declaration)]) -> (Overflow, Overflow, Overflow) {
    let overflow_x = find_declaration(entries, "overflow-x")
        .and_then(|declaration| Overflow::parse(declaration.raw_value.trim()))
        .unwrap_or(Overflow::Visible);
    let overflow_y = find_declaration(entries, "overflow-y")
        .and_then(|declaration| Overflow::parse(declaration.raw_value.trim()))
        .unwrap_or(Overflow::Visible);
    (overflow_x, overflow_y, overflow_x)
}
