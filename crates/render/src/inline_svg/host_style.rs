//! Host style for an inline `<svg>`: the inherited `color` and the author's box.
//!
//! An inline `<svg>` is rasterized as a standalone SVG document, so the host element's
//! computed style is not in scope there. Two things have to cross the boundary:
//!
//! * the computed `color` — `fill="currentColor"` would otherwise resolve to the SVG
//!   document's default black (the "black square" bug on MDN/Google). It is returned as a
//!   presentation-attribute value that [`super::svg_markup`] injects into the serialized
//!   root `<svg>`;
//! * the author's box — `width`/`height`/margins/`display`. Those live on the `svg`
//!   *element*, so once the element becomes an `<img>` the rules that set them no longer
//!   match (defect 1 of `docs/REAL-SITE-VISUAL-AUDIT.md`). They are returned as inline
//!   declarations for the substitute; see [`super::css_declarations`] for what is carried
//!   and why only non-initial values are.
//!
//! Both come from one cascade **limited to the SVGs and their ancestors**, resolved while
//! the original SVG nodes are still in the tree so selectors see their real parents.
//!
//! The cascade uses `megi_css`'s public API. When the pipeline supplies its already-built
//! [`megi_css::StyleCollection`], that pool includes linked stylesheets and `@import`s
//! (fetched once by the resource loader, with the usual CSP/budget checks); otherwise this
//! module falls back to the UA stylesheet plus author `<style>` elements. CSS Variables 1
//! §3 substitutions (`color: var(--icon-color)`) are already applied by the cascade, and
//! CSS Color 4 §5 defines the resulting computed `color` as the value of `currentColor`.

use std::collections::HashMap;

use megi_core::{Document, NodeId};
use megi_css::{ComputedStyle, Origin};

/// Upper bound on author CSS text collected from `<style>` elements (defensive, non-fatal).
const MAX_STYLE_TEXT_BYTES: usize = 256 * 1024;
/// Upper bound on the number of `<style>` elements collected (defensive, non-fatal).
const MAX_STYLE_ELEMENTS: usize = 128;

/// What the synthetic `<img>` inherits from the inline `<svg>` it replaced.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct HostStyle {
    /// `#rrggbb[aa]` for the `color` presentation attribute of the serialized SVG, when the
    /// host's computed color is not the rasterizer's default.
    pub color: Option<String>,
    /// Inline declarations reproducing the author's box on the substitute element.
    pub declarations: String,
    /// CSS width in px, when the author sized the SVG only through CSS.
    ///
    /// The serialized fragment keeps the element's attributes; a `<svg>` with no `width`
    /// has no intrinsic size, so the rasterizer would pick its own viewport and the icon
    /// inside would come out absurdly small once the substitute `<img>` is stretched by
    /// the author box (SVG 2 §7.2, css-sizing 3 §5.1).
    pub width: Option<f32>,
    /// CSS height in px, when the author sized the SVG only through CSS.
    pub height: Option<f32>,
}

/// Longest prefix of `text` within `remaining` bytes that ends on a UTF-8 char boundary.
fn bounded_style_text(text: &str, remaining: usize) -> &str {
    if text.len() <= remaining {
        return text;
    }
    let mut end = remaining;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Resolves the host style of every inline SVG in `svg_ids`, keyed by node.
///
/// `collection` is the pipeline's cascade pool when available: it already contains external
/// stylesheets (`<link>`/`@import`) and inline declarations. Passing `None` keeps the
/// standalone fallback (UA stylesheet + `<style>` elements) for direct callers.
///
/// SVGs whose host style is entirely default are omitted, so an unstyled document keeps the
/// pre-transfer markup and an empty map costs no work downstream.
pub(super) fn resolve(
    document: &Document,
    svg_ids: &[NodeId],
    collection: Option<&megi_css::StyleCollection>,
) -> HashMap<NodeId, HostStyle> {
    if svg_ids.is_empty() {
        return HashMap::new();
    }
    let fallback;
    let collection = match collection {
        Some(collection) => collection,
        None => {
            fallback = standalone_collection(document);
            &fallback
        }
    };
    resolve_from_collection(document, svg_ids, collection)
}

/// UA stylesheet plus author `<style>` text, for callers without a cascade pool.
fn standalone_collection(document: &Document) -> megi_css::StyleCollection {
    let mut author_css = String::new();
    let mut style_elements = 0usize;
    for node_id in document.descendants(document.root()) {
        let Some(element) = document.node(node_id).as_element() else {
            continue;
        };
        if element.namespace != megi_core::Namespace::Html || element.local_name != "style" {
            continue;
        }
        style_elements += 1;
        if style_elements > MAX_STYLE_ELEMENTS {
            break;
        }
        for child in document.children(node_id) {
            let Some(text) = document.node(child).as_text() else {
                continue;
            };
            let remaining = MAX_STYLE_TEXT_BYTES.saturating_sub(author_css.len());
            author_css.push_str(bounded_style_text(&text, remaining));
            if author_css.len() >= MAX_STYLE_TEXT_BYTES {
                break;
            }
        }
        if author_css.len() >= MAX_STYLE_TEXT_BYTES {
            break;
        }
    }

    let mut collection = megi_css::create_user_agent_style_collection();
    if !author_css.is_empty() {
        collection.add_css(&author_css, Origin::Author);
    }
    collection
}

/// Extracts the host style of every SVG from any ready cascade collection.
fn resolve_from_collection(
    document: &Document,
    svg_ids: &[NodeId],
    collection: &megi_css::StyleCollection,
) -> HashMap<NodeId, HostStyle> {
    let styles = megi_css::resolve_styles_for_nodes_from_collection(document, collection, svg_ids);
    let initial = ComputedStyle::initial();
    let mut hosts = HashMap::with_capacity(svg_ids.len());
    for &svg_id in svg_ids {
        let declarations = styles.get(&svg_id).map_or_else(String::new, |style| {
            super::css_declarations::essential_declarations(style, &initial)
        });
        let color = inherited_color(document, svg_id, &styles);
        let width = styles
            .get(&svg_id)
            .and_then(|style| px_size(style.width, style.calc_lengths.width));
        let height = styles
            .get(&svg_id)
            .and_then(|style| px_size(style.height, style.calc_lengths.height));
        if declarations.is_empty() && color.is_none() && width.is_none() && height.is_none() {
            continue;
        }
        hosts.insert(
            svg_id,
            HostStyle {
                color,
                declarations,
                width,
                height,
            },
        );
    }
    hosts
}

/// A definite CSS size in px, ignoring `auto`, percentages and containing-block maths.
fn px_size(length: megi_css::Length, calc: Option<megi_css::CalcValue>) -> Option<f32> {
    if let Some(value) = calc {
        // A percentage component would need the containing block, which is not known here.
        return (value.percent == 0.0 && value.px > 0.0).then_some(value.px);
    }
    match length {
        megi_css::Length::Px(value) if value > 0.0 => Some(value),
        _ => None,
    }
}

/// The `color` the serialized SVG must carry, when it is not the rasterizer's default.
fn inherited_color(
    document: &Document,
    svg_id: NodeId,
    styles: &HashMap<NodeId, ComputedStyle>,
) -> Option<String> {
    // CSS `color` inherits from the parent box; the computed style already includes it.
    let parent = document.node(svg_id).parent?;
    let style = styles.get(&parent)?;
    // The default UA color is already the SVG rasterizer's default; avoid touching markup.
    if style.color == megi_css::Color::BLACK {
        return None;
    }
    // An author-specified `color` on the SVG itself outranks inherited values.
    if has_own_color(document, svg_id) {
        return None;
    }
    Some(format_color(style.color))
}

/// True when the SVG root explicitly declares `color` as an attribute or inline declaration.
fn has_own_color(document: &Document, svg_id: NodeId) -> bool {
    let Some(element) = document.node(svg_id).as_element() else {
        return true;
    };
    if element.get_attribute("color").is_some() {
        return true;
    }
    element
        .get_attribute("style")
        .is_some_and(|s| style_declares_color(&s))
}

/// Detects a `color:` declaration without matching `background-color:` or `currentColor`.
fn style_declares_color(style: &str) -> bool {
    let lower = style.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    for (index, _) in lower.match_indices("color") {
        if index > 0 {
            let previous = bytes[index - 1];
            if previous == b'-' || previous.is_ascii_alphanumeric() {
                continue;
            }
        }
        let mut cursor = index + "color".len();
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if bytes.get(cursor) == Some(&b':') {
            return true;
        }
    }
    false
}

/// Formats a CSS color as a hex presentation-attribute value understood by `megi_svg`.
fn format_color(color: megi_css::Color) -> String {
    if color.a == 255 {
        format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
    } else {
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            color.r, color.g, color.b, color.a
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use megi_core::NodeKind;

    /// A multibyte character starting exactly at the remaining-byte boundary must not panic.
    #[test]
    fn resolve_does_not_split_a_multibyte_character_at_the_style_byte_cap() {
        let mut document = Document::new();
        let html = document.create_element(megi_core::Namespace::Html, "html", Vec::new());
        assert!(document.append_child(document.root(), html));
        let svg = document.create_element(megi_core::Namespace::Svg, "svg", Vec::new());
        assert!(document.append_child(html, svg));
        let style = document.create_element(megi_core::Namespace::Html, "style", Vec::new());
        assert!(document.append_child(html, style));
        let filler = document.create_node(NodeKind::Text(
            "a".repeat(MAX_STYLE_TEXT_BYTES - 1)
                .encode_utf16()
                .collect(),
        ));
        assert!(document.append_child(style, filler));
        let accented = document.create_node(NodeKind::Text("é".encode_utf16().collect()));
        assert!(document.append_child(style, accented));

        let hosts = resolve(&document, &[svg], None);
        assert!(hosts.is_empty());
    }

    #[test]
    fn bounded_style_text_stops_before_a_split_multibyte_character() {
        let text = "aé";
        let bounded = bounded_style_text(text, 2);
        assert_eq!(bounded, "a");
        assert!(text.is_char_boundary(bounded.len()));
        assert_eq!(bounded_style_text("abcdef", 3), "abc");
    }

    #[test]
    fn bounded_style_text_keeps_text_that_fits_unchanged() {
        let text = "color: red; /* é */";
        assert_eq!(bounded_style_text(text, text.len()), text);
        assert_eq!(bounded_style_text(text, text.len() + 1), text);
    }
    #[test]
    fn truncated_inline_style_never_cuts_a_utf8_codepoint() {
        // The byte budget can end inside a multibyte character; a raw byte slice
        // would panic on a hostile document instead of degrading non-fatally.
        let prefix = "a{color:red}/*";
        let padding = "x".repeat(MAX_STYLE_TEXT_BYTES - prefix.len() - 3);
        let style_text = format!("{prefix}{padding}*/🦀");
        let html = format!(
            "<html><head><style>{style_text}</style></head><body><svg></svg></body></html>"
        );
        let document = megi_html::parse_document(&html, false);
        let svg_ids = document.get_elements_by_tag_name("svg");
        let hosts = resolve(&document, &svg_ids, None);
        assert!(hosts.is_empty() || hosts.len() == svg_ids.len());
    }

    /// The box of a styled inline `<svg>` reaches its host style through the real cascade.
    #[test]
    fn a_type_selector_box_is_resolved_for_the_svg_element() {
        let html = "<html><head><style>svg { width: 1em; height: 2em; margin-left: 3px }\
                    </style></head><body><svg></svg></body></html>";
        let document = megi_html::parse_document(html, false);
        let svg_ids = document.get_elements_by_tag_name("svg");
        let hosts = resolve(&document, &svg_ids, None);
        let host = hosts.get(&svg_ids[0]).expect("styled SVG has a host style");
        assert_eq!(
            host.declarations,
            "width: 16px;height: 32px;margin-left: 3px;"
        );
        assert_eq!(host.color, None);
    }

    /// Descendant selectors targeting an inline `<svg>` (e.g. mdBook's `.fa-svg svg`)
    /// must also resolve the box, otherwise the icon falls back to its intrinsic size.
    #[test]
    fn a_descendant_selector_box_is_resolved_for_the_svg_element() {
        let html = "<html><head><style>.fa-svg svg { width: 1em; height: 1em }</style></head>\
                    <body><span class=\"fa-svg\"><svg></svg></span></body></html>";
        let document = megi_html::parse_document(html, false);
        let svg_ids = document.get_elements_by_tag_name("svg");
        let hosts = resolve(&document, &svg_ids, None);
        let host = hosts.get(&svg_ids[0]).expect("styled SVG has a host style");
        assert_eq!(host.declarations, "width: 16px;height: 16px;");
        assert_eq!(host.color, None);
    }

    /// No author styling means no declarations: the substitute stays as it was.
    #[test]
    fn an_unstyled_svg_resolves_to_no_host_style() {
        let html = "<html><body><svg></svg></body></html>";
        let document = megi_html::parse_document(html, false);
        let svg_ids = document.get_elements_by_tag_name("svg");
        assert!(resolve(&document, &svg_ids, None).is_empty());
    }
}
