//! Inline `<svg>` pre-processing: serialize foreign-content SVG elements and replace them
//! with synthetic `<img src="data:image/svg+xml;base64,…">` elements (WP-5.11).
//!
//! The HTML parser inserts inline `<svg>` subtrees as SVG-namespace foreign content, which
//! the box tree/layout/paint pipeline cannot paint directly. Instead of teaching every
//! stage about SVG, this module runs **after scripts** (so script-mutated DOM is honored)
//! and **before style resolution/layout**:
//!
//! 1. every top-level inline `<svg>` (SVG namespace, not nested in another `<svg>`) is
//!    serialized with the HTML serializer plus a repaired `xmlns`/`xmlns:xlink` declaration;
//! 2. the markup is embedded as a `data:image/svg+xml;base64,…` URL and the node is replaced
//!    by an HTML `<img>` that keeps `class`, `id`, `style`, `width`, `height`, `alt`,
//!    `role`, `title`, `aria-*` and `data-*` attributes **plus the box the author's CSS gave
//!    the `svg` element** (`width`/`height`/`min-`/`max-`/margins/`display`/`vertical-align`,
//!    see [`css_declarations`]), because rules such as `svg { width: 1em }` or
//!    `.fa-svg svg { … }` stop matching the substitute element;
//! 3. the regular SVG image pipeline ([`crate::images`]) supplies the intrinsic size
//!    (`width`/`height`/`viewBox`, 300×150 default), the 16 Mpx raster cap, warnings and the
//!    `svgs_rendered` stat, exactly like `<img src="*.svg">`.
//!
//! ## Defensive limits (non-fatal)
//!
//! ## What the fragment keeps from the page
//!
//! The substitute is a standalone document, so it must carry two things the author only
//! expressed outside it: the `<symbol>` definitions a `<use href="#id">` points at
//! (SVG 2 §14.1 — references are document-scoped and each fragment is rasterized alone) and
//! the author box when the `<svg>` has no `viewBox`, because such a fragment has no
//! intrinsic size of its own (SVG 2 §7.2).
//!
//! ## Defensive limits (non-fatal), continued
//!
//! * at most [`DEFAULT_MAX_INLINE_SVGS`] inline SVGs per document by default (configurable
//!   with [`crate::RenderOptions::max_inline_svgs`]);
//! * at most [`MAX_INLINE_SVG_BYTES`] serialized bytes per SVG and
//!   [`MAX_TOTAL_INLINE_SVG_BYTES`] per document;
//! * at most [`MAX_INLINE_SVG_DEPTH`] nested nodes per SVG subtree.
//!
//! Anything over a limit produces a warning and leaves the original `<svg>` node untouched
//! (it becomes an empty box, like today), never an error/panic. A corrupt inline SVG is
//! replaced but its synthetic `<img>` fails during decoding: warning + placeholder, the rest
//! of the page still renders.
//!
//! ## Documented simplifications
//!
//! * CSS selectors that target SVG-internal elements do not reach the rasterized image;
//!   only the attributes copied to the synthetic `<img>` participate in CSS. The host's
//!   computed `color` **is** propagated into the root `<svg>` (see [`host_style`]), so
//!   `fill="currentColor"`/`stroke="currentColor"` paint with the inherited color. The
//!   resource stage passes its cascade collection here, so colors from `<link>` stylesheets,
//!   `@import`s and `var(--x)` substitutions are included.
//! * The author's box is transferred as a **snapshot** of the computed values at replacement
//!   time: state-dependent rules (`:hover`, `:focus`, `:checked`) do not re-apply to the
//!   substitute, and `float`, `position`, `transform`, `padding` and borders are not
//!   transferred at all (see [`css_declarations`]).
//! * In-SVG CSS/`<style>`, gradients/patterns, filters, `<text>`, animation and external
//!   references remain unsupported (svg crate limitations); links/`<a>` inside the SVG are
//!   lost (the synthetic image is not interactive). Rules targeting SVG-internal nodes still
//!   do not reach the rasterized image; only the host's computed `color` crosses the boundary.
//! * The rasterized intrinsic size may be fractional; it is rounded up by <1 CSS px.

mod css_declarations;
mod host_style;

use megi_core::{Attribute, Document, Namespace, NodeId};

/// Default maximum number of inline SVG elements converted per document
/// (`RenderOptions::max_inline_svgs`). Independent of the `<img>` budget (`max_images`):
/// synthetic replacements are an internal detail and must not starve real page images (#2250).
pub const DEFAULT_MAX_INLINE_SVGS: usize = 256;
/// Maximum serialized SVG markup accepted for a single inline SVG (1 MiB).
pub const MAX_INLINE_SVG_BYTES: usize = 1024 * 1024;
/// Maximum serialized SVG markup accepted per document (8 MiB).
pub const MAX_TOTAL_INLINE_SVG_BYTES: usize = 8 * 1024 * 1024;
/// Maximum nested DOM depth of one inline SVG subtree.
pub const MAX_INLINE_SVG_DEPTH: usize = 256;
/// Maximum number of DOM nodes in one inline SVG subtree (breadth bomb guard: the byte cap
/// alone is checked after serialization, which would allocate the whole string first).
pub const MAX_INLINE_SVG_NODES: usize = 4096;
/// Marker on synthetic `<img>` elements so the image stage can distinguish them from page
/// spacers: their `data:` URL costs no connection and decode failures must still warn.
pub(crate) const INLINE_SVG_MARKER: &str = "data-megi-inline-svg";

/// Outcome of the inline-SVG pre-processing pass.
#[derive(Default)]
pub struct InlineSvgReport {
    /// Inline SVGs replaced by synthetic `<img>` elements.
    pub replaced: usize,
    /// Inline SVGs left untouched because a defensive limit fired.
    pub skipped: usize,
    /// Serialized SVG markup bytes embedded as data URLs.
    pub serialized_bytes: usize,
    /// Non-fatal warnings (limits).
    pub warnings: Vec<String>,
}

/// Attributes copied from the inline `<svg>` to the synthetic `<img>`.
const COPIED_ATTRIBUTES: [&str; 9] = [
    "class",
    "id",
    "style",
    "width",
    "height",
    "alt",
    "role",
    "title",
    "aria-label",
];

/// Replaces inline `<svg>` elements with synthetic `<img>` data URLs.
///
/// `max_inline_svgs` is the document's inline-SVG replacement budget
/// (`RenderOptions::max_inline_svgs`). It is **independent** of the image loader's
/// `max_images` budget: synthetic replacements are internal nodes, not page images, so
/// they must not consume (and starve) the real-image budget (#2250). The elements beyond
/// the cap are counted as `skipped` with one warning instead of being reported as replaced.
///
/// `styles` is the pipeline's cascade collection (linked sheets, `@import`s and custom
/// properties). It feeds the inherited `color`; `None` keeps the standalone UA + `<style>`
/// fallback for direct callers.
pub fn replace_inline_svgs(
    document: &mut Document,
    max_inline_svgs: usize,
    styles: Option<&megi_css::StyleCollection>,
) -> InlineSvgReport {
    let mut report = InlineSvgReport {
        replaced: 0,
        skipped: 0,
        serialized_bytes: 0,
        warnings: Vec::new(),
    };
    let candidates = collect_inline_svgs(document);
    let candidate_count = candidates.len();
    // Resolve host styles (inherited `color` and the author's box) while the original SVG
    // nodes are still in the tree, before replacement, so the CSS cascade sees their real
    // parents and their type/descendant selectors still match.
    let host_styles = host_style::resolve(document, &candidates, styles);
    // Symbols live in the document, not in the fragment: `<use href="#icon">` in one SVG
    // points at a `<symbol>` of the sprite in another (SVG 2 §14.1).
    let symbols = document_symbols(document);
    let cap = max_inline_svgs;
    let mut total_bytes = 0usize;
    let mut limit_warned = false;
    for (index, node_id) in candidates.into_iter().enumerate() {
        if report.replaced >= cap {
            report.skipped += 1;
            if !limit_warned {
                report.warnings.push(format!(
                    "page has more than {cap} inline <svg> elements (cap); the remaining ones are left untouched"
                ));
                limit_warned = true;
            }
            continue;
        }
        if document.node(node_id).parent.is_none() {
            report.skipped += 1;
            continue;
        }
        if inline_svg_depth(document, node_id) > MAX_INLINE_SVG_DEPTH {
            report.skipped += 1;
            report.warnings.push(format!(
                "inline <svg> #{} left untouched: subtree depth exceeds {MAX_INLINE_SVG_DEPTH}",
                index + 1
            ));
            continue;
        }
        if inline_svg_node_count(document, node_id) > MAX_INLINE_SVG_NODES {
            report.skipped += 1;
            report.warnings.push(format!(
                "inline <svg> #{} left untouched: subtree exceeds {MAX_INLINE_SVG_NODES} nodes",
                index + 1
            ));
            continue;
        }
        let host = host_styles.get(&node_id);
        let markup = svg_markup(document, node_id, host, &symbols);
        if markup.len() > MAX_INLINE_SVG_BYTES {
            report.skipped += 1;
            report.warnings.push(format!(
                "inline <svg> #{} left untouched: serialized markup ({} bytes) exceeds {MAX_INLINE_SVG_BYTES} bytes",
                index + 1,
                markup.len()
            ));
            continue;
        }
        if total_bytes + markup.len() > MAX_TOTAL_INLINE_SVG_BYTES {
            report.skipped += candidate_count - index;
            report.warnings.push(format!(
                "inline <svg> #{} left untouched: total serialized SVG markup exceeds {MAX_TOTAL_INLINE_SVG_BYTES} bytes",
                index + 1
            ));
            break;
        }
        total_bytes += markup.len();
        let data_url = format!(
            "data:image/svg+xml;base64,{}",
            megi_net::base64_encode(markup.as_bytes())
        );
        let attributes = synthetic_img_attributes(
            document,
            node_id,
            &data_url,
            host.map(|host| host.declarations.as_str()),
        );
        let image_id = document.create_element(Namespace::Html, "img", attributes);
        if !document.insert_before(node_id, image_id) {
            document.remove_subtree(image_id);
            report.skipped += 1;
            continue;
        }
        document.remove_subtree(node_id);
        report.replaced += 1;
        report.serialized_bytes += markup.len();
    }
    report
}

/// Collects top-level inline SVGs (SVG namespace, not nested inside another `<svg>`).
fn collect_inline_svgs(document: &Document) -> Vec<NodeId> {
    let mut candidates = Vec::new();
    for node_id in document.descendants(document.root()) {
        let Some(element) = document.node(node_id).as_element() else {
            continue;
        };
        if element.namespace != Namespace::Svg || element.local_name != "svg" {
            continue;
        }
        let nested = document.ancestors(node_id).any(|ancestor| {
            document
                .node(ancestor)
                .as_element()
                .is_some_and(|el| el.namespace == Namespace::Svg)
        });
        if !nested {
            candidates.push(node_id);
        }
    }
    candidates
}

/// Number of DOM nodes in the subtree rooted at `root_id`, stopping one past the cap.
fn inline_svg_node_count(document: &Document, root_id: NodeId) -> usize {
    let mut count = 0usize;
    let mut stack = vec![root_id];
    while let Some(node_id) = stack.pop() {
        count += 1;
        if count > MAX_INLINE_SVG_NODES {
            break;
        }
        let mut child = document.try_node(node_id).and_then(|node| node.first_child);
        while let Some(child_id) = child {
            stack.push(child_id);
            child = document
                .try_node(child_id)
                .and_then(|node| node.next_sibling);
        }
    }
    count
}

/// Iterative maximum nesting depth of the subtree rooted at `root_id`.
fn inline_svg_depth(document: &Document, root_id: NodeId) -> usize {
    let mut maximum = 0usize;
    let mut stack = vec![(root_id, 0usize)];
    while let Some((node_id, depth)) = stack.pop() {
        maximum = maximum.max(depth);
        for child in document.children(node_id) {
            stack.push((child, depth + 1));
        }
    }
    maximum
}

/// Serializes the inline SVG to standalone SVG markup (repairing `xmlns` declarations and
/// injecting the inherited `color` when the author did not declare one on the SVG root).
fn svg_markup(
    document: &Document,
    node_id: NodeId,
    host: Option<&host_style::HostStyle>,
    symbols: &std::collections::HashMap<String, String>,
) -> String {
    let serialized = megi_html::serialize_outer_html(document, node_id);
    let element = document.node(node_id).as_element();
    let has_xmlns = element.is_some_and(|el| {
        el.attributes
            .iter()
            .any(|attribute| attribute.local_name == "xmlns")
    });
    let has_xlink = element.is_some_and(|el| {
        el.attributes
            .iter()
            .any(|attribute| attribute.local_name == "xlink")
    });
    if !serialized.starts_with("<svg") {
        return serialized;
    }
    let mut markup = String::with_capacity(serialized.len() + 128);
    markup.push_str("<svg");
    // A `<svg>` sized only by CSS has no intrinsic size; carry the author box so the
    // fragment rasterizes at the size the page will stretch it to. Only without a
    // `viewBox`: with one, the intrinsic rasterization followed by the box stretch is
    // already the right mapping, and forcing the box would rescale the content instead.
    let scalable = element.is_some_and(|el| el.get_attribute("viewBox").is_none());
    let missing =
        |name: &str| scalable && element.is_some_and(|el| el.get_attribute(name).is_none());
    if missing("width")
        && let Some(width) = host.and_then(|host| host.width)
    {
        markup.push_str(&format!(" width=\"{width}\""));
    }
    if missing("height")
        && let Some(height) = host.and_then(|host| host.height)
    {
        markup.push_str(&format!(" height=\"{height}\""));
    }
    if let Some(color) = host.and_then(|host| host.color.as_deref()) {
        markup.push_str(" color=\"");
        markup.push_str(color);
        markup.push('"');
    }
    if !has_xmlns {
        markup.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
    }
    if !has_xlink {
        markup.push_str(" xmlns:xlink=\"http://www.w3.org/1999/xlink\"");
    }
    markup.push_str(&serialized[4..]);
    inject_document_symbols(&mut markup, symbols);
    markup
}

/// Copies the symbols a fragment references but does not define.
///
/// SVG 2 §14.1 makes `#id` references document-scoped: a Bootstrap-style sprite
/// (`<svg width="0" height="0">` full of `<symbol>`) is referenced by `<use>` elements in
/// *other* SVGs. Each fragment is rasterized on its own, so the symbol has to travel with
/// the fragment; otherwise every icon renders as an empty box.
fn inject_document_symbols(
    markup: &mut String,
    symbols: &std::collections::HashMap<String, String>,
) {
    if symbols.is_empty() || !markup.contains("<use") {
        return;
    }
    let referenced = referenced_ids(markup);
    if referenced.is_empty() {
        return;
    }
    let defined = defined_ids(markup);
    let missing: Vec<&String> = referenced
        .iter()
        .filter(|id| !defined.contains(*id))
        .collect();
    if missing.is_empty() {
        return;
    }
    let Some(open_end) = markup.find('>') else {
        return;
    };
    let mut defs = String::from("<defs>");
    for id in missing {
        if let Some(symbol) = symbols.get(id.as_str()) {
            defs.push_str(symbol);
        }
    }
    defs.push_str("</defs>");
    markup.insert_str(open_end + 1, &defs);
}

/// Every `#id` a fragment points at through `href` or `xlink:href`.
fn referenced_ids(markup: &str) -> Vec<String> {
    let bytes = markup.as_bytes();
    let mut ids = Vec::new();
    let mut index = 0usize;
    while let Some(found) = markup[index..].find("href") {
        let at = index + found;
        index = at + 4;
        // Only attributes, not text: the character before must be whitespace or a quote.
        if at > 0 && !matches!(bytes[at - 1], b' ' | b'\t' | b'\n' | b'\r' | b'"' | b'\'') {
            continue;
        }
        let mut cursor = index;
        while cursor < bytes.len() && matches!(bytes[cursor], b' ') {
            cursor += 1;
        }
        if cursor >= bytes.len() || bytes[cursor] != b'=' {
            continue;
        }
        cursor += 1;
        while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'"' | b'\'') {
            cursor += 1;
        }
        if cursor < bytes.len() && bytes[cursor] == b'#' {
            let start = cursor + 1;
            let mut end = start;
            while end < bytes.len() && !matches!(bytes[end], b'"' | b'\'' | b'>' | b' ') {
                end += 1;
            }
            if end > start {
                ids.push(markup[start..end].to_owned());
            }
        }
    }
    ids
}

/// Every `id` the fragment itself declares.
fn defined_ids(markup: &str) -> std::collections::HashSet<String> {
    let mut ids = std::collections::HashSet::new();
    let mut index = 0usize;
    while let Some(found) = markup[index..].find("id=\"") {
        let start = index + found + 4;
        let Some(len) = markup[start..].find('"') else {
            break;
        };
        ids.insert(markup[start..start + len].to_owned());
        index = start + len;
    }
    ids
}

/// Serialized markup of every element the document gives an `id`, for `<use>` resolution.
fn document_symbols(document: &Document) -> std::collections::HashMap<String, String> {
    let mut symbols = std::collections::HashMap::new();
    for node_id in document.descendants(document.root()) {
        let Some(element) = document.node(node_id).as_element() else {
            continue;
        };
        if element.local_name == "svg" {
            continue;
        }
        let Some(id) = element.attributes.iter().find(|a| a.local_name == "id") else {
            continue;
        };
        if symbols.contains_key(&id.value) {
            continue;
        }
        let markup = megi_html::serialize_outer_html(document, node_id);
        if markup.len() <= MAX_INLINE_SVG_BYTES {
            symbols.insert(id.value.clone(), markup);
        }
    }
    symbols
}

/// Attributes of the synthetic `<img>`: `src`, the relevant presentation/identity ones and
/// the author's box (`box_declarations`, already formatted as inline declarations).
fn synthetic_img_attributes(
    document: &Document,
    svg_id: NodeId,
    data_url: &str,
    box_declarations: Option<&str>,
) -> Vec<Attribute> {
    let mut attributes = Vec::with_capacity(COPIED_ATTRIBUTES.len() + 4);
    for &name in &COPIED_ATTRIBUTES {
        if name == "style" {
            // The author's inline declarations come first and the transferred box after
            // them: the computed values are the winning ones anyway, and a later duplicate
            // keeps the winner (CSS Cascade 5 §6.4).
            if let Some(attribute) = style_attribute(document, svg_id, box_declarations) {
                attributes.push(attribute);
            }
            continue;
        }
        if let Some(value) = document
            .node(svg_id)
            .as_element()
            .and_then(|element| element.get_attribute(name))
        {
            attributes.push(Attribute::new(name.to_owned(), value.to_owned()));
        }
    }
    if let Some(element) = document.node(svg_id).as_element() {
        for attribute in &element.attributes {
            let name = attribute.local_name.as_str();
            if name.starts_with("aria-") || name.starts_with("data-") {
                attributes.push(Attribute::new(name.to_owned(), attribute.value.clone()));
            }
        }
    }
    attributes.push(Attribute::new("src", data_url.to_owned()));
    attributes.push(Attribute::new(INLINE_SVG_MARKER.to_owned(), "1".to_owned()));
    attributes
}

/// The `style` attribute of the synthetic `<img>`: the SVG's own declarations followed by
/// the box the cascade computed for it, or `None` when neither exists.
fn style_attribute(
    document: &Document,
    svg_id: NodeId,
    box_declarations: Option<&str>,
) -> Option<Attribute> {
    let author = document
        .node(svg_id)
        .as_element()
        .and_then(|element| element.get_attribute("style"))
        .unwrap_or("");
    let declarations = box_declarations.unwrap_or("");
    match (author.is_empty(), declarations.is_empty()) {
        (true, true) => None,
        (false, true) => Some(Attribute::new("style", author.to_owned())),
        (true, false) => Some(Attribute::new("style", declarations.to_owned())),
        (false, false) => Some(Attribute::new("style", format!("{author};{declarations}"))),
    }
}

#[cfg(test)]
mod symbol_tests {
    use super::*;

    fn fragment(html: &str) -> String {
        let mut document = megi_html::parse_document(html, false);
        replace_inline_svgs(&mut document, 64, None);
        for node in document.descendants(document.root()) {
            let Some(element) = document.node(node).as_element() else {
                continue;
            };
            if element.local_name != "img" {
                continue;
            }
            let Some(source) = element.attributes.iter().find(|a| a.local_name == "src") else {
                continue;
            };
            let encoded = source
                .value
                .trim_start_matches("data:image/svg+xml;base64,");
            if let Ok(bytes) = megi_net::base64_decode(encoded) {
                return String::from_utf8_lossy(&bytes).into_owned();
            }
        }
        String::new()
    }

    #[test]
    fn a_use_carries_the_symbol_from_another_svg() {
        let markup = fragment(
            "<body><svg xmlns='http://www.w3.org/2000/svg' width='0' height='0'>\
             <symbol id='icon' viewBox='0 0 16 16'><path d='M0 0h16v16z'/></symbol></svg>\
             <svg xmlns='http://www.w3.org/2000/svg' width='20' height='20'>\
             <use href='#icon'/></svg></body>",
        );
        assert!(
            markup.contains("<symbol id=\"icon\""),
            "the symbol must travel with the fragment: {markup}"
        );
    }

    #[test]
    fn a_svg_sized_only_by_css_carries_the_author_box() {
        let markup = fragment(
            "<head><style>.icon{width:40px;height:32px}</style></head><body>\
             <svg class='icon' xmlns='http://www.w3.org/2000/svg'>\
             <path d='M0 0h16v16z'/></svg></body>",
        );
        assert!(
            markup.contains("width=\"40\"") && markup.contains("height=\"32\""),
            "a CSS-sized svg must rasterize at the author box: {markup}"
        );
    }

    #[test]
    fn a_use_of_a_local_symbol_is_not_duplicated() {
        let markup = fragment(
            "<body><svg xmlns='http://www.w3.org/2000/svg' width='20' height='20'>\
             <symbol id='icon' viewBox='0 0 16 16'><path d='M0 0h16v16z'/></symbol>\
             <use href='#icon'/></svg></body>",
        );
        assert_eq!(markup.matches("<symbol").count(), 1, "{markup}");
    }
}
