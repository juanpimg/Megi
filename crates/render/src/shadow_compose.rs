//! Materializes the flattened tree after scripts run.
//!
//! WHATWG DOM §4.8.6 defines the flattened tree: a host element presents its
//! shadow tree, and a `<slot>` in a shadow tree presents its assigned nodes (or
//! its fallback content). Style resolution, layout and paint all walk regular
//! DOM children, so a shadow root attached by script would otherwise never be
//! rendered. This pass rewrites the document in place, deepest edges first, so
//! the flattened tree becomes the regular tree the rest of the pipeline reads.
//!
//! It only touches documents that actually host shadow roots, and the shadow
//! root bookkeeping is left as-is (the roots simply become unreachable from the
//! host). Known limits: no style encapsulation and no `::slotted()`.

use megi_core::{Document, NodeId};

/// Flattens every shadow tree into its host; returns how many nodes were
/// rewritten (0 when the document has no shadow roots).
pub(crate) fn flatten_shadow_trees(document: &mut Document) -> usize {
    if !document.has_shadow_roots() {
        return 0;
    }
    // Keep the distribution visible to selector matching after the trees are
    // materialized (`::slotted()`).
    document.record_slot_distribution();
    let mut edges: Vec<(NodeId, Vec<NodeId>)> = Vec::new();
    let mut shadow_slots: Vec<NodeId> = Vec::new();
    // Iterative: programmatically built documents can be arbitrarily deep.
    let mut stack = vec![document.root()];
    while let Some(node) = stack.pop() {
        if document.slot_name(node).is_some()
            && document
                .tree_root(node)
                .and_then(|root| document.shadow_host(root))
                .is_some()
        {
            shadow_slots.push(node);
        }
        let regular: Vec<NodeId> = document.children(node).collect();
        let composed = document.composed_children(node);
        if composed != regular {
            edges.push((node, composed));
        }
        stack.extend(regular);
        if let Some(root) = document.shadow_root(node) {
            stack.push(root);
        }
    }
    let rewritten = edges.len();
    // Edges were collected parents-first; reverse so a slot distributes its
    // light children before its host takes the slot's subtree.
    for (node, composed) in edges.into_iter().rev() {
        let current: Vec<NodeId> = document.children(node).collect();
        for child in current {
            if !composed.contains(&child) {
                document.detach(child);
            }
        }
        for child in composed {
            document.append_child(node, child);
        }
    }
    // A slot generates no box (its UA style is `display: contents`), so splice
    // its distributed children into the parent and drop the slot itself.
    // Deepest first: an inner slot's children land in its parent slot.
    shadow_slots.reverse();
    for slot in shadow_slots {
        let Some(parent) = document.node(slot).parent else {
            continue;
        };
        let children: Vec<NodeId> = document.children(slot).collect();
        for child in children {
            let _ = document.insert_before_child(parent, child, Some(slot));
        }
        document.detach(slot);
    }
    // The registry describes the pre-flattening tree; keeping it would make a
    // second pass (same document re-rendered) tear the materialized tree apart.
    document.clear_shadow_roots();
    rewritten
}

#[cfg(test)]
mod tests {
    use super::*;
    use megi_core::{Namespace, ShadowRootMode};

    fn element(document: &mut Document, tag: &str) -> NodeId {
        document.create_element(Namespace::Html, tag, Vec::new())
    }

    fn local_name(document: &Document, node: NodeId) -> String {
        document
            .node(node)
            .as_element()
            .map(|element| element.local_name.clone())
            .unwrap_or_default()
    }

    #[test]
    fn shadow_content_replaces_the_light_tree_after_flattening() {
        let mut doc = Document::new();
        let html = element(&mut doc, "html");
        doc.append_child(doc.root(), html);
        let host = element(&mut doc, "div");
        doc.append_child(html, host);
        let root = doc.attach_shadow(host, ShadowRootMode::Open).unwrap();
        let bold = element(&mut doc, "b");
        let slot = element(&mut doc, "slot");
        doc.append_child(root, bold);
        doc.append_child(root, slot);
        let slotted = element(&mut doc, "span");
        // Requests a slot nobody provides, so it is not distributed.
        let unassigned = doc.create_element(
            Namespace::Html,
            "i",
            vec![megi_core::Attribute::new("slot", "missing")],
        );
        doc.append_child(host, slotted);
        doc.append_child(host, unassigned);

        // One edge for the host and one for the slot.
        assert_eq!(flatten_shadow_trees(&mut doc), 2);
        let children: Vec<NodeId> = doc.children(host).collect();
        assert_eq!(children.len(), 2);
        assert_eq!(local_name(&doc, children[0]), "b");
        // The slot is transparent: its assigned node takes its place.
        assert_eq!(local_name(&doc, children[1]), "span");
        // Unassigned light children leave the rendered tree.
        assert!(!doc.descendants(doc.root()).any(|node| node == unassigned));
        // The distribution snapshot keeps ::slotted() matchable after flattening.
        assert_eq!(doc.slotted_slot(slotted), Some(slot));
        // The pass is idempotent: the registry was consumed.
        assert!(!doc.has_shadow_roots());
        assert_eq!(flatten_shadow_trees(&mut doc), 0);
        assert_eq!(doc.children(host).count(), 2);
    }

    #[test]
    fn documents_without_shadow_roots_are_untouched() {
        let mut doc = Document::new();
        let html = element(&mut doc, "html");
        doc.append_child(doc.root(), html);
        let span = element(&mut doc, "span");
        doc.append_child(html, span);
        assert_eq!(flatten_shadow_trees(&mut doc), 0);
        assert_eq!(doc.children(html).collect::<Vec<_>>(), vec![span]);
    }
}
