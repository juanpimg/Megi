//! DOM interface object graph for the native VM.
//!
//! The Boa-backed runtime got its interface objects from Boa's realm. The
//! native VM has no realm, so this module builds the standard prototype graph
//! by hand (`Node` → `Element` → `HTMLElement` → `HTMLSlotElement`, …), picks
//! the most specific prototype for each node wrapper, and provides `__proto__`
//! plus the native bodies of the interface constructors.
//!
//! WHATWG DOM §4.4 defines the interfaces; WebIDL §2.10 the object shapes.

use megi_core::{Document, NodeId, NodeKind};

use super::dom_host_state::{install_accessor, wrap_node_with_proto};
use super::dom_interface_api::{
    ID_BLUR, ID_CE_CTOR, ID_DATA_GET, ID_DATA_SET, ID_EVENT_COMPOSED_PATH, ID_EVENT_CTOR, ID_FOCUS,
    ID_HTML_ELEMENT_CTOR, ID_LOCAL_NAME_GET, ID_MUTATION_OBSERVER_CTOR, ID_NAMESPACE_GET,
    ID_NODE_VALUE_GET, ID_NODE_VALUE_SET, ID_PREFIX_GET, ID_PROTO_GET, ID_PROTO_SET,
    ID_SHADOW_ACTIVE_ELEMENT_GET, ID_SHADOW_GET_ELEMENT_BY_ID, ID_SHADOW_HOST_GET,
    ID_SHADOW_MODE_GET, ID_SHADOW_ROOT_CTOR, ID_SLOT_NAME_GET, ID_SLOT_NAME_SET,
    ID_TEMPLATE_CONTENT_GET,
};
use super::heap::{FuncBody, Heap, JsFunction};
use super::value::{ObjId, Value};
use super::{Vm, VmError};

/// HTML namespace used by `Element.namespaceURI`.
pub(super) const HTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

/// Prototypes installed once per realm; also stored on `Node.prototype` so
/// wrapper creation can pick the right one without host locks.
#[derive(Clone, Copy)]
pub(super) struct InterfaceProtos {
    pub element: ObjId,
    pub html_element: ObjId,
    pub html_slot: ObjId,
    pub character_data: ObjId,
    pub text: ObjId,
    pub comment: ObjId,
    pub processing_instruction: ObjId,
    pub document_fragment: ObjId,
    pub shadow_root: ObjId,
    pub event: ObjId,
    pub progress_event: ObjId,
    pub custom_element_registry: ObjId,
    pub document: ObjId,
    pub mutation_observer: ObjId,
}

/// Tags with a dedicated HTML interface in the adopted WPT subset.
const TAG_INTERFACES: &[(&str, &str)] = &[
    ("a", "HTMLAnchorElement"),
    ("body", "HTMLBodyElement"),
    ("button", "HTMLButtonElement"),
    ("div", "HTMLDivElement"),
    ("form", "HTMLFormElement"),
    ("html", "HTMLHtmlElement"),
    ("img", "HTMLImageElement"),
    ("input", "HTMLInputElement"),
    ("p", "HTMLParagraphElement"),
    ("slot", "HTMLSlotElement"),
    ("span", "HTMLSpanElement"),
    ("script", "HTMLScriptElement"),
    ("style", "HTMLStyleElement"),
    ("template", "HTMLTemplateElement"),
    ("video", "HTMLVideoElement"),
    ("audio", "HTMLAudioElement"),
];

/// Installs the interface constructors and the prototype graph.
#[allow(clippy::too_many_lines)]
pub(super) fn install_interfaces(
    heap: &mut Heap,
    global_obj: ObjId,
    node_proto: ObjId,
) -> InterfaceProtos {
    let element = heap.alloc_object(Some(node_proto));
    let html_element = heap.alloc_object(Some(element));
    let slot = heap.alloc_object(Some(html_element));
    let character_data = heap.alloc_object(Some(node_proto));
    let text = heap.alloc_object(Some(character_data));
    let comment = heap.alloc_object(Some(character_data));
    let processing_instruction = super::dom_node_ops::install_pi_proto(heap, character_data);
    let document_fragment = heap.alloc_object(Some(node_proto));
    let shadow_root = heap.alloc_object(Some(document_fragment));
    let event = heap.alloc_object(None);
    let progress_event = heap.alloc_object(Some(event));
    let custom_event = heap.alloc_object(Some(event));
    let message_event = heap.alloc_object(Some(event));
    let custom_element_registry = heap.alloc_object(None);
    let mutation_observer = heap.alloc_object(None);
    let document = heap.alloc_object(Some(node_proto));
    let html_unknown = heap.alloc_object(Some(html_element));

    let tag_protos = heap.alloc_object(None);
    let slot_key = heap.intern("slot");
    heap.set_prop(tag_protos, slot_key, Value::Obj(slot));
    let map_key = heap.intern("__megiTagProtos");
    heap.set_prop(node_proto, map_key, Value::Obj(tag_protos));
    // Mirror on the global object: the lazy media installer wires the
    // <video>/<audio> tag prototypes from JS once the media prelude runs.
    heap.set_prop(global_obj, map_key, Value::Obj(tag_protos));

    // Slotable mixin: `assignedSlot` lives on Element and Text, not on Node.
    install_accessor(heap, element, "assignedSlot", Some(455), None);
    install_accessor(heap, text, "assignedSlot", Some(455), None);
    // Element-level reflective attributes.
    for (name, get, set) in [
        ("shadowRoot", Some(452_u16), None),
        ("slot", Some(453), Some(454)),
        ("localName", Some(ID_LOCAL_NAME_GET), None),
        ("namespaceURI", Some(ID_NAMESPACE_GET), None),
        ("content", Some(ID_TEMPLATE_CONTENT_GET), None),
        ("prefix", Some(ID_PREFIX_GET), None),
        ("lang", Some(608_u16), Some(609_u16)),
    ] {
        install_accessor(heap, element, name, get, set);
    }
    let attach = heap.intern("attachShadow");
    heap.set_prop(element, attach, Value::NativeFunc(451));
    for (name, id) in [("focus", ID_FOCUS), ("blur", ID_BLUR)] {
        let key = heap.intern(name);
        heap.set_prop(element, key, Value::NativeFunc(id));
    }

    // Event interface (DOM §2.7): constructor body plus prototype members.
    for (name, id) in [
        ("preventDefault", 431_u16),
        ("stopPropagation", 432),
        ("stopImmediatePropagation", 1070),
        ("initEvent", 1076),
        ("composedPath", ID_EVENT_COMPOSED_PATH),
    ] {
        let key = heap.intern(name);
        heap.set_prop(event, key, Value::NativeFunc(id));
    }

    // MutationObserver interface (DOM §4.4.1): prototype members dispatch to
    // dom_observers; the constructor is the pass-through interface id 989.
    for (name, id) in [
        ("observe", 614_u16),
        ("disconnect", 615),
        ("takeRecords", 616),
    ] {
        let key = heap.intern(name);
        heap.set_prop(mutation_observer, key, Value::NativeFunc(id));
    }

    // ShadowRoot members (DOM §4.8).
    for (name, id) in [
        ("host", ID_SHADOW_HOST_GET),
        ("mode", ID_SHADOW_MODE_GET),
        ("activeElement", ID_SHADOW_ACTIVE_ELEMENT_GET),
    ] {
        install_accessor(heap, shadow_root, name, Some(id), None);
    }
    let key = heap.intern("getElementById");
    heap.set_prop(
        shadow_root,
        key,
        Value::NativeFunc(ID_SHADOW_GET_ELEMENT_BY_ID),
    );

    // CharacterData data and Node.nodeValue (DOM §4.5/§4.6).
    install_accessor(
        heap,
        character_data,
        "data",
        Some(ID_DATA_GET),
        Some(ID_DATA_SET),
    );
    install_accessor(
        heap,
        node_proto,
        "nodeValue",
        Some(ID_NODE_VALUE_GET),
        Some(ID_NODE_VALUE_SET),
    );
    // HTMLSlotElement members (HTML §4.8.4).
    install_accessor(
        heap,
        slot,
        "name",
        Some(ID_SLOT_NAME_GET),
        Some(ID_SLOT_NAME_SET),
    );
    for (name, id) in [("assignedNodes", 456_u16), ("assignedElements", 457)] {
        let key = heap.intern(name);
        heap.set_prop(slot, key, Value::NativeFunc(id));
    }

    // `__proto__` accessor for every DOM object: Object.prototype is not part
    // of this VM's prototype chains, so the accessor lives on Node.prototype.
    install_accessor(
        heap,
        node_proto,
        "__proto__",
        Some(ID_PROTO_GET),
        Some(ID_PROTO_SET),
    );

    let protos = InterfaceProtos {
        element,
        html_element,
        html_slot: slot,
        character_data,
        text,
        comment,
        processing_instruction,
        document_fragment,
        shadow_root,
        event,
        progress_event,
        custom_element_registry,
        document,
        mutation_observer,
    };
    store_protos(heap, node_proto, &protos);

    let illegal = Some((ID_SHADOW_ROOT_CTOR, None));
    for (name, proto, ctor) in [
        ("Node", node_proto, illegal),
        ("Element", element, illegal),
        (
            "HTMLElement",
            html_element,
            Some((ID_HTML_ELEMENT_CTOR, Some(""))),
        ),
        (
            "HTMLSlotElement",
            slot,
            Some((ID_HTML_ELEMENT_CTOR, Some("slot"))),
        ),
        (
            "HTMLUnknownElement",
            html_unknown,
            Some((ID_HTML_ELEMENT_CTOR, Some(""))),
        ),
        ("CharacterData", character_data, illegal),
        ("Text", text, illegal),
        ("Comment", comment, illegal),
        ("ProcessingInstruction", processing_instruction, illegal),
        ("DocumentFragment", document_fragment, illegal),
        ("ShadowRoot", shadow_root, illegal),
        ("Event", event, Some((ID_EVENT_CTOR, None))),
        ("ProgressEvent", progress_event, Some((ID_EVENT_CTOR, None))),
        ("CustomEvent", custom_event, Some((ID_EVENT_CTOR, None))),
        ("MessageEvent", message_event, Some((ID_EVENT_CTOR, None))),
        (
            "MutationObserver",
            mutation_observer,
            Some((ID_MUTATION_OBSERVER_CTOR, None)),
        ),
        (
            "CustomElementRegistry",
            custom_element_registry,
            Some((ID_CE_CTOR, None)),
        ),
        ("Document", document, illegal),
    ] {
        install_interface(heap, global_obj, name, proto, ctor);
    }
    for &(tag, name) in TAG_INTERFACES {
        if tag == "slot" {
            continue;
        }
        let tag_proto = heap.alloc_object(Some(html_element));
        install_interface(
            heap,
            global_obj,
            name,
            tag_proto,
            Some((ID_HTML_ELEMENT_CTOR, Some(tag))),
        );
        let key = heap.intern(tag);
        heap.set_prop(tag_protos, key, Value::Obj(tag_proto));
        super::dom_event_fields::install_tag_accessors(heap, tag_proto, tag);
    }
    super::dom_interface_api::install_ui_event_family(heap, global_obj, node_proto, event);
    super::dom_interface_api::install_node_constants(heap, global_obj);
    protos
}

/// Wraps `id` with the most specific interface prototype of its node.
pub(super) fn wrap_node_in(
    doc: &Document,
    id: NodeId,
    node_proto: ObjId,
    heap: &mut Heap,
) -> Value {
    let proto = proto_for_node(doc, id, node_proto, heap);
    wrap_node_with_proto(id, proto, node_proto, heap)
}

fn proto_for_node(doc: &Document, id: NodeId, node_proto: ObjId, heap: &mut Heap) -> ObjId {
    let Some(node) = doc.try_node(id) else {
        return node_proto;
    };
    match &node.kind {
        NodeKind::Element(element) => {
            if element.namespace != megi_core::Namespace::Html {
                return proto_on(heap, node_proto, "__megiProtoElement").unwrap_or(node_proto);
            }
            let tag = element.local_name.to_ascii_lowercase();
            tag_prototype(heap, node_proto, &tag)
                .or_else(|| proto_on(heap, node_proto, "__megiProtoHTMLElement"))
                .unwrap_or(node_proto)
        }
        NodeKind::Text(_) => proto_on(heap, node_proto, "__megiProtoText").unwrap_or(node_proto),
        NodeKind::Comment(_) => {
            proto_on(heap, node_proto, "__megiProtoComment").unwrap_or(node_proto)
        }
        NodeKind::ProcessingInstruction { .. } => {
            proto_on(heap, node_proto, "__megiProtoPI").unwrap_or(node_proto)
        }
        NodeKind::DocumentFragment => {
            let name = if doc.shadow_host(id).is_some() {
                "__megiProtoShadowRoot"
            } else {
                "__megiProtoDocumentFragment"
            };
            proto_on(heap, node_proto, name).unwrap_or(node_proto)
        }
        NodeKind::Document => {
            proto_on(heap, node_proto, "__megiProtoDocument").unwrap_or(node_proto)
        }
        NodeKind::Doctype { .. } => node_proto,
    }
}

/// Stores `tag -> prototype` in the interface map: used both by the built-in
/// HTML interfaces and by autonomous custom element definitions.
pub(super) fn set_tag_prototype(heap: &mut Heap, node_proto: ObjId, tag: &str, proto: ObjId) {
    let map_key = heap.intern("__megiTagProtos");
    let map = match heap.get_prop(node_proto, map_key) {
        Some((Value::Obj(map), _)) => map,
        _ => {
            let map = heap.alloc_object(None);
            heap.set_prop(node_proto, map_key, Value::Obj(map));
            map
        }
    };
    let key = heap.intern(tag);
    heap.set_prop(map, key, Value::Obj(proto));
}

/// Registers a custom element prototype only when it inherits from
/// `HTMLElement.prototype`; otherwise the wrapper would lose the node API.
pub(super) fn set_custom_tag_prototype(
    heap: &mut Heap,
    node_proto: ObjId,
    tag: &str,
    proto: ObjId,
) {
    let html_element = proto_on(heap, node_proto, "__megiProtoHTMLElement");
    let mut current = Some(proto);
    while let Some(id) = current {
        if Some(id) == html_element {
            set_tag_prototype(heap, node_proto, tag, proto);
            return;
        }
        current = heap.object(id).and_then(|object| object.proto);
    }
}

/// Looks up the `tag -> prototype` entry.
pub(super) fn tag_prototype(heap: &mut Heap, node_proto: ObjId, tag: &str) -> Option<ObjId> {
    let map_key = heap.intern("__megiTagProtos");
    let map = match heap.get_prop(node_proto, map_key) {
        Some((Value::Obj(map), _)) => map,
        _ => return None,
    };
    let key = heap.intern(tag);
    match heap.get_prop(map, key) {
        Some((Value::Obj(proto), _)) => Some(proto),
        _ => None,
    }
}

pub(super) fn proto_on(heap: &mut Heap, node_proto: ObjId, name: &str) -> Option<ObjId> {
    let key = heap.intern(name);
    match heap.get_prop(node_proto, key) {
        Some((Value::Obj(id), _)) => Some(id),
        _ => None,
    }
}

/// Prototype object of the global error/interface constructor `name`
/// (so thrown errors satisfy `instanceof` checks).
pub(super) fn error_ctor_prototype(
    heap: &mut Heap,
    global_obj: ObjId,
    name: &str,
) -> Option<ObjId> {
    let key = heap.intern(name);
    match heap.get_prop(global_obj, key) {
        Some((Value::Func(fid), _)) => heap.function(fid).and_then(|f| f.prototype),
        _ => None,
    }
}

/// Raises a DOMException-shaped error (`name` + `message`) through the VM.
pub(super) fn throw_named(vm: &mut Vm, name: &str, message: &str) -> Value {
    let proto = error_ctor_prototype(&mut vm.heap, vm.global_obj, name);
    let obj = vm.heap.alloc_object(proto);
    let name_key = vm.heap.intern("name");
    let name_val = vm.heap.intern(name);
    vm.heap.set_prop(obj, name_key, Value::Str(name_val));
    let message_key = vm.heap.intern("message");
    let message_val = vm.heap.intern(message);
    vm.heap.set_prop(obj, message_key, Value::Str(message_val));
    // Native error constructors have no prototype object; `instanceof`
    // resolves through the `constructor` prop (see exec_instanceof).
    let ctor_id = match name {
        "Error" => Some(90_u16),
        "TypeError" => Some(91),
        "RangeError" => Some(92),
        "ReferenceError" => Some(261),
        _ => None,
    };
    if let Some(id) = ctor_id {
        let ctor_key = vm.heap.intern("constructor");
        vm.heap.set_prop(obj, ctor_key, Value::NativeFunc(id));
    }
    // Error.prototype.toString (native 93) formats `Name: message`, which
    // wrappers/tests observe through String(error).
    let to_string_key = vm.heap.intern("toString");
    vm.heap.set_prop(obj, to_string_key, Value::NativeFunc(93));
    vm.last_error = Some(VmError::Thrown(Value::Obj(obj)));
    Value::Undefined
}

/// Stores every interface prototype on `Node.prototype` for wrapper lookup.
fn store_protos(heap: &mut Heap, node_proto: ObjId, protos: &InterfaceProtos) {
    for (name, proto) in [
        ("__megiProtoElement", protos.element),
        ("__megiProtoHTMLElement", protos.html_element),
        ("__megiProtoHTMLSlotElement", protos.html_slot),
        ("__megiProtoCharacterData", protos.character_data),
        ("__megiProtoText", protos.text),
        ("__megiProtoComment", protos.comment),
        ("__megiProtoPI", protos.processing_instruction),
        ("__megiProtoDocumentFragment", protos.document_fragment),
        ("__megiProtoShadowRoot", protos.shadow_root),
        ("__megiProtoEvent", protos.event),
        ("__megiProtoProgressEvent", protos.progress_event),
        (
            "__megiProtoCustomElementRegistry",
            protos.custom_element_registry,
        ),
        ("__megiProtoDocument", protos.document),
        ("__megiProtoMutationObserver", protos.mutation_observer),
    ] {
        let key = heap.intern(name);
        heap.set_prop(node_proto, key, Value::Obj(proto));
    }
}

/// Creates one interface constructor (`Element`, `ShadowRoot`, …).
pub(super) fn install_interface(
    heap: &mut Heap,
    global_obj: ObjId,
    name: &str,
    proto: ObjId,
    ctor: Option<(u16, Option<&str>)>,
) {
    let body = super::dom_event_ctor::interface_body(heap, ctor);
    let name_id = heap.intern(name);
    // Pass-through constructors must receive caller arguments in their frame
    // registers (the frame copier only copies up to `params.len()`), so they
    // declare two placeholder params; the precompiled body forwards them.
    let params = match ctor {
        Some((_, None)) => vec![
            heap.intern("__megi_ctor_arg0"),
            heap.intern("__megi_ctor_arg1"),
        ],
        _ => Vec::new(),
    };
    let func_id = heap.alloc_function(JsFunction {
        name: Some(name_id),
        params,
        body: FuncBody::Compiled(body),
        captured_env: None,
        prototype: Some(proto),
        bound_this: None,
        bound_args: Vec::new(),
        super_ctor: None,
        props: None,
    });
    heap.set_prop(global_obj, name_id, Value::Func(func_id));
    let ctor_key = heap.intern("constructor");
    heap.set_prop(proto, ctor_key, Value::Func(func_id));
    // WebIDL interface constructors: `prototype` is non-writable/non-configurable.
    heap.mark_sealed_prototype(func_id);
}
