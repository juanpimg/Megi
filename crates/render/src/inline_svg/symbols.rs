//! Symbols and author boxes that travel with an inline `<svg>` fragment.
//!
//! Each top-level inline `<svg>` becomes its own `data:` URL and is rasterized alone, so
//! anything it references by `#id` has to be copied into it: SVG 2 §14.1 makes those
//! references document-scoped, not fragment-local.

use megi_core::Document;

/// Copies the symbols a fragment references but does not define.
///
/// SVG 2 §14.1 makes `#id` references document-scoped: a Bootstrap-style sprite
/// (`<svg width="0" height="0">` full of `<symbol>`) is referenced by `<use>` elements in
/// *other* SVGs. Each fragment is rasterized on its own, so the symbol has to travel with
/// the fragment; otherwise every icon renders as an empty box.
pub(super) fn inject(markup: &mut String, symbols: &std::collections::HashMap<String, String>) {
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
pub(super) fn document_symbols(document: &Document) -> std::collections::HashMap<String, String> {
    let mut symbols = std::collections::HashMap::new();
    for node_id in document.descendants(document.root()) {
        let Some(element) = document.node(node_id).as_element() else {
            continue;
        };
        // `<use href="#id">` resolves against SVG elements in the document; an HTML
        // element with an id cannot be a valid target and serializing its whole subtree
        // made this scan O(document bytes) on pages with large ids (IANA table: 100 ms).
        if element.namespace != megi_core::Namespace::Svg || element.local_name == "svg" {
            continue;
        }
        let Some(id) = element.attributes.iter().find(|a| a.local_name == "id") else {
            continue;
        };
        if symbols.contains_key(&id.value_str()) {
            continue;
        }
        let markup = megi_html::serialize_outer_html(document, node_id);
        if markup.len() <= super::MAX_INLINE_SVG_BYTES {
            symbols.insert(id.value_str(), markup);
        }
    }
    symbols
}

#[cfg(test)]
mod tests {
    use super::super::replace_inline_svgs;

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
            let value_str = source.value_str();
            let encoded = value_str.trim_start_matches("data:image/svg+xml;base64,");
            if let Ok(bytes) = megi_net::base64_decode(encoded) {
                let markup = String::from_utf8_lossy(&bytes).into_owned();
                if markup.contains("<use") {
                    return markup;
                }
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
    fn a_use_of_a_local_symbol_is_not_duplicated() {
        let markup = fragment(
            "<body><svg xmlns='http://www.w3.org/2000/svg' width='20' height='20'>\
             <symbol id='icon' viewBox='0 0 16 16'><path d='M0 0h16v16z'/></symbol>\
             <use href='#icon'/></svg></body>",
        );
        assert_eq!(markup.matches("<symbol").count(), 1, "{markup}");
    }
}
