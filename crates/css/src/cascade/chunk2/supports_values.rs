//! Value predicates behind `@supports` declaration conditions (CSS Conditional Rules 4 §3).
//!
//! Split from `supports.rs` to stay inside the 500-line budget; the parent imports the two
//! entry points it calls.

/// Value keywords the `@supports` declaration check recognises (CSS Conditional Rules 4).
pub(super) const KNOWN: &[&str] = &[
    "align-items",
    "align-self",
    "aspect-ratio",
    "background",
    "background-attachment",
    "background-clip",
    "background-image",
    "background-origin",
    "background-position",
    "background-repeat",
    "background-size",
    "border",
    "border-collapse",
    "border-radius",
    "border-spacing",
    "box-shadow",
    "box-sizing",
    "caption-side",
    "column-count",
    "container-name",
    "container-type",
    "content",
    "cursor",
    "flex",
    "flex-direction",
    "flex-wrap",
    "font",
    "font-family",
    "font-size",
    "font-weight",
    "gap",
    "grid",
    "grid-area",
    "grid-auto-flow",
    "grid-column",
    "grid-gap",
    "grid-row",
    "grid-template",
    "grid-template-areas",
    "grid-template-columns",
    "grid-template-rows",
    "justify-content",
    "letter-spacing",
    "line-height",
    "list-style",
    "list-style-type",
    "margin",
    "margin-block",
    "margin-inline",
    "object-fit",
    "opacity",
    "outline",
    "outline-color",
    "outline-offset",
    "outline-style",
    "outline-width",
    "padding",
    "padding-block",
    "padding-inline",
    "text-overflow",
    "text-shadow",
    "transform",
    "transform-origin",
    "transition",
    "z-index",
];

/// Validates a value for a property with a dedicated keyword/value parser.
pub(super) fn keyword_value_supported(name: &str, value: &str) -> bool {
    match name {
        "position" => crate::Position::parse(value).is_some(),
        "float" => crate::Float::parse(value).is_some(),
        "clear" => crate::Clear::parse(value).is_some(),
        "visibility" => crate::Visibility::parse(value).is_some(),
        "color-scheme" => crate::media::ColorScheme::parse(value).is_some(),
        "overflow" => {
            let components: Vec<&str> = value.split_whitespace().collect();
            (1..=2).contains(&components.len())
                && components
                    .iter()
                    .all(|component| crate::Overflow::parse(component).is_some())
        }
        "white-space" => crate::WhiteSpace::parse(value).is_some(),
        "text-align" => crate::TextAlign::parse(value).is_some(),
        "text-transform" => crate::TextTransform::parse(value).is_some(),
        "font-style" => crate::FontStyle::parse(value).is_some(),
        "direction" => crate::Direction::parse(value).is_some(),
        "unicode-bidi" => crate::UnicodeBidi::parse(value).is_some(),
        "vertical-align" => crate::VerticalAlign::parse(value).is_some(),
        _ => false,
    }
}

/// Validates a value for a property this engine models, using the same parsers as the
/// cascade where available and a conservative syntactic check otherwise (#2329).
pub(super) fn known_value_supported(name: &str, value: &str) -> bool {
    match name {
        // Identifier-valued properties accept any custom name.
        "font-family"
        | "cursor"
        | "grid-area"
        | "grid-row"
        | "grid-column"
        | "container-name"
        | "grid-template-areas"
        | "transition-property"
        | "animation-name"
        | "will-change" => !value.is_empty(),
        "font-weight" => font_weight_supported(value),
        "aspect-ratio" => aspect_ratio_supported(value),
        "grid-template-columns"
        | "grid-template-rows"
        | "grid-auto-rows"
        | "grid-auto-columns"
        | "grid-template"
        | "grid" => grid_supported(value),
        "line-height" => {
            value.eq_ignore_ascii_case("normal")
                || crate::Length::parse(value, 16.0, 16.0).is_some()
                || value.parse::<f32>().is_ok()
        }
        "letter-spacing" | "word-spacing" => {
            value.eq_ignore_ascii_case("normal")
                || crate::Length::parse(value, 16.0, 16.0).is_some()
        }
        "font-size" => crate::Length::parse(value, 16.0, 16.0).is_some(),
        "opacity" => value.parse::<f32>().is_ok(),
        "z-index" => value.eq_ignore_ascii_case("auto") || value.parse::<i32>().is_ok(),
        "transform" => {
            value.eq_ignore_ascii_case("none")
                || crate::transform::Transform::parse(value).is_some()
        }
        "transform-origin" => {
            crate::transform_origin::TransformOrigin::parse(value, 16.0, 16.0).is_some()
        }
        "background-repeat" => crate::BackgroundRepeat::parse(value).is_some(),
        "background-clip" | "-webkit-background-clip" => {
            crate::BackgroundClip::parse(value).is_some()
        }
        "background-origin" => crate::BackgroundOrigin::parse(value).is_some(),
        "background-attachment" => crate::BackgroundAttachment::parse(value).is_some(),
        "background-position" => crate::BackgroundPosition::parse(value, 16.0, 16.0).is_some(),
        "background-size" => crate::BackgroundSize::parse(value, 16.0, 16.0).is_some(),
        "object-fit" => crate::ObjectFit::parse(value).is_some(),
        "text-overflow" => crate::TextOverflow::parse(value).is_some(),
        "caption-side" => crate::CaptionSide::parse(value).is_some(),
        "empty-cells" => crate::EmptyCells::parse(value).is_some(),
        "table-layout" => crate::TableLayout::parse(value).is_some(),
        "border-collapse" => crate::BorderCollapse::parse(value).is_some(),
        "box-sizing" => crate::BoxSizing::parse(value).is_some(),
        "box-shadow" => {
            value.eq_ignore_ascii_case("none")
                || crate::properties::parse_box_shadows(value, 16.0, 16.0, crate::Color::BLACK)
                    .is_some()
        }
        "text-shadow" => {
            value.eq_ignore_ascii_case("none")
                || crate::properties::parse_text_shadows(value, 16.0, 16.0, crate::Color::BLACK)
                    .is_some()
        }
        // CSS UI 4 §3: `outline-style: auto` is the UA focus ring this engine
        // paints as a solid ring; `-webkit-focus-ring-color` is accepted as an
        // `outline-color` spelling and resolved to `currentcolor`.
        "outline-style" => {
            value.eq_ignore_ascii_case("auto") || crate::BorderStyle::parse(value).is_some()
        }
        "outline-width" => {
            value.eq_ignore_ascii_case("auto")
                || crate::properties::parse_border_width(value, 16.0, 16.0).is_some()
        }
        "outline-color" => {
            crate::Color::parse(value).is_some()
                || value.eq_ignore_ascii_case("currentcolor")
                || value.eq_ignore_ascii_case("-webkit-focus-ring-color")
        }
        "outline-offset" => crate::Length::parse(value, 16.0, 16.0).is_some(),
        "content" => crate::Content::parse(value).is_some(),
        "list-style-type" => crate::ListStyleType::parse(value).is_some(),
        _ => generic_value_supported(value),
    }
}

pub(super) fn font_weight_supported(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "normal" | "bold" | "bolder" | "lighter")
        || lower
            .parse::<u16>()
            .is_ok_and(|weight| (1..=1000).contains(&weight))
}

pub(super) fn aspect_ratio_supported(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    if lower == "auto" {
        return true;
    }
    let mut parts = lower.split('/');
    let first = parts.next().unwrap_or("").trim();
    let second = parts.next().map(str::trim);
    if parts.next().is_some() {
        return false;
    }
    let positive = |part: &str| part.parse::<f32>().is_ok_and(|number| number > 0.0);
    match second {
        Some(second) => positive(first) && positive(second),
        None => positive(first),
    }
}

/// Grid tracks accept `none`, lengths/percentages, `fr`, intrinsic keywords and the
/// `minmax()`/`repeat()`/`fit-content()` functions. `subgrid`/`masonry` are not
/// implemented, so they are reported unsupported (CSS Conditional Rules 4 §3.1.1).
pub(super) fn grid_supported(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    if lower == "none" {
        return true;
    }
    if lower.contains("subgrid") || lower.contains("masonry") {
        return false;
    }
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut tokens = Vec::new();
    for (index, character) in lower.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            character if character.is_whitespace() && depth == 0 => {
                if start < index {
                    tokens.push(&lower[start..index]);
                }
                start = index + character.len_utf8();
            }
            _ => {}
        }
    }
    if start < lower.len() {
        tokens.push(&lower[start..]);
    }
    !tokens.is_empty() && tokens.iter().all(|token| grid_token_supported(token))
}

pub(super) fn grid_token_supported(token: &str) -> bool {
    let token = token.trim();
    if token.is_empty() {
        return false;
    }
    if matches!(token, "auto" | "min-content" | "max-content") {
        return true;
    }
    if let Some(number) = token.strip_suffix("fr") {
        return number.parse::<f32>().is_ok();
    }
    if [
        "minmax(",
        "repeat(",
        "fit-content(",
        "min(",
        "max(",
        "clamp(",
    ]
    .iter()
    .any(|prefix| token.starts_with(prefix))
    {
        return token.ends_with(')');
    }
    crate::Length::parse(token, 16.0, 16.0).is_some()
}

/// Conservative fallback: values carrying a number, function, colour or string are
/// accepted; a bare identifier is only accepted when it is a known CSS keyword.
pub(super) fn generic_value_supported(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    if lower.chars().any(|character| {
        character.is_ascii_digit()
            || matches!(
                character,
                '(' | ')' | '"' | '\'' | '#' | '%' | '/' | ',' | '.'
            )
    }) {
        return true;
    }
    lower
        .split_whitespace()
        .all(|token| IDENT_VALUE_KEYWORDS.contains(&token))
}

/// Bare identifiers that are valid values in at least one modelled property.
const IDENT_VALUE_KEYWORDS: &[&str] = &[
    "none",
    "auto",
    "normal",
    "bold",
    "italic",
    "oblique",
    "solid",
    "dashed",
    "dotted",
    "double",
    "groove",
    "ridge",
    "inset",
    "outset",
    "hidden",
    "visible",
    "collapse",
    "scroll",
    "clip",
    "currentcolor",
    "transparent",
    "inherit",
    "initial",
    "unset",
    "revert",
    "left",
    "right",
    "center",
    "top",
    "bottom",
    "start",
    "end",
    "justify",
    "cover",
    "contain",
    "no-repeat",
    "repeat",
    "repeat-x",
    "repeat-y",
    "space",
    "round",
    "nowrap",
    "pre",
    "pre-wrap",
    "pre-line",
    "wrap",
    "wrap-reverse",
    "row",
    "column",
    "row-reverse",
    "column-reverse",
    "stretch",
    "flex-start",
    "flex-end",
    "space-between",
    "space-around",
    "space-evenly",
    "baseline",
    "inline",
    "block",
    "inline-block",
    "grid",
    "inline-grid",
    "flex",
    "inline-flex",
    "contents",
    "table",
    "list-item",
    "pointer",
    "default",
    "border-box",
    "padding-box",
    "content-box",
    "text",
    "square",
    "disc",
    "circle",
];
