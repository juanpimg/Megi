//! Native bodies of the DOM interface constructors and members.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, Namespace, NodeId, NodeKind};

use super::Vm;
use super::dom_host_state::NativeHostState;
use super::dom_interfaces::{HTML_NAMESPACE, install_interface, throw_named, wrap_node_in};
use super::heap::Heap;
use super::value::{ObjId, Value};

// Native ids owned by this module (see `handle_interface_api`).
pub(super) const ID_SHADOW_ROOT_CTOR: u16 = 960;
pub(super) const ID_HTML_ELEMENT_CTOR: u16 = 961;
pub(super) const ID_EVENT_CTOR: u16 = 962;
pub(super) const ID_PROTO_GET: u16 = 963;
pub(super) const ID_PROTO_SET: u16 = 964;
pub(super) const ID_SLOT_NAME_GET: u16 = 965;
pub(super) const ID_SLOT_NAME_SET: u16 = 966;
pub(super) const ID_SHADOW_HOST_GET: u16 = 967;
pub(super) const ID_SHADOW_MODE_GET: u16 = 968;
pub(super) const ID_CE_CTOR: u16 = 969;
pub(super) const ID_SHADOW_GET_ELEMENT_BY_ID: u16 = 970;
pub(super) const ID_EVENT_COMPOSED_PATH: u16 = 971;
pub(super) const ID_LOCAL_NAME_GET: u16 = 972;
pub(super) const ID_NAMESPACE_GET: u16 = 973;
pub(super) const ID_SHADOW_ACTIVE_ELEMENT_GET: u16 = 974;
pub(super) const ID_DATA_GET: u16 = 979;
pub(super) const ID_DATA_SET: u16 = 980;
pub(super) const ID_NODE_VALUE_GET: u16 = 981;
pub(super) const ID_NODE_VALUE_SET: u16 = 982;
pub(super) const ID_FOCUS: u16 = 983;
pub(super) const ID_BLUR: u16 = 984;
pub(super) const ID_TEMPLATE_CONTENT_GET: u16 = 987;
pub(super) const ID_PREFIX_GET: u16 = 988;
pub(super) const ID_MUTATION_OBSERVER_CTOR: u16 = 989;

/// Dispatches native ids `960..=974` (interface constructors and members).
pub(super) fn handle_interface_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    host_state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    match id {
        ID_SHADOW_ROOT_CTOR | ID_CE_CTOR => throw_named(vm, "TypeError", "Illegal constructor"),
        ID_HTML_ELEMENT_CTOR => {
            let tag = args
                .first()
                .map_or_else(String::new, |value| value.format(&vm.heap));
            html_element_constructor(vm, this_val, &tag, host_state, doc)
        }
        ID_EVENT_CTOR => super::dom_events::event_constructor(vm, this_val, args),
        ID_MUTATION_OBSERVER_CTOR => {
            // DOM §4.4.1: the callback must be callable; it is stored per
            // observer object and invoked by the microtask checkpoint.
            let Value::Obj(observer) = this_val else {
                return Value::Undefined;
            };
            match args.first().copied() {
                Some(Value::Func(callback)) => {
                    host_state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .mutation_callbacks
                        .insert(observer, callback);
                }
                _ => {
                    throw_named(
                        vm,
                        "TypeError",
                        "MutationObserver constructor: Argument 1 is not callable.",
                    );
                }
            }
            Value::Undefined
        }
        ID_PROTO_GET => match this_val {
            Value::Obj(obj) => vm
                .heap
                .object(obj)
                .and_then(|object| object.proto)
                .map_or(Value::Null, Value::Obj),
            _ => Value::Null,
        },
        ID_PROTO_SET => {
            if let (Value::Obj(obj), Some(Value::Obj(proto))) = (this_val, args.first().copied())
                && let Some(object) = vm.heap.object_mut(obj)
            {
                object.proto = Some(proto);
            }
            Value::Undefined
        }
        ID_SLOT_NAME_GET => {
            let name = node_from_value(this_val, &vm.heap)
                .and_then(|nid| {
                    doc.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .try_node(nid)
                        .and_then(|node| node.as_element())
                        .and_then(|element| element.get_attribute("name"))
                        .map(str::to_owned)
                })
                .unwrap_or_default();
            Value::Str(vm.heap.intern(&name))
        }
        ID_SLOT_NAME_SET => {
            if let Some(nid) = node_from_value(this_val, &vm.heap) {
                let value = args
                    .first()
                    .map_or_else(String::new, |arg| arg.format(&vm.heap));
                let mut guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(element) = guard
                    .try_node_mut(nid)
                    .and_then(|node| node.as_element_mut())
                {
                    if value.is_empty() {
                        element.remove_attribute("name");
                    } else {
                        element.set_attribute(megi_core::Attribute::new("name", &value), true);
                    }
                }
            }
            Value::Undefined
        }
        ID_SHADOW_HOST_GET => {
            let host = node_from_value(this_val, &vm.heap).and_then(|nid| {
                doc.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .shadow_host(nid)
            });
            host.map_or(Value::Null, |host| {
                let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                let node_proto = host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .node_proto;
                wrap_node_in(&guard, host, node_proto, &mut vm.heap)
            })
        }
        ID_SHADOW_MODE_GET => {
            let mode = node_from_value(this_val, &vm.heap)
                .and_then(|nid| {
                    let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                    let host = guard.shadow_host(nid)?;
                    guard.shadow_root_data(host)
                })
                .map(|data| match data.mode {
                    megi_core::ShadowRootMode::Closed => "closed",
                    megi_core::ShadowRootMode::Open => "open",
                })
                .unwrap_or("");
            Value::Str(vm.heap.intern(mode))
        }
        ID_SHADOW_ACTIVE_ELEMENT_GET => {
            let Some(root) = node_from_value(this_val, &vm.heap) else {
                return Value::Null;
            };
            let (active, node_proto) = {
                let state = host_state.lock().unwrap_or_else(PoisonError::into_inner);
                (state.active_element, state.node_proto)
            };
            let Some(active) = active else {
                return Value::Null;
            };
            let doc = doc.lock().unwrap_or_else(PoisonError::into_inner);
            // The shadow tree must be connected to the document and contain the
            // focused element (DOM §4.10 "focused area of the document").
            let connected = doc
                .shadow_host(root)
                .is_some_and(|host| doc.tree_root(host) == Some(doc.root()));
            if !connected || !doc.descendants(root).any(|node| node == active) {
                return Value::Null;
            }
            wrap_node_in(&doc, active, node_proto, &mut vm.heap)
        }
        ID_FOCUS => {
            if let Some(nid) = node_from_value(this_val, &vm.heap) {
                host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .active_element = Some(nid);
            }
            Value::Undefined
        }
        ID_BLUR => {
            let focused = node_from_value(this_val, &vm.heap);
            let mut state = host_state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.active_element == focused {
                state.active_element = None;
            }
            Value::Undefined
        }
        ID_PREFIX_GET => {
            let prefix = node_from_value(this_val, &vm.heap).and_then(|nid| {
                doc.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .try_node(nid)
                    .and_then(|node| node.as_element())
                    .and_then(|element| element.prefix.clone())
            });
            prefix.map_or(Value::Null, |prefix| Value::Str(vm.heap.intern(&prefix)))
        }
        ID_TEMPLATE_CONTENT_GET => {
            let content = node_from_value(this_val, &vm.heap).and_then(|nid| {
                doc.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .try_node(nid)
                    .and_then(|node| node.as_element())
                    .and_then(|element| element.template_contents)
            });
            content.map_or(Value::Null, |nid| {
                let doc = doc.lock().unwrap_or_else(PoisonError::into_inner);
                let node_proto = host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .node_proto;
                wrap_node_in(&doc, nid, node_proto, &mut vm.heap)
            })
        }
        ID_SHADOW_GET_ELEMENT_BY_ID => {
            let wanted = args
                .first()
                .map_or_else(String::new, |value| value.format(&vm.heap));
            let found = node_from_value(this_val, &vm.heap).and_then(|nid| {
                let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                guard.descendants(nid).find(|&candidate| {
                    guard
                        .try_node(candidate)
                        .and_then(|node| node.as_element())
                        .and_then(|element| element.get_attribute("id"))
                        == Some(wanted.as_str())
                })
            });
            found.map_or(Value::Null, |nid| {
                let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                let node_proto = host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .node_proto;
                wrap_node_in(&guard, nid, node_proto, &mut vm.heap)
            })
        }
        ID_EVENT_COMPOSED_PATH => {
            // DOM §3.2: the propagation path stashed by dispatch, empty
            // outside dispatch.
            let elements = if let Value::Obj(ev) = this_val {
                super::dom_host_state::prop_by_name(ev, "__megiPath", &vm.heap)
                    .and_then(|v| match v {
                        Value::Obj(arr) => vm.heap.array_elements(arr).map(<[Value]>::to_vec),
                        _ => None,
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            Value::Obj(vm.heap.alloc_array(elements))
        }
        ID_LOCAL_NAME_GET => {
            let name = node_from_value(this_val, &vm.heap)
                .and_then(|nid| {
                    doc.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .try_node(nid)
                        .map(|node| match &node.kind {
                            NodeKind::Element(element) => element.local_name.clone(),
                            NodeKind::Text(_) => "#text".to_owned(),
                            NodeKind::Comment(_) => "#comment".to_owned(),
                            _ => String::new(),
                        })
                })
                .unwrap_or_default();
            Value::Str(vm.heap.intern(&name))
        }
        ID_DATA_GET | ID_NODE_VALUE_GET => {
            let value = node_from_value(this_val, &vm.heap).and_then(|nid| {
                let doc = doc.lock().unwrap_or_else(PoisonError::into_inner);
                doc.try_node(nid).and_then(|node| match &node.kind {
                    NodeKind::Text(text) | NodeKind::Comment(text) => Some(text.clone()),
                    NodeKind::ProcessingInstruction { data, .. } => Some(data.clone()),
                    _ => None,
                })
            });
            match (id, value) {
                (_, Some(text)) => Value::Str(vm.heap.intern(&text)),
                (ID_NODE_VALUE_GET, None) => Value::Null,
                _ => Value::Str(vm.heap.intern("")),
            }
        }
        ID_DATA_SET | ID_NODE_VALUE_SET => {
            if let Some(nid) = node_from_value(this_val, &vm.heap) {
                let text = args
                    .first()
                    .map_or_else(String::new, |arg| arg.format(&vm.heap));
                let _ = doc
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .set_text_content(nid, &text);
            }
            Value::Undefined
        }
        ID_NAMESPACE_GET => {
            let ns = node_from_value(this_val, &vm.heap)
                .and_then(|nid| {
                    doc.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .try_node(nid)
                        .and_then(|node| node.as_element())
                        .map(|element| match element.namespace {
                            Namespace::Html => HTML_NAMESPACE,
                            Namespace::Svg => "http://www.w3.org/2000/svg",
                            Namespace::MathMl => "http://www.w3.org/1998/Math/MathML",
                            _ => "",
                        })
                })
                .unwrap_or("");
            Value::Str(vm.heap.intern(ns))
        }
        _ => Value::Undefined,
    }
}

fn node_from_value(value: Value, heap: &Heap) -> Option<NodeId> {
    super::dom_host_state::node_from(value, heap)
}

fn html_element_constructor(
    vm: &mut Vm,
    this_val: Value,
    interface_tag: &str,
    host_state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
) -> Value {
    let Value::Obj(this_obj) = this_val else {
        return throw_named(vm, "TypeError", "Illegal constructor");
    };
    let (new_target, current) = vm.frames.last().map_or((Value::Undefined, None), |frame| {
        (frame.new_target, frame.func_id)
    });
    if matches!(new_target, Value::Undefined) {
        // Upgrade path: a constructor is running against an incumbent wrapper
        // (`customElements.define` calls it as a function). `super()` installs
        // the custom prototype on that wrapper (HTML §4.13.5 upgrade reaction).
        return upgrade_incumbent(vm, this_obj, host_state, doc);
    }
    let Value::Func(ctor) = new_target else {
        return throw_named(vm, "TypeError", "Illegal constructor");
    };
    if Some(ctor) == current {
        return throw_named(vm, "TypeError", "Illegal constructor");
    }
    let (definition, node_proto) = {
        let state = host_state.lock().unwrap_or_else(PoisonError::into_inner);
        let definition = state
            .custom_elements
            .iter()
            .find(|definition| definition.constructor == Value::Func(ctor))
            .cloned();
        (definition, state.node_proto)
    };
    let Some(definition) = definition else {
        return throw_named(vm, "TypeError", "Illegal constructor");
    };
    if interface_tag.is_empty() != definition.extends.is_none() {
        return throw_named(vm, "TypeError", "Illegal constructor");
    }
    if !interface_tag.is_empty() && definition.extends.as_deref() != Some(interface_tag) {
        return throw_named(vm, "TypeError", "Illegal constructor");
    }
    let local_name = definition
        .extends
        .clone()
        .unwrap_or_else(|| definition.name.clone());
    let node = {
        let mut guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
        let node = guard.create_element(Namespace::Html, &local_name, Vec::new());
        if definition.extends.is_some()
            && let Some(element) = guard.try_node_mut(node).and_then(|n| n.as_element_mut())
        {
            element.set_attribute(megi_core::Attribute::new("is", &definition.name), true);
        }
        node
    };
    super::dom_events::register_wrapper(node, this_obj, node_proto, &mut vm.heap);
    Value::Undefined
}

/// HTMLElement constructor during an upgrade: the incumbent wrapper already
/// owns a node, so `super()` only installs the matching custom prototype.
fn upgrade_incumbent(
    vm: &mut Vm,
    this_obj: ObjId,
    host_state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
) -> Value {
    let Some(nid) = node_from_value(Value::Obj(this_obj), &vm.heap) else {
        return throw_named(vm, "TypeError", "Illegal constructor");
    };
    let (local_name, is_value) = {
        let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
        match guard.try_node(nid).and_then(|node| node.as_element()) {
            Some(element) => (
                element.local_name.to_ascii_lowercase(),
                element.get_attribute("is").map(str::to_owned),
            ),
            None => return throw_named(vm, "TypeError", "Illegal constructor"),
        }
    };
    let definition = {
        let state = host_state.lock().unwrap_or_else(PoisonError::into_inner);
        state
            .custom_elements
            .iter()
            .find(|definition| match &definition.extends {
                Some(extends) => {
                    *extends == local_name && is_value.as_deref() == Some(definition.name.as_str())
                }
                None => definition.name == local_name && is_value.is_none(),
            })
            .map(|definition| definition.prototype)
    };
    let Some(prototype) = definition else {
        return throw_named(vm, "TypeError", "Illegal constructor");
    };
    if let Some(object) = vm.heap.object_mut(this_obj) {
        object.proto = Some(prototype);
    }
    Value::Undefined
}

pub(super) fn install_ui_event_family(
    heap: &mut Heap,
    global_obj: ObjId,
    node_proto: ObjId,
    event: ObjId,
) {
    // UIEvent family (DOM §2.4): subclasses of Event whose prototypes host
    // dispatch uses so `e instanceof KeyboardEvent` etc. hold for listeners.
    let ui_event = heap.alloc_object(Some(event));
    let focus_event = heap.alloc_object(Some(ui_event));
    let input_event = heap.alloc_object(Some(ui_event));
    let keyboard_event = heap.alloc_object(Some(ui_event));
    let mouse_event = heap.alloc_object(Some(ui_event));
    let composition_event = heap.alloc_object(Some(ui_event));
    let animation_event = heap.alloc_object(Some(ui_event));
    let transition_event = heap.alloc_object(Some(ui_event));
    for (name, proto) in [
        ("UIEvent", ui_event),
        ("FocusEvent", focus_event),
        ("InputEvent", input_event),
        ("KeyboardEvent", keyboard_event),
        ("MouseEvent", mouse_event),
        ("CompositionEvent", composition_event),
        ("AnimationEvent", animation_event),
        ("TransitionEvent", transition_event),
    ] {
        install_interface(heap, global_obj, name, proto, Some((ID_EVENT_CTOR, None)));
        let key = heap.intern(&format!("__megiProto{name}"));
        heap.set_prop(node_proto, key, Value::Obj(proto));
    }
}

/// DOM §4.4 Node interface constants (`Node.ELEMENT_NODE`, …).
pub(super) fn install_node_constants(heap: &mut Heap, global_obj: ObjId) {
    let node_key = heap.intern("Node");
    let Some((Value::Func(func), _)) = heap.get_prop(global_obj, node_key) else {
        return;
    };
    let props = heap.alloc_object(None);
    for (name, number) in [
        ("ELEMENT_NODE", 1),
        ("ATTRIBUTE_NODE", 2),
        ("TEXT_NODE", 3),
        ("CDATA_SECTION_NODE", 4),
        ("ENTITY_REFERENCE_NODE", 5),
        ("ENTITY_NODE", 6),
        ("PROCESSING_INSTRUCTION_NODE", 7),
        ("COMMENT_NODE", 8),
        ("DOCUMENT_NODE", 9),
        ("DOCUMENT_TYPE_NODE", 10),
        ("DOCUMENT_FRAGMENT_NODE", 11),
        ("NOTATION_NODE", 12),
        ("DOCUMENT_POSITION_DISCONNECTED", 1),
        ("DOCUMENT_POSITION_PRECEDING", 2),
        ("DOCUMENT_POSITION_FOLLOWING", 4),
        ("DOCUMENT_POSITION_CONTAINS", 8),
        ("DOCUMENT_POSITION_CONTAINED_BY", 16),
        ("DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC", 32),
    ] {
        let key = heap.intern(name);
        heap.set_prop(props, key, Value::Int(number));
    }
    if let Some(function) = heap.function_mut(func) {
        function.props = Some(props);
    }
}
