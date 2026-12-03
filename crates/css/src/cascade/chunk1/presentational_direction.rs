//! `dir`-related presentational hints (WHATWG HTML §3.2.6.5, §15.3.3).

use megi_core::{Document, NodeId};

/// HTML §3.2.6.5: direction of the first strong character in `node_id`'s content.
///
/// Subtrees that set their own `dir`, `<bdi>` elements and non-rendered or foreign
/// content (script/style/template/textarea/svg/math) do not contribute, matching the
/// "auto" directionality algorithm.
pub(super) fn auto_direction(doc: &Document, node_id: NodeId) -> Option<&'static str> {
    let mut stack: Vec<NodeId> = doc.children(node_id).collect();
    stack.reverse();
    while let Some(id) = stack.pop() {
        let Some(node) = doc.try_node(id) else {
            continue;
        };
        if let Some(text) = node.as_text() {
            if let Some(direction) = text.chars().find_map(strong_direction) {
                return Some(direction);
            }
            continue;
        }
        let Some(element) = node.as_element() else {
            continue;
        };
        let name = element.local_name.as_str();
        let skip = element.get_attribute("dir").is_some()
            || matches!(
                name,
                "bdi" | "script" | "style" | "template" | "textarea" | "svg" | "math"
            );
        if skip {
            continue;
        }
        let children: Vec<NodeId> = doc.children(id).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    None
}

/// UAX #9 strong classes `R`/`AL` (RTL) and `L` (LTR); digits and marks are skipped.
pub(super) fn strong_direction(ch: char) -> Option<&'static str> {
    let code = ch as u32;
    let arabic_digit = matches!(code, 0x0660..=0x0669 | 0x06F0..=0x06F9);
    if !arabic_digit
        && ch.is_alphabetic()
        && matches!(code, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
    {
        return Some("rtl");
    }
    if ch.is_alphabetic() {
        return Some("ltr");
    }
    None
}
