//! Node, attribute and document callbacks for the native DOM bridge.
//!
//! The interpreter owns the object graph, so this host never allocates JS
//! objects: it maps wrapper handles (pre-created by [`super::DocumentRealm`]) to
//! arena nodes and returns owned [`Value`]s. Specs: WHATWG DOM §4 (nodes and
//! trees), §6 (collections, see [`collections`]), §7.1 (attributes), CSSOM §2.2
//! (inline style, see [`style`]), WHATWG HTML §2.6.2 (`id`/`class` reflection).

mod collections;
mod style;

use megi_core::{Attribute, Namespace, NodeId, NodeKind};
use megi_js_native::{Interpreter, JsError, Value};

use super::{PARENT_NODE, RealmState};

pub(crate) use collections::{CollectionKind, CollectionSlot};
pub(crate) use style::StyleSlot;
pub(crate) use style::{STYLE_GET_PROPERTY, STYLE_SET_PROPERTY};

pub(crate) use collections::install_accessors as install_collection_accessors;
pub(crate) use style::install_accessors as install_style_accessors;

// Host callback ids (>= 100 is reserved for embedders).
pub(crate) const CREATE_ELEMENT: u32 = 110;
pub(crate) const CREATE_TEXT: u32 = 111;
pub(crate) const APPEND_CHILD: u32 = 112;
pub(crate) const INSERT_BEFORE: u32 = 113;
pub(crate) const REMOVE_CHILD: u32 = 114;
pub(crate) const SET_ATTRIBUTE: u32 = 115;
pub(crate) const GET_ATTRIBUTE: u32 = 116;
pub(crate) const REMOVE_ATTRIBUTE: u32 = 117;
pub(crate) const TEXT_CONTENT_GET: u32 = 118;
pub(crate) const TEXT_CONTENT_SET: u32 = 119;
pub(crate) const INNER_HTML_GET: u32 = 120;
pub(crate) const INNER_HTML_SET: u32 = 121;
pub(crate) const NODE_TYPE: u32 = 122;
pub(crate) const TAG_NAME: u32 = 123;
pub(crate) const FIRST_CHILD: u32 = 124;
pub(crate) const NEXT_SIBLING: u32 = 125;
pub(crate) const HEAD: u32 = 126;
pub(crate) const DOCUMENT_ELEMENT: u32 = 127;
pub(crate) const MATCHES: u32 = 128;
pub(crate) const ID_GET: u32 = 129;
pub(crate) const ID_SET: u32 = 130;
pub(crate) const CLASS_NAME_GET: u32 = 131;
pub(crate) const CLASS_NAME_SET: u32 = 132;
pub(crate) const CHILD_NODES: u32 = 133;
pub(crate) const CHILDREN: u32 = 134;
pub(crate) const STYLE: u32 = 135;
pub(crate) const NODE_VALUE_GET: u32 = 137;
pub(crate) const VALUE_GET: u32 = 138;
pub(crate) const VALUE_SET: u32 = 139;

/// Installs the DOM accessors shared by every node wrapper.
pub(crate) fn install_node_accessors(
    interpreter: &mut Interpreter,
    object: u32,
) -> Result<(), JsError> {
    for (name, id) in [
        ("parentNode", PARENT_NODE),
        ("firstChild", FIRST_CHILD),
        ("nextSibling", NEXT_SIBLING),
        ("textContent", TEXT_CONTENT_GET),
        ("innerHTML", INNER_HTML_GET),
        ("nodeType", NODE_TYPE),
        ("tagName", TAG_NAME),
        ("id", ID_GET),
        ("className", CLASS_NAME_GET),
        ("childNodes", CHILD_NODES),
        ("children", CHILDREN),
        ("nodeValue", NODE_VALUE_GET),
        ("value", VALUE_GET),
        ("style", STYLE),
    ] {
        interpreter.define_getter(object, name, id)?;
    }
    for (name, id) in [
        ("textContent", TEXT_CONTENT_SET),
        ("innerHTML", INNER_HTML_SET),
        ("id", ID_SET),
        ("className", CLASS_NAME_SET),
        ("nodeValue", TEXT_CONTENT_SET),
        ("value", VALUE_SET),
    ] {
        interpreter.define_setter(object, name, id)?;
    }
    Ok(())
}

pub(super) fn handle(value: &Value) -> Option<u32> {
    match value {
        Value::Object(handle) => Some(*handle),
        _ => None,
    }
}

pub(super) fn text(value: Option<&Value>) -> String {
    value.map(Value::to_js_string).unwrap_or_default()
}

pub(super) fn node_of(state: &RealmState, value: &Value) -> Option<NodeId> {
    state.node_of_object(handle(value)?)
}

/// WHATWG DOM §4.4 node type constants.
fn node_type(kind: &NodeKind) -> f64 {
    match kind {
        NodeKind::Element(_) => 1.0,
        NodeKind::Text(_) => 3.0,
        NodeKind::ProcessingInstruction { .. } => 7.0,
        NodeKind::Comment(_) => 8.0,
        NodeKind::Document => 9.0,
        NodeKind::Doctype { .. } => 10.0,
        NodeKind::DocumentFragment => 11.0,
    }
}

/// WHATWG DOM §4.4 `nodeName` of a node.
fn node_name(kind: &NodeKind) -> String {
    match kind {
        NodeKind::Element(element) => element.tag_name(),
        NodeKind::Text(_) => "#text".to_owned(),
        NodeKind::Comment(_) => "#comment".to_owned(),
        NodeKind::Document => "#document".to_owned(),
        NodeKind::Doctype { name, .. } => name.clone(),
        NodeKind::DocumentFragment => "#document-fragment".to_owned(),
        NodeKind::ProcessingInstruction { target, .. } => target.clone(),
    }
}

/// Dispatches the callbacks owned by this module; `None` means "unknown id".
pub(crate) fn call(state: &mut RealmState, id: u32, this: &Value, args: &[Value]) -> Option<Value> {
    if let Some(value) = collections::call(state, id, this, args) {
        return Some(value);
    }
    if let Some(value) = style::call(state, id, this, args) {
        return Some(value);
    }
    match id {
        CREATE_ELEMENT => {
            let tag = text(args.first()).to_ascii_lowercase();
            if tag.is_empty() {
                return Some(Value::Null);
            }
            let object = state.spare_objects.pop()?;
            let node = state
                .document
                .create_element(Namespace::Html, tag, Vec::new());
            state.wrappers.push(node);
            state.objects.push(object);
            Some(Value::Object(object))
        }
        CREATE_TEXT => {
            let object = state.spare_objects.pop()?;
            let node = state
                .document
                .create_node(NodeKind::Text(text(args.first())));
            state.wrappers.push(node);
            state.objects.push(object);
            Some(Value::Object(object))
        }
        APPEND_CHILD => {
            let parent = node_of(state, this)?;
            let child_value = args.first()?.clone();
            let child = node_of(state, &child_value)?;
            Some(if state.document.append_child(parent, child) {
                child_value
            } else {
                Value::Null
            })
        }
        INSERT_BEFORE => {
            let parent = node_of(state, this)?;
            let child_value = args.first()?.clone();
            let child = node_of(state, &child_value)?;
            let reference = match args.get(1) {
                Some(Value::Object(_)) => Some(node_of(state, &args[1])?),
                _ => None,
            };
            Some(
                match state.document.insert_before_child(parent, child, reference) {
                    Ok(_) => child_value,
                    Err(_) => Value::Null,
                },
            )
        }
        REMOVE_CHILD => {
            let parent = node_of(state, this)?;
            let child_value = args.first()?.clone();
            let child = node_of(state, &child_value)?;
            Some(match state.document.remove_child(parent, child) {
                Ok(_) => child_value,
                Err(_) => Value::Null,
            })
        }
        SET_ATTRIBUTE => {
            let node = node_of(state, this)?;
            let name = text(args.first());
            let value = text(args.get(1));
            let element = state.document.try_node_mut(node)?.as_element_mut()?;
            element.set_attribute(Attribute::new(name, value), true);
            Some(Value::Undefined)
        }
        GET_ATTRIBUTE => {
            let node = node_of(state, this)?;
            let name = text(args.first());
            let element = state.document.try_node(node)?.as_element()?;
            Some(match element.get_attribute(&name) {
                Some(value) => Value::String(value.to_owned()),
                None => Value::Null,
            })
        }
        REMOVE_ATTRIBUTE => {
            let node = node_of(state, this)?;
            let name = text(args.first());
            let element = state.document.try_node_mut(node)?.as_element_mut()?;
            element.remove_attribute(&name);
            Some(Value::Undefined)
        }
        TEXT_CONTENT_GET => {
            let node = node_of(state, this)?;
            Some(Value::String(state.document.text_content(node)))
        }
        TEXT_CONTENT_SET => {
            let node = node_of(state, this)?;
            let value = text(args.get(1));
            let _ = state.document.set_text_content(node, &value);
            Some(Value::Undefined)
        }
        INNER_HTML_GET => {
            let node = node_of(state, this)?;
            Some(Value::String(megi_html::serialize_fragment(
                &state.document,
                node,
            )))
        }
        INNER_HTML_SET => {
            let node = node_of(state, this)?;
            let value = text(args.get(1));
            let _ = megi_html::set_inner_html(&mut state.document, node, &value);
            Some(Value::Undefined)
        }
        NODE_TYPE => {
            let node = node_of(state, this)?;
            let kind = &state.document.try_node(node)?.kind;
            Some(Value::Number(node_type(kind)))
        }
        TAG_NAME => {
            let node = node_of(state, this)?;
            let kind = &state.document.try_node(node)?.kind;
            Some(Value::String(node_name(kind)))
        }
        FIRST_CHILD => {
            let node = node_of(state, this)?;
            let child = state.document.try_node(node)?.first_child?;
            state.wrap_node(child).map(Value::Object)
        }
        NEXT_SIBLING => {
            let node = node_of(state, this)?;
            let sibling = state.document.try_node(node)?.next_sibling?;
            state.wrap_node(sibling).map(Value::Object)
        }
        VALUE_GET => {
            let node = node_of(state, this)?;
            let node = state.document.try_node(node)?;
            let element = node.as_element()?;
            Some(Value::String(if element.local_name == "textarea" {
                state.document.text_content(node.id)
            } else {
                element
                    .get_attribute("value")
                    .unwrap_or_default()
                    .to_owned()
            }))
        }
        VALUE_SET => {
            let node = node_of(state, this)?;
            let value = text(args.get(1));
            let element = state.document.try_node_mut(node)?.as_element_mut()?;
            element.set_attribute(Attribute::new("value", value), true);
            Some(Value::Undefined)
        }
        NODE_VALUE_GET => {
            let node = node_of(state, this)?;
            Some(match &state.document.try_node(node)?.kind {
                NodeKind::Text(data) | NodeKind::Comment(data) => Value::String(data.clone()),
                _ => Value::Null,
            })
        }
        HEAD => state
            .document
            .head()
            .and_then(|node| state.object_of(node))
            .map(Value::Object),
        DOCUMENT_ELEMENT => state
            .document
            .document_element()
            .and_then(|node| state.object_of(node))
            .map(Value::Object),
        MATCHES => {
            let node = node_of(state, this)?;
            let selector = text(args.first());
            Some(Value::Bool(megi_css::query::matches(
                &state.document,
                node,
                &selector,
            )))
        }
        ID_GET => Some(Value::String(attribute(state, this, "id"))),
        CLASS_NAME_GET => Some(Value::String(attribute(state, this, "class"))),
        ID_SET | CLASS_NAME_SET => {
            let node = node_of(state, this)?;
            let name = if id == ID_SET { "id" } else { "class" };
            let value = text(args.get(1));
            let element = state.document.try_node_mut(node)?.as_element_mut()?;
            element.set_attribute(Attribute::new(name, value), true);
            Some(Value::Undefined)
        }
        STYLE => style::style_for(state, this),
        _ => None,
    }
}

fn attribute(state: &RealmState, this: &Value, name: &str) -> String {
    node_of(state, this)
        .and_then(|node| state.document.try_node(node))
        .and_then(|node| node.as_element())
        .and_then(|element| element.get_attribute(name))
        .unwrap_or_default()
        .to_owned()
}
