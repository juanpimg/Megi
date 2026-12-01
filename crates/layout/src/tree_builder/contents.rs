//! `display: contents` flattening shared by the sequential and parallel box-tree
//! builders.
//!
//! CSS Display 3 §2.5: a `display: contents` element generates no box; its
//! children are hoisted into the parent box as if the element were removed. The
//! rule applies at every nesting level, so traversals must recurse rather than
//! flatten a single level.

use super::*;

/// Visits every box-generating child of `node_id` in tree order, recursing
/// through `display: contents` elements so their children are visited in place.
///
/// `visit` receives the node id and `contents_depth`, the number of flattened
/// `display: contents` ancestors it was hoisted through: the sequential builder
/// generates that node's box at `parent_depth + 1 + contents_depth`, and the
/// parallel builder must charge the same depth to stay identical.
///
/// `budget` bounds the number of nested `contents` levels that may be descended
/// into (the caller's remaining tree-build depth allowance), so a pathological
/// DOM cannot recurse past `MAX_TREE_BUILD_DEPTH`.
pub(super) fn visit_hoisted_children(
    doc: &Document,
    node_id: NodeId,
    styles: &HashMap<NodeId, ComputedStyle>,
    budget: usize,
    visit: &mut impl FnMut(NodeId, usize),
) {
    let mut child = doc.node(node_id).first_child;
    while let Some(child_id) = child {
        visit_hoisted_child(doc, child_id, styles, 0, budget, visit);
        child = doc.node(child_id).next_sibling;
    }
}

fn visit_hoisted_child(
    doc: &Document,
    node_id: NodeId,
    styles: &HashMap<NodeId, ComputedStyle>,
    contents_depth: usize,
    budget: usize,
    visit: &mut impl FnMut(NodeId, usize),
) {
    let is_contents = styles
        .get(&node_id)
        .is_some_and(|style| style.display == Display::Contents);
    if !is_contents {
        visit(node_id, contents_depth);
        return;
    }
    // A box built at this depth would be dropped by the depth guard anyway.
    if contents_depth >= budget {
        return;
    }
    let mut child = doc.node(node_id).first_child;
    while let Some(child_id) = child {
        visit_hoisted_child(doc, child_id, styles, contents_depth + 1, budget, visit);
        child = doc.node(child_id).next_sibling;
    }
}
