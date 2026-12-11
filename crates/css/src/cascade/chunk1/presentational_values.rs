//! Value parsers for the legacy presentational attributes (WHATWG HTML §15.3.3).

use megi_core::{Document, NodeId};

/// Maps the legacy `align` attribute of table parts to its `text-align` keyword.
///
/// WHATWG HTML §15.3.3 defines only `left`, `right`, `center` and `justify` (ASCII
/// case-insensitive); missing/unknown values produce no declaration, so the UA or author
/// alignment applies. The value is validated (and bounded) before being echoed into CSS
/// text, so the attribute cannot inject extra declarations.
pub(super) fn presentational_align(value: &str) -> Option<&'static str> {
    let value = value.trim();
    // `justify` is the longest keyword (seven bytes); reject hostile values before
    // allocating the lowercased copy.
    if value.len() > 7 {
        return None;
    }
    match value.to_ascii_lowercase().as_str() {
        "left" => Some("left"),
        "right" => Some("right"),
        "center" => Some("center"),
        "justify" => Some("justify"),
        _ => None,
    }
}

/// Returns the `text-align` keyword of the nearest ancestor row or row group carrying a
/// valid `align` attribute.
///
/// WHATWG HTML §15.3.3: the hint belongs to the element that carries the attribute; a
/// browser reaches its cells through CSS inheritance, while Megi resolves hints per node,
/// so the cell resolves the ancestor hint explicitly. The walk stops at the enclosing
/// `<table>`: a nested table is a different table and keeps its own alignment.
pub(super) fn cell_align_from_ancestor_row(
    doc: &Document,
    node_id: NodeId,
) -> Option<&'static str> {
    for ancestor in doc.ancestors(node_id) {
        let Some(node) = doc.try_node(ancestor) else {
            continue;
        };
        let Some(element) = node.as_element() else {
            continue;
        };
        if element.namespace != megi_core::Namespace::Html {
            continue;
        }
        match element.local_name.as_str() {
            "tr" | "thead" | "tbody" | "tfoot" => {
                if let Some(align) = element
                    .get_attribute("align")
                    .and_then(|v| presentational_align(&v))
                {
                    return Some(align);
                }
            }
            // Cells only inherit the hint from the table they belong to.
            "table" => return None,
            _ => {}
        }
    }
    None
}

/// Accepts the legacy length forms of `width` (a number of pixels or a percentage).
pub(super) fn presentational_length(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 32 {
        return None;
    }
    let (number, suffix) = match value.strip_suffix('%') {
        Some(number) => (number, "%"),
        None => (value, "px"),
    };
    let parsed: f32 = number.parse().ok()?;
    if !parsed.is_finite() || parsed < 0.0 {
        return None;
    }
    Some(format!("{number}{suffix}"))
}

/// Parses a legacy non-negative pixel length (`cellspacing` / `cellpadding`).
///
/// HTML §15.2.3 restricts both attributes to non-negative integers, but real pages also
/// carry fractional values; accept any finite non-negative number and reject everything
/// else so the UA defaults apply. The attribute is not echoed back into CSS text, so the
/// formatting cannot be abused to inject declarations.
pub(super) fn presentational_pixels(value: &str) -> Option<f32> {
    let value = value.trim();
    if value.is_empty() || value.len() > 32 {
        return None;
    }
    let parsed: f32 = value.parse().ok()?;
    if !parsed.is_finite() || parsed < 0.0 {
        return None;
    }
    Some(parsed)
}

/// Returns the `cellpadding` of the nearest ancestor `<table>`, if any.
///
/// WHATWG HTML §15.2.4: the attribute applies to the cells that belong to the table. A
/// nested table is a different table, so its cells keep the UA padding instead of
/// inheriting the outer attribute.
pub(super) fn cellpadding_from_ancestor_table(doc: &Document, node_id: NodeId) -> Option<f32> {
    for ancestor in doc.ancestors(node_id) {
        let Some(node) = doc.try_node(ancestor) else {
            continue;
        };
        let Some(element) = node.as_element() else {
            continue;
        };
        if element.namespace == megi_core::Namespace::Html && element.local_name == "table" {
            return element
                .get_attribute("cellpadding")
                .and_then(|v| presentational_pixels(&v));
        }
    }
    None
}
