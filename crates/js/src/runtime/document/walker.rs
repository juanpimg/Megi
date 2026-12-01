//! `document.createTreeWalker` and the `TreeWalker` interface (WHATWG DOM §6.1).

use super::*;
use crate::events::prop;

/// Reads the `NodeId` behind a node wrapper value.
fn node_id_of_value(value: &JsValue, context: &mut Context) -> Option<NodeId> {
    let object = value.as_object()?;
    let handle = prop(&object, "__megi_node", context).ok()?.as_number()? as u32;
    host_ref(context).ok()?.node_for_handle(handle).ok()
}

fn walker_prop(object: &JsObject, name: &str, context: &mut Context) -> Option<JsValue> {
    prop(object, name, context).ok()
}

/// Node types accepted by `whatToShow` (WHATWG DOM §6.1).
fn node_type(node: &megi_core::Node) -> u16 {
    use megi_core::NodeKind;
    match &node.kind {
        NodeKind::Element(_) => 1,
        NodeKind::Text(_) => 3,
        NodeKind::Comment(_) => 8,
        NodeKind::Doctype { .. } => 10,
        NodeKind::ProcessingInstruction { .. } => 7,
        NodeKind::Document => 9,
        NodeKind::DocumentFragment => 11,
    }
}

fn accepted_by_what_to_show(node_type: u16, what: f64) -> bool {
    if what < 0.0 {
        return true;
    }
    let mask = what as u32;
    node_type >= 1 && ((1u32 << (node_type - 1)) & mask) != 0
}

/// Evaluates the filter (function or `{acceptNode}`); returns `true` for FILTER_ACCEPT.
fn accepted_by_filter(
    filter: &Option<JsValue>,
    node: NodeId,
    context: &mut Context,
) -> Option<bool> {
    let Some(filter) = filter else {
        return Some(true);
    };
    if filter.is_null_or_undefined() {
        return Some(true);
    }
    let callable = filter.as_callable().or_else(|| {
        filter
            .as_object()
            .and_then(|object| prop(&object, "acceptNode", context).ok()?.as_callable())
    })?;
    let node_js = wrap_node(context, node).ok()?;
    let result = callable.call(filter, &[node_js], context).ok()?;
    let code = result.to_number(context).ok()?;
    Some(code == 1.0)
}

/// Returns the next node in tree order inside `root`, or `None`.
fn next_in_tree(root: NodeId, from: NodeId, context: &mut Context) -> Option<NodeId> {
    with_context_host(context, |host| {
        let doc = &host.document;
        let node = from;
        if let Some(child) = doc.node(node).first_child {
            return Some(child);
        }
        let mut cursor = node;
        loop {
            if cursor == root {
                return None;
            }
            if let Some(sibling) = doc.node(cursor).next_sibling {
                return Some(sibling);
            }
            cursor = doc.node(cursor).parent?;
        }
    })
    .flatten()
}

fn previous_in_tree(root: NodeId, from: NodeId, context: &mut Context) -> Option<NodeId> {
    with_context_host(context, |host| {
        let doc = &host.document;
        let node = doc.node(from);
        if let Some(previous) = node.prev_sibling {
            let mut cursor = previous;
            while let Some(child) = doc.node(cursor).last_child {
                cursor = child;
            }
            return Some(cursor);
        }
        node.parent.filter(|parent| *parent != root)
    })
    .flatten()
}

fn set_current(walker: &JsObject, node: NodeId, context: &mut Context) -> JsResult<JsValue> {
    let wrapped = wrap_node(context, node)?;
    let _ = walker.set(js_string!("currentNode"), wrapped.clone(), false, context);
    Ok(wrapped)
}

fn walker_root(
    walker: &JsObject,
    context: &mut Context,
) -> Option<(NodeId, NodeId, f64, Option<JsValue>)> {
    let root =
        walker_prop(walker, "root", context).and_then(|value| node_id_of_value(&value, context))?;
    let current = walker_prop(walker, "currentNode", context)
        .and_then(|value| node_id_of_value(&value, context))?;
    let what = walker_prop(walker, "whatToShow", context)
        .and_then(|value| value.as_number())
        .unwrap_or(0xFFFF_FFFFu32 as f64);
    let filter = walker_prop(walker, "filter", context);
    Some((root, current, what, filter))
}

fn matches(node: NodeId, what: f64, filter: &Option<JsValue>, context: &mut Context) -> bool {
    let node_type =
        with_context_host(context, |host| node_type(host.document.node(node))).unwrap_or(0);
    accepted_by_what_to_show(node_type, what)
        && accepted_by_filter(filter, node, context).unwrap_or(false)
}

pub(crate) fn document_create_tree_walker(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(root_value) = args.first() else {
        return Err(js_error("createTreeWalker requires a root node"));
    };
    let Some(root) = node_id_of_value(root_value, context) else {
        return Err(js_error("createTreeWalker root is not a Node"));
    };
    let what = args
        .get(1)
        .and_then(|value| value.as_number())
        .unwrap_or(0xFFFF_FFFFu32 as f64);
    let filter = args.get(2).cloned();
    let root_js = wrap_node(context, root)?;
    let mut init = ObjectInitializer::new(context);
    init.property(js_string!("root"), root_js.clone(), Attribute::all())
        .property(js_string!("whatToShow"), what, Attribute::all())
        .property(
            js_string!("filter"),
            filter.unwrap_or(JsValue::null()),
            Attribute::all(),
        )
        .property(js_string!("currentNode"), root_js, Attribute::all())
        .function(native(walker_next_node), js_string!("nextNode"), 0)
        .function(native(walker_previous_node), js_string!("previousNode"), 0)
        .function(native(walker_parent_node), js_string!("parentNode"), 0)
        .function(native(walker_first_child), js_string!("firstChild"), 0)
        .function(native(walker_last_child), js_string!("lastChild"), 0)
        .function(native(walker_next_sibling), js_string!("nextSibling"), 0)
        .function(
            native(walker_prev_sibling),
            js_string!("previousSibling"),
            0,
        );
    Ok(JsValue::from(init.build()))
}

pub(crate) fn walker_next_node(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(walker) = this.as_object() else {
        return Err(js_error("TreeWalker receiver is not an object"));
    };
    let Some((root, mut current, what, filter)) = walker_root(&walker, context) else {
        return Ok(JsValue::null());
    };
    let limit = with_context_host(context, |host| host.document.len()).unwrap_or(0) + 1;
    for _ in 0..limit {
        let Some(next) = next_in_tree(root, current, context) else {
            return Ok(JsValue::null());
        };
        current = next;
        if matches(next, what, &filter, context) {
            return set_current(&walker, next, context);
        }
    }
    Ok(JsValue::null())
}

pub(crate) fn walker_previous_node(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(walker) = this.as_object() else {
        return Err(js_error("TreeWalker receiver is not an object"));
    };
    let Some((root, mut current, what, filter)) = walker_root(&walker, context) else {
        return Ok(JsValue::null());
    };
    let limit = with_context_host(context, |host| host.document.len()).unwrap_or(0) + 1;
    for _ in 0..limit {
        let Some(previous) = previous_in_tree(root, current, context) else {
            return Ok(JsValue::null());
        };
        current = previous;
        if matches(previous, what, &filter, context) {
            return set_current(&walker, previous, context);
        }
    }
    Ok(JsValue::null())
}

fn relative_node(this: &JsValue, context: &mut Context, direction: Relative) -> JsResult<JsValue> {
    let Some(walker) = this.as_object() else {
        return Err(js_error("TreeWalker receiver is not an object"));
    };
    let Some((root, current, what, filter)) = walker_root(&walker, context) else {
        return Ok(JsValue::null());
    };
    let candidate = with_context_host(context, |host| {
        let doc = &host.document;
        match direction {
            Relative::Parent => doc.node(current).parent.filter(|parent| *parent != root),
            Relative::FirstChild => doc.node(current).first_child,
            Relative::LastChild => doc.node(current).last_child,
            Relative::NextSibling => doc.node(current).next_sibling,
            Relative::PreviousSibling => doc.node(current).prev_sibling,
        }
    })
    .flatten();
    let Some(candidate) = candidate else {
        return Ok(JsValue::null());
    };
    if matches(candidate, what, &filter, context) {
        set_current(&walker, candidate, context)
    } else {
        Ok(JsValue::null())
    }
}

#[derive(Clone, Copy)]
enum Relative {
    Parent,
    FirstChild,
    LastChild,
    NextSibling,
    PreviousSibling,
}

pub(crate) fn walker_parent_node(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    relative_node(this, context, Relative::Parent)
}

pub(crate) fn walker_first_child(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    relative_node(this, context, Relative::FirstChild)
}

pub(crate) fn walker_last_child(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    relative_node(this, context, Relative::LastChild)
}

pub(crate) fn walker_next_sibling(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    relative_node(this, context, Relative::NextSibling)
}

pub(crate) fn walker_prev_sibling(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    relative_node(this, context, Relative::PreviousSibling)
}
