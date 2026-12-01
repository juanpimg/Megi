//! CSSOM §6.2: the *style attribute* is the storage of `element.style`.
//!
//! A declaration block reached through `element.style` has no separate state: the content
//! attribute `style` is parsed on every read (CSSOM §6.1 «update a style attribute» walks
//! the block on every change) and rewritten on every write with `set_attribute`, which is
//! what makes the cascade re-run (`crates/render/src/browser_host.rs` re-parses the
//! attribute after a script turn). Writes validate through the declaration parser so a
//! value can never smuggle a second declaration into the attribute.
//!
//! Source order is preserved: replacing an existing property keeps its position (the
//! reflected attribute keeps the order the page wrote), and a new property is appended.

use super::*;

/// Property names are ASCII case-insensitive except custom properties (CSSOM §6.1).
pub(super) fn same_property(left: &str, right: &str) -> bool {
    if left.starts_with("--") || right.starts_with("--") {
        left == right
    } else {
        left.eq_ignore_ascii_case(right)
    }
}

// ---------------------------------------------------------------------------
// Reflected `style` attribute
// ---------------------------------------------------------------------------

pub(super) fn inline_declarations(doc: &Document, node_id: NodeId) -> Vec<megi_css::Declaration> {
    doc.try_node(node_id)
        .and_then(|node| node.as_element())
        .and_then(|element| element.get_attribute("style"))
        .map(megi_css::parser::parse_list_of_declarations)
        .unwrap_or_default()
}

pub(super) fn serialize_declarations(declarations: &[megi_css::Declaration]) -> String {
    declarations
        .iter()
        .map(|declaration| {
            if declaration.important {
                format!(
                    "{}: {} !important;",
                    declaration.name, declaration.raw_value
                )
            } else {
                format!("{}: {};", declaration.name, declaration.raw_value)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn write_inline_declarations(
    doc: &mut Document,
    node_id: NodeId,
    declarations: &[megi_css::Declaration],
) -> Result<(), String> {
    let text = serialize_declarations(declarations);
    let element = doc
        .try_node_mut(node_id)
        .and_then(|node| node.as_element_mut())
        .ok_or_else(|| "node is not an element".to_string())?;
    element.set_attribute(DomAttribute::new("style", text), true);
    Ok(())
}

/// Parses `property: value` and returns the serialized value only when the text is exactly
/// one declaration for `property` without `!important` (that priority is reachable through
/// `setProperty` only). Everything else is dropped, so a value can never smuggle a second
/// declaration into the attribute. CSSOM §6.1 `setProperty`, step 4.
pub(super) fn parse_declaration(property: &str, value: &str) -> Option<String> {
    let text = format!("{property}: {value}");
    let declarations = megi_css::parser::parse_list_of_declarations(&text);
    let [declaration] = declarations.as_slice() else {
        return None;
    };
    if declaration.important || !same_property(&declaration.name, property) {
        return None;
    }
    let raw_value = declaration.raw_value.trim();
    (!raw_value.is_empty()).then(|| raw_value.to_string())
}

pub(super) fn inline_style_value(
    doc: &Document,
    node_id: NodeId,
    property: &str,
) -> Option<String> {
    inline_declarations(doc, node_id)
        .into_iter()
        .find(|declaration| same_property(&declaration.name, property))
        .map(|declaration| declaration.raw_value)
}

/// CSSOM §6.1 `setProperty`: an empty value removes the declaration, an invalid value is a
/// no-op, a valid one replaces it in place (the reflected attribute keeps its order).
pub(super) fn set_inline_style(
    doc: &mut Document,
    node_id: NodeId,
    property: &str,
    value: &str,
    important: bool,
) -> Result<(), String> {
    if value.trim().is_empty() {
        return remove_inline_style(doc, node_id, property);
    }
    let Some(raw_value) = parse_declaration(property, value.trim()) else {
        return Ok(());
    };
    let mut declarations = inline_declarations(doc, node_id);
    let name = if property.starts_with("--") {
        property.to_string()
    } else {
        property.to_ascii_lowercase()
    };
    declarations.retain(|declaration| !same_property(&declaration.name, &name));
    declarations.push(megi_css::Declaration {
        name,
        value: Vec::new(),
        important,
        raw_value,
    });
    write_inline_declarations(doc, node_id, &declarations)
}

pub(super) fn remove_inline_style(
    doc: &mut Document,
    node_id: NodeId,
    property: &str,
) -> Result<(), String> {
    let mut declarations = inline_declarations(doc, node_id);
    declarations.retain(|declaration| !same_property(&declaration.name, property));
    write_inline_declarations(doc, node_id, &declarations)
}
