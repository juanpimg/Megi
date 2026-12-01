//! WHATWG HTML §15.2: legacy presentational attributes mapped to CSS declarations.
//!
//! Kept in a sized submodule of `chunk1` so the cascade facade and this mapping both stay
//! under the architecture file-size cap.

#[allow(unused_imports)]
use super::*;
use crate::shorthand::expand_declarations;

/// WHATWG HTML §15.2: maps legacy presentational attributes to CSS declarations.
///
/// Only the hints needed for real-site parity are implemented: `bgcolor` on the legacy
/// colourable elements, `width` on `<table>`, cells and columns, and `cellspacing` /
/// `cellpadding` on `<table>`. Values are validated before being turned into CSS text, so
/// a hostile attribute cannot inject extra declarations.
pub(crate) fn presentational_declarations(doc: &Document, node_id: NodeId) -> Vec<Declaration> {
    let Some(element) = doc.node(node_id).as_element() else {
        return Vec::new();
    };
    if element.namespace != megi_core::Namespace::Html {
        return Vec::new();
    }
    let mut declarations = Vec::with_capacity(2);
    let colourable = matches!(
        element.local_name.as_str(),
        "body" | "table" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th"
    );
    if colourable
        && let Some(value) = element.get_attribute("bgcolor")
        && let Some(colour) = crate::properties::Color::parse(value)
    {
        // Canonical `#rrggbb` keeps the generated declaration independent of the
        // attribute spelling (`#abc`, named colours, ...).
        let css = format!(
            "background-color: #{:02x}{:02x}{:02x}",
            colour.r, colour.g, colour.b
        );
        declarations.extend(crate::parser::parse_list_of_declarations(&css));
    }
    // WHATWG HTML §15.3.7: `width` on a table, table cell or column box maps to the
    // `width` property. Cells matter for the automatic table layout: `<td width="25%">`
    // reserves a quarter of the table (§17.5.2.2).
    if matches!(
        element.local_name.as_str(),
        "table" | "td" | "th" | "col" | "colgroup"
    ) && let Some(value) = element.get_attribute("width")
        && let Some(css_value) = presentational_length(value)
    {
        let css = format!("width: {css_value}");
        declarations.extend(crate::parser::parse_list_of_declarations(&css));
    }
    // WHATWG HTML §15.2.3: `cellspacing` maps to `border-spacing` on the table box.
    if element.local_name == "table"
        && let Some(value) = element.get_attribute("cellspacing")
        && let Some(pixels) = presentational_pixels(value)
    {
        let css = format!("border-spacing: {pixels}px");
        declarations.extend(crate::parser::parse_list_of_declarations(&css));
    }
    // WHATWG HTML §15.2.4: `cellpadding` maps to `padding` on the `td`/`th` elements that
    // belong to the table. A cell resolves the hint against its *nearest* ancestor table,
    // so a nested table without the attribute keeps the UA padding.
    if matches!(element.local_name.as_str(), "td" | "th")
        && let Some(pixels) = cellpadding_from_ancestor_table(doc, node_id)
    {
        let css = format!("padding: {pixels}px");
        declarations.extend(expand_declarations(
            &crate::parser::parse_list_of_declarations(&css),
        ));
    }
    declarations
}

/// Accepts the legacy length forms of `width` (a number of pixels or a percentage).
fn presentational_length(value: &str) -> Option<String> {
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
fn presentational_pixels(value: &str) -> Option<f32> {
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
fn cellpadding_from_ancestor_table(doc: &Document, node_id: NodeId) -> Option<f32> {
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
                .and_then(presentational_pixels);
        }
    }
    None
}

/// Inserts presentational hints into the cascade winner map before inline styles.
///
/// The dedicated origin tier (between UA and user/author) makes author declarations and
/// `!important` win without touching specificity or inline-style ordering.
pub(crate) fn apply_presentational_hints<'a>(
    hints: &'a [Declaration],
    best: &mut HashMap<&'a str, MatchedDeclaration<'a>, FastBuildHasher>,
) {
    for (declaration_order, declaration) in hints.iter().enumerate() {
        let candidate = MatchedDeclaration {
            declaration,
            origin_importance: CascadeOriginImportance::PresentationalHint,
            layer_rank: UNLAYERED_LAYER,
            specificity: Specificity::new(0, 0, 0),
            source_order: 0,
            declaration_order: declaration_order as u32,
        };
        match best.entry(declaration.name.as_str()) {
            std::collections::hash_map::Entry::Occupied(mut occupied) => {
                if candidate > *occupied.get() {
                    occupied.insert(candidate);
                }
            }
            std::collections::hash_map::Entry::Vacant(vacant) => {
                vacant.insert(candidate);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentational_pixels_accepts_non_negative_numbers() {
        for (value, expected) in [
            ("0", 0.0),
            ("5", 5.0),
            (" 8 ", 8.0),
            ("5.5", 5.5),
            ("1e2", 100.0),
        ] {
            assert_eq!(presentational_pixels(value), Some(expected), "{value:?}");
        }
    }

    #[test]
    fn presentational_pixels_rejects_invalid_values() {
        for value in ["", "  ", "-1", "-0.5", "abc", "5px", "NaN", "inf", "0x10"] {
            assert_eq!(presentational_pixels(value), None, "{value:?}");
        }
        let too_long = "1".repeat(33);
        assert_eq!(presentational_pixels(&too_long), None);
    }
}
