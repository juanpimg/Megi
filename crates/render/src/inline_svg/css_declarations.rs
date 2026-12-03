//! The `<img>` substitute inherits the *box* of the inline `<svg>` it replaces.
//!
//! Replacing the element changes which CSS rules match it: author rules that name the
//! `svg` element — a type selector (`svg { width: 1em }`), a descendant selector
//! (`.fa-svg svg`) or `svg.icon` — stop applying to the substitute, and the icon falls
//! back to the intrinsic size of the image (its `viewBox` in device pixels). That is
//! REAL-SITE-VISUAL-AUDIT defect 1: mdBook paints four 448×512 `viewBox` icons at
//! 320–640 px, hiding `<https://doc.rust-lang.org/book/>`.
//!
//! The cascade that resolves the host `color` (see [`super::host_style`]) already
//! computes the whole `ComputedStyle` of the real `<svg>` element before it is removed
//! from the tree, and type selectors do match SVG elements (Selectors 4 §6.2: non-HTML
//! elements match type selectors case-sensitively). So the box does not have to be
//! recomputed: the computed values are serialised here as inline declarations on the
//! substitute, where they outrank the `<img>` UA sheet and author `img` rules exactly
//! like the original declarations did (CSS Cascade 5 §6.5.2).
//!
//! Only values that differ from [`ComputedStyle::initial`] are emitted. The initial value
//! is what the substitute would compute on its own (`crates/css/src/user_agent` declares
//! no `img` box rules and no `svg` rules at all), so an SVG without author styling emits
//! nothing and its `<img>` stays byte-identical to the pre-transfer pipeline.
//!
//! Transferred (the properties that decide the box the icon paints into): `display`,
//! `width`/`height` and their `min-`/`max-` variants, the four margins, `aspect-ratio`,
//! `vertical-align`, `visibility` and `opacity`. Deliberately not transferred: `float`,
//! `position` and offsets, `transform`, `padding` and borders (they would have to be
//! re-laid-out against the substitute's own formatting context), and `fill`/`stroke`,
//! which the cascade does not compute at all — ink crosses the boundary through the
//! serialised markup and the inherited `color` (see [`super::host_style`]).

use megi_css::{ComputedStyle, Display, Length, VerticalAlign, Visibility};

/// Inline declarations that reproduce `style`'s box on the synthetic `<img>`.
///
/// `initial` is [`ComputedStyle::initial`] for the document being processed; passing it in
/// keeps the per-element path allocation-free (one baseline per document).
pub(super) fn essential_declarations(style: &ComputedStyle, initial: &ComputedStyle) -> String {
    let mut declarations = String::with_capacity(96);
    if style.display != initial.display {
        push(
            &mut declarations,
            "display",
            display_keyword(style.display).to_owned(),
        );
    }
    // CSS 2.2 §10.3/§10.6: a definite width/height (px, % or `calc()`) replaces the
    // intrinsic sizing of the replaced element; `auto` is the initial value and is skipped
    // by the comparison, so an unstyled SVG keeps its intrinsic size.
    if style.width != initial.width
        && let Some(text) = length_text(style.width)
    {
        push(&mut declarations, "width", text);
    }
    if style.height != initial.height
        && let Some(text) = length_text(style.height)
    {
        push(&mut declarations, "height", text);
    }
    // CSS 2.2 §10.4: min/max clamps the used box; both are `auto` initially.
    for (name, value, baseline) in [
        ("min-width", style.min_width, initial.min_width),
        ("max-width", style.max_width, initial.max_width),
        ("min-height", style.min_height, initial.min_height),
        ("max-height", style.max_height, initial.max_height),
    ] {
        if value != baseline
            && let Some(text) = length_text(value)
        {
            push(&mut declarations, name, text);
        }
    }
    // CSS 2.2 §10.3.3: `margin: auto` (horizontal centring) and non-zero margins both move
    // the painted icon; the initial value is `0` on every side.
    for (name, value, baseline) in [
        ("margin-top", style.margin.top, initial.margin.top),
        ("margin-right", style.margin.right, initial.margin.right),
        ("margin-bottom", style.margin.bottom, initial.margin.bottom),
        ("margin-left", style.margin.left, initial.margin.left),
    ] {
        if value != baseline
            && let Some(text) = length_text(value)
        {
            push(&mut declarations, name, text);
        }
    }
    // CSS Box Sizing 4 §5: `aspect-ratio` can override the intrinsic ratio the substitute
    // would otherwise take from the rasterized image.
    if style.aspect_ratio != initial.aspect_ratio
        && let Some(ratio) = style.aspect_ratio
        && ratio.ratio.is_finite()
        && ratio.ratio > 0.0
    {
        let text = format!("{}{}", if ratio.auto { "auto " } else { "" }, ratio.ratio);
        push(&mut declarations, "aspect-ratio", text);
    }
    // CSS 2.2 §10.8: `vertical-align` decides where the icon sits on its baseline.
    if style.vertical_align != initial.vertical_align
        && let Some(text) = vertical_align_text(style.vertical_align)
    {
        push(&mut declarations, "vertical-align", text);
    }
    // CSS 2.2 §11.2: `visibility` hides the icon without collapsing its box.
    if style.visibility != initial.visibility {
        let text = match style.visibility {
            Visibility::Visible => "visible",
            Visibility::Hidden => "hidden",
            Visibility::Collapse => "collapse",
        };
        push(&mut declarations, "visibility", text.to_owned());
    }
    // CSS Color 3 §3.2: `opacity` survives the replacement, so a faded icon stays faded.
    if style.opacity != initial.opacity && style.opacity.is_finite() {
        push(
            &mut declarations,
            "opacity",
            format!("{}", style.opacity.clamp(0.0, 1.0)),
        );
    }
    declarations
}

/// Appends `name: value;`, skipping empty/invalid values.
fn push(declarations: &mut String, name: &str, value: String) {
    declarations.push_str(name);
    declarations.push_str(": ");
    declarations.push_str(&value);
    declarations.push(';');
}

/// CSS text for a computed [`Length`], or `None` when it has no textual equivalent.
fn length_text(length: Length) -> Option<String> {
    match length {
        Length::Px(value) if value.is_finite() => Some(format!("{value}px")),
        Length::Percent(value) if value.is_finite() => Some(format!("{value}%")),
        Length::Auto => Some("auto".to_owned()),
        _ => None,
    }
}

/// The keyword form of a computed [`Display`] value (CSS Display 3 §2.7).
fn display_keyword(display: Display) -> &'static str {
    match display {
        Display::Inline => "inline",
        Display::Block => "block",
        Display::FlowRoot => "flow-root",
        Display::InlineBlock => "inline-block",
        Display::None => "none",
        Display::Flex => "flex",
        Display::Grid => "grid",
        Display::Contents => "contents",
        Display::ListItem => "list-item",
        Display::Table => "table",
        Display::InlineTable => "inline-table",
        Display::TableRowGroup => "table-row-group",
        Display::TableHeaderGroup => "table-header-group",
        Display::TableFooterGroup => "table-footer-group",
        Display::TableRow => "table-row",
        Display::TableColumnGroup => "table-column-group",
        Display::TableColumn => "table-column",
        Display::TableCell => "table-cell",
        Display::TableCaption => "table-caption",
    }
}

/// Keyword or `<length>` text for a computed [`VerticalAlign`] (CSS 2.2 §10.8.1).
fn vertical_align_text(align: VerticalAlign) -> Option<String> {
    let text = match align {
        VerticalAlign::Baseline => "baseline".to_owned(),
        VerticalAlign::Middle => "middle".to_owned(),
        VerticalAlign::Top => "top".to_owned(),
        VerticalAlign::Bottom => "bottom".to_owned(),
        VerticalAlign::Sub => "sub".to_owned(),
        VerticalAlign::Super => "super".to_owned(),
        VerticalAlign::TextTop => "text-top".to_owned(),
        VerticalAlign::TextBottom => "text-bottom".to_owned(),
        VerticalAlign::Length(value) if value.is_finite() => format!("{value}px"),
        VerticalAlign::Length(_) => return None,
    };
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn baseline() -> ComputedStyle {
        ComputedStyle::initial()
    }

    #[test]
    fn an_unstyled_svg_emits_nothing() {
        let initial = baseline();
        assert_eq!(essential_declarations(&initial, &initial), "");
    }

    #[test]
    fn width_and_height_survive_as_px_and_percent() {
        let initial = baseline();
        let mut style = baseline();
        style.width = Length::Px(16.0);
        style.height = Length::Percent(50.0);
        assert_eq!(
            essential_declarations(&style, &initial),
            "width: 16px;height: 50%;"
        );
    }

    #[test]
    fn margins_are_emitted_per_side_including_auto() {
        let initial = baseline();
        let mut style = baseline();
        style.margin.left = Length::Px(8.0);
        style.margin.right = Length::Auto;
        assert_eq!(
            essential_declarations(&style, &initial),
            "margin-right: auto;margin-left: 8px;"
        );
    }

    #[test]
    fn display_vertical_align_visibility_and_opacity_are_emitted() {
        let initial = baseline();
        let mut style = baseline();
        style.display = Display::Block;
        style.vertical_align = VerticalAlign::Middle;
        style.visibility = Visibility::Hidden;
        style.opacity = 0.5;
        assert_eq!(
            essential_declarations(&style, &initial),
            "display: block;vertical-align: middle;visibility: hidden;opacity: 0.5;"
        );
    }

    #[test]
    fn min_max_and_aspect_ratio_are_emitted() {
        let initial = baseline();
        let mut style = baseline();
        style.min_width = Length::Px(4.0);
        style.max_width = Length::Percent(100.0);
        style.aspect_ratio = Some(megi_css::AspectRatio {
            auto: false,
            ratio: 2.0,
        });
        assert_eq!(
            essential_declarations(&style, &initial),
            "min-width: 4px;max-width: 100%;aspect-ratio: 2;"
        );
    }

    #[test]
    fn non_finite_lengths_never_reach_the_style_attribute() {
        let initial = baseline();
        let mut style = baseline();
        style.width = Length::Px(f32::NAN);
        style.min_height = Length::Px(f32::INFINITY);
        style.vertical_align = VerticalAlign::Length(f32::NAN);
        style.aspect_ratio = Some(megi_css::AspectRatio {
            auto: true,
            ratio: f32::NAN,
        });
        assert_eq!(essential_declarations(&style, &initial), "");
    }

    #[test]
    fn opacity_is_clamped_to_the_css_range() {
        let initial = baseline();
        let mut style = baseline();
        style.opacity = 3.0;
        assert_eq!(essential_declarations(&style, &initial), "opacity: 1;");
    }
}
