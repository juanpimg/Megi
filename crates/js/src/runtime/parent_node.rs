use super::*;

// ---------------------------------------------------------------------------
// Tree traversal: ParentNode (§4.2.6), NonDocumentTypeChildNode (§4.2.7), parentElement (§4.4)
// ---------------------------------------------------------------------------

/// Hard bound on the sibling and parent walks (same guard as `node_contains`): a corrupted
/// arena link must end the walk instead of looping forever.
pub(crate) const MAX_WALK: usize = 1 << 14;

/// WHATWG DOM §4.2.6: "the children collection … all children that are elements". Every
/// member of the mixin (`children`, `childElementCount`, `firstElementChild`,
/// `lastElementChild`) reads this one filter, so the "is an element" test exists once
/// instead of five times.
pub(crate) fn element_children(document: &megi_core::Document, node_id: NodeId) -> Vec<NodeId> {
    document
        .children(node_id)
        .filter(|child| is_element(document, *child))
        .collect()
}

fn is_element(document: &megi_core::Document, node_id: NodeId) -> bool {
    document
        .try_node(node_id)
        .is_some_and(|node| node.as_element().is_some())
}

fn sibling_link(document: &megi_core::Document, node_id: NodeId, forward: bool) -> Option<NodeId> {
    document.try_node(node_id).and_then(|node| {
        if forward {
            node.next_sibling
        } else {
            node.prev_sibling
        }
    })
}

/// WHATWG DOM §4.2.7: the nearest sibling in that direction that is an element, skipping
/// text, comments, processing instructions and doctypes.
fn element_sibling(
    document: &megi_core::Document,
    node_id: NodeId,
    forward: bool,
) -> Option<NodeId> {
    let mut current = sibling_link(document, node_id, forward);
    for _ in 0..MAX_WALK {
        let id = current?;
        if is_element(document, id) {
            return Some(id);
        }
        current = sibling_link(document, id, forward);
    }
    None
}

/// WHATWG DOM §4.4 `Node.parentElement`: "return its parent if it is an element; otherwise
/// null", so a document or fragment parent answers `null` while a `Text` child of an
/// element answers that element.
fn parent_element(document: &megi_core::Document, node_id: NodeId) -> Option<NodeId> {
    let parent = document.try_node(node_id).and_then(|node| node.parent)?;
    is_element(document, parent).then_some(parent)
}

/// WHATWG DOM §4.2.6 (`ParentNode.firstElementChild`): "the first child that is an element;
/// otherwise null". The `document` object and every element wrapper expose it through this
/// one getter, so a single implementation serves both mixes.
pub(crate) fn node_first_element_child(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let child = with_context_host(context, |host| {
        element_children(&host.document, node_id).first().copied()
    });
    wrap_optional(context, child.flatten())
}

/// WHATWG DOM §4.2.6 (`ParentNode.lastElementChild`): the mirror image of
/// `firstElementChild` — the trailing text node of a container must not be answered.
pub(crate) fn node_last_element_child(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let child = with_context_host(context, |host| {
        element_children(&host.document, node_id).last().copied()
    });
    wrap_optional(context, child.flatten())
}

/// WHATWG DOM §4.2.6 (`ParentNode.childElementCount`): the size of the same element-only
/// collection, not `childNodes.length`.
pub(crate) fn node_child_element_count(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let count = with_context_host(context, |host| {
        element_children(&host.document, node_id).len()
    })
    .unwrap_or_default();
    Ok(JsValue::from(count as f64))
}

/// WHATWG DOM §4.2.7 (`NonDocumentTypeChildNode.nextElementSibling`).
pub(crate) fn node_next_element_sibling(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let sibling = with_context_host(context, |host| {
        element_sibling(&host.document, node_id, true)
    });
    wrap_optional(context, sibling.flatten())
}

/// WHATWG DOM §4.2.7 (`NonDocumentTypeChildNode.previousElementSibling`). Works from a
/// `Text` node too, because `CharacterData` implements the mixin.
pub(crate) fn node_previous_element_sibling(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let sibling = with_context_host(context, |host| {
        element_sibling(&host.document, node_id, false)
    });
    wrap_optional(context, sibling.flatten())
}

/// WHATWG DOM §4.4 (`Node.parentElement`).
pub(crate) fn node_parent_element(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let parent = with_context_host(context, |host| parent_element(&host.document, node_id));
    wrap_optional(context, parent.flatten())
}
