use super::*;

// ---------------------------------------------------------------------------
// ParentNode mixin
// ---------------------------------------------------------------------------

/// WHATWG DOM §4.2.6 (`ParentNode.firstElementChild`): "return the first child that is an
/// element; otherwise null". The `document` object and every element wrapper expose it
/// through this one getter, so a single implementation serves both mixes.
pub(crate) fn node_first_element_child(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let child = with_context_host(context, |host| {
        host.document.children(node_id).find(|child| {
            host.document
                .try_node(*child)
                .is_some_and(|node| node.as_element().is_some())
        })
    });
    wrap_optional(context, child.flatten())
}
