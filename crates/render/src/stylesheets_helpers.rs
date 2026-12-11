//! DOM traversal helpers for stylesheet collection (split from
//! `stylesheets` for the per-file size cap).

use megi_core::{Document, Namespace, NodeId, NodeKind};

/// Returns the element payload for `node_id` when it is an HTML element.
pub(super) fn html_element(doc: &Document, node_id: NodeId) -> Option<&megi_core::ElementData> {
    doc.node(node_id)
        .as_element()
        .filter(|element| element.namespace == Namespace::Html)
}

/// Case-insensitive attribute lookup by local name in the null namespace.
pub(super) fn attr(element: &megi_core::ElementData, name: &str) -> Option<String> {
    element
        .attributes
        .iter()
        .find(|attribute| {
            attribute.namespace == Namespace::None
                && attribute.local_name.eq_ignore_ascii_case(name)
        })
        .map(|attribute| attribute.value_str())
}

/// Returns every node in document order (iterative pre-order traversal).
pub(super) fn nodes_in_document_order(doc: &Document) -> Vec<NodeId> {
    let mut order = Vec::new();
    let mut stack: Vec<NodeId> = Vec::new();
    let mut child = doc.node(doc.root()).first_child;
    let mut root_children = Vec::new();
    while let Some(node_id) = child {
        root_children.push(node_id);
        child = doc.node(node_id).next_sibling;
    }
    for node_id in root_children.into_iter().rev() {
        stack.push(node_id);
    }
    // Bound only by the arena size (cycle guard), not by an arbitrary 1024-node cap
    // that hid late `<style>`/`<base>` elements (#1214). The stylesheet-source cap
    // lives in `collect_stylesheets`.
    let max_nodes = doc.len();
    while let Some(node_id) = stack.pop() {
        if order.len() >= max_nodes {
            break;
        }
        order.push(node_id);
        let mut children = Vec::new();
        let mut child = doc.node(node_id).first_child;
        while let Some(child_id) = child {
            children.push(child_id);
            child = doc.node(child_id).next_sibling;
        }
        for child_id in children.into_iter().rev() {
            stack.push(child_id);
        }
    }
    order
}

/// Concatenated text descendants of `node_id` (used for `<style>` elements).
pub(super) fn text_content(doc: &Document, node_id: NodeId) -> String {
    let mut out = String::new();
    let mut stack: Vec<NodeId> = vec![node_id];
    while let Some(current) = stack.pop() {
        let node = doc.node(current);
        if let NodeKind::Text(text) = &node.kind {
            out.push_str(&String::from_utf16_lossy(text));
        }
        let mut children = Vec::new();
        let mut child = node.first_child;
        while let Some(child_id) = child {
            children.push(child_id);
            child = doc.node(child_id).next_sibling;
        }
        for child_id in children.into_iter().rev() {
            stack.push(child_id);
        }
    }
    out
}
