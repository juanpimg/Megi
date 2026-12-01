//! `Node.nodeName`, `Node.contains` and `Node.isConnected`/`ownerDocument` (WHATWG DOM §4.4).
//!
//! Both are read from the node's own shape rather than the wrapper's kind flag, so the
//! `document` global (a plain object, §4.5) and element wrappers share one implementation.

use super::*;

// Node.nodeName / Node.contains (DOM §4.4)
// ---------------------------------------------------------------------------

/// WHATWG DOM §4.4 `Node.nodeName`: the interface-specific name. Elements report their
/// qualified name HTML-uppercased in an HTML document, the other node kinds the fixed
/// tokens the spec lists.
pub(crate) fn node_node_name(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let name = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .map(|node| match &node.kind {
                megi_core::NodeKind::Element(element) => {
                    if element.namespace == megi_core::Namespace::Html {
                        element.local_name.to_ascii_uppercase()
                    } else {
                        element.local_name.clone()
                    }
                }
                megi_core::NodeKind::Text(_) => "#text".to_string(),
                megi_core::NodeKind::Comment(_) => "#comment".to_string(),
                megi_core::NodeKind::Document => "#document".to_string(),
                megi_core::NodeKind::DocumentFragment => "#document-fragment".to_string(),
                megi_core::NodeKind::Doctype { name, .. } => name.clone(),
                megi_core::NodeKind::ProcessingInstruction { target, .. } => target.clone(),
            })
    })
    .flatten()
    .unwrap_or_default();
    Ok(JsValue::from(js_string!(name)))
}

/// Highest number of ancestors walked by `Node.contains`; the arena is a tree, so this only
/// guards against a corrupt parent chain (the same hazard `record_mutation` guards).
const MAX_CONTAINS_DEPTH: usize = 1 << 14;

/// WHATWG DOM §4.4 `Node.contains(other)`: true when `other` is an inclusive descendant of
/// this node. A null argument is not a descendant, per the nullable `Node?` IDL type.
pub(crate) fn node_contains(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    if args.first().is_none_or(JsValue::is_null_or_undefined) {
        return Ok(JsValue::from(false));
    }
    let other = argument_node(args, 0, context)?;
    let mut current = Some(other);
    let mut depth = 0;
    let contained = with_context_host(context, |host| {
        while let Some(id) = current {
            if id == node_id {
                return true;
            }
            depth += 1;
            if depth > MAX_CONTAINS_DEPTH {
                return false;
            }
            current = host.document.try_node(id).and_then(|node| node.parent);
        }
        false
    })
    .unwrap_or(false);
    Ok(JsValue::from(contained))
}

pub(crate) fn node_accessor_owner_document(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let is_document =
        with_context_host(context, |host| host.document.root() == node_id).unwrap_or(false);
    if is_document {
        return Ok(JsValue::null());
    }
    // The realm's `document` object *is* the node document's wrapper, so returning the
    // global keeps `element.ownerDocument === document` true.
    context
        .global_object()
        .get(js_string!("document"), context)
        .map_err(|error| js_error(error.to_string()))
}

/// WHATWG DOM §4.4 `Node.isSameNode(other)`: "true if other is the same node as this".
///
/// The argument is a nullable `Node?`, so `null`/omitted answers `false` instead of the
/// `TypeError` a required node argument raises — frameworks pass the result of a query
/// straight through. Identity is compared on the wrapper handle: node ids are per-document
/// arena indices and two documents would alias each other.
pub(crate) fn node_is_same_node(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let other = args.first().filter(|value| !value.is_null_or_undefined());
    let Some(other) = other else {
        return Ok(JsValue::from(false));
    };
    let other_handle = this_handle(other, context)?;
    Ok(JsValue::from(this_handle(this, context)? == other_handle))
}
