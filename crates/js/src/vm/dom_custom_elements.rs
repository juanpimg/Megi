//! `CustomElementRegistry` for the native VM (WHATWG HTML §4.13).
//!
//! The Boa runtime implemented the registry partly in Rust and partly in a JS
//! prelude. This is a native port: `define` performs the spec's validation in
//! order, stores the definition in [`NativeHostState`], and resolves pending
//! `whenDefined` promises. Element upgrade is driven from the DOM operations.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, NodeId};

use super::Vm;
use super::dom_host_state::{NativeHostState, prop_by_name};
use super::dom_interfaces::throw_named;
use super::heap::Heap;
use super::value::{ObjId, Value};

/// One entry of the `CustomElementRegistry` (HTML §4.13.5.1).
#[derive(Clone, Debug)]
pub struct CustomElementDefinition {
    pub name: String,
    pub constructor: Value,
    pub extends: Option<String>,
    pub observed: Vec<String>,
    /// The constructor's `prototype`, used to upgrade wrappers.
    pub prototype: ObjId,
}

const ID_DEFINE: u16 = 975;
const ID_GET: u16 = 976;
const ID_WHEN_DEFINED: u16 = 977;
const ID_UPGRADE: u16 = 978;

/// Eight names reserved by HTML §4.13.4; they are not valid custom element names.
const RESERVED: &[&str] = &[
    "annotation-xml",
    "color-profile",
    "font-face",
    "font-face-src",
    "font-face-uri",
    "font-face-format",
    "font-face-name",
    "missing-glyph",
];

/// Installs `customElements` and the registry methods.
pub(super) fn install_custom_elements(
    heap: &mut Heap,
    global_obj: ObjId,
    registry_proto: ObjId,
) -> ObjId {
    for (name, id) in [
        ("define", ID_DEFINE),
        ("get", ID_GET),
        ("whenDefined", ID_WHEN_DEFINED),
        ("upgrade", ID_UPGRADE),
    ] {
        let key = heap.intern(name);
        heap.set_prop(registry_proto, key, Value::NativeFunc(id));
    }
    let registry = heap.alloc_object(Some(registry_proto));
    let key = heap.intern("customElements");
    heap.set_prop(global_obj, key, Value::Obj(registry));
    registry
}

/// True for the eight reserved names of HTML §4.13.4.
fn is_reserved(name: &str) -> bool {
    RESERVED.contains(&name)
}

/// HTML §4.13.4: a valid custom element name.
pub(super) fn is_valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    let rest = chars.as_str();
    if !rest.contains('-') {
        return false;
    }
    rest.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
        && !is_reserved(name)
}

/// Dispatches native ids `975..=978`.
pub(super) fn handle_custom_element_api(
    id: u16,
    args: &[Value],
    host_state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    match id {
        ID_DEFINE => define(args, host_state, doc, vm),
        ID_GET => {
            let name = args
                .first()
                .map_or_else(String::new, |value| value.format(&vm.heap));
            if !is_valid_name(&name) {
                return Value::Undefined;
            }
            let constructor = host_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .custom_elements
                .iter()
                .find(|definition| definition.name == name)
                .map(|definition| definition.constructor);
            constructor.unwrap_or(Value::Undefined)
        }
        ID_WHEN_DEFINED => when_defined(args, host_state, vm),
        ID_UPGRADE => Value::Undefined,
        _ => Value::Undefined,
    }
}

fn define(
    args: &[Value],
    host_state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    let name = args
        .first()
        .map_or_else(String::new, |value| value.format(&vm.heap));
    let constructor = args.get(1).copied().unwrap_or(Value::Undefined);

    // WebIDL converts the `CustomElementConstructor` argument before the
    // method body runs, so IsConstructor wins over name validation.
    if !is_constructor(constructor, &vm.heap) {
        return throw_named(vm, "TypeError", "The constructor is not callable");
    }
    // HTML §4.13.5.1 step 2: valid name first inside the algorithm.
    if !is_valid_name(&name) {
        return throw_named(vm, "SyntaxError", "The name is not valid");
    }
    {
        let state = host_state.lock().unwrap_or_else(PoisonError::into_inner);
        // Step 3: name already registered.
        if state
            .custom_elements
            .iter()
            .any(|definition| definition.name == name)
        {
            drop(state);
            return throw_named(vm, "NotSupportedError", "The name has already been used");
        }
        // Step 4: constructor already registered.
        if state
            .custom_elements
            .iter()
            .any(|definition| definition.constructor == constructor)
        {
            drop(state);
            return throw_named(
                vm,
                "NotSupportedError",
                "The constructor has already been used",
            );
        }
        // Step 5: element definition is running.
        if state.custom_element_definition_running {
            drop(state);
            return throw_named(
                vm,
                "NotSupportedError",
                "An element definition is already running",
            );
        }
    }
    // Proxy objects stand in for their target in this VM (no trap dispatch);
    // read `prototype` from the wrapped constructor so definitions still work.
    let target = match constructor {
        Value::Obj(object) => vm
            .heap
            .find_prop_name(object, "proxy")
            .unwrap_or(constructor),
        other => other,
    };
    let prototype = match target {
        Value::Func(func) => Value::Obj(vm.heap.ensure_function_prototype(func)),
        Value::Obj(object) => {
            let key = vm.heap.intern("prototype");
            vm.heap
                .get_prop(object, key)
                .map_or(Value::Undefined, |(v, _)| v)
        }
        _ => Value::Undefined,
    };
    let Value::Obj(prototype) = prototype else {
        return throw_named(vm, "TypeError", "The prototype is not an object");
    };

    // Steps 8-12: read the lifecycle callbacks in order, converting callbacks.
    let mut callbacks: Vec<Option<Value>> = Vec::with_capacity(4);
    for callback in [
        "connectedCallback",
        "disconnectedCallback",
        "adoptedCallback",
        "attributeChangedCallback",
    ] {
        let key = vm.heap.intern(callback);
        let value = vm
            .heap
            .get_prop(prototype, key)
            .map_or(Value::Undefined, |(v, _)| v);
        if !matches!(value, Value::Undefined) && !is_callable(value) {
            return throw_named(vm, "TypeError", "Callback is not callable");
        }
        callbacks.push((!matches!(value, Value::Undefined)).then_some(value));
    }

    // Step 13: observedAttributes only when attributeChangedCallback exists.
    let mut observed = Vec::new();
    if callbacks[3].is_some() {
        let value = match target {
            Value::Func(func) => {
                let key = vm.heap.intern("observedAttributes");
                match vm.heap.function(func).and_then(|f| f.props) {
                    Some(props) => vm
                        .heap
                        .get_prop(props, key)
                        .map_or(Value::Undefined, |(v, _)| v),
                    None => Value::Undefined,
                }
            }
            Value::Obj(object) => {
                let key = vm.heap.intern("observedAttributes");
                vm.heap
                    .get_prop(object, key)
                    .map_or(Value::Undefined, |(v, _)| v)
            }
            _ => Value::Undefined,
        };
        match convert_sequence(value, &mut vm.heap) {
            Ok(list) => observed = list,
            Err(()) => return throw_named(vm, "TypeError", "observedAttributes is not iterable"),
        }
    }

    // Step 15: store the definition and resolve whenDefined promises.
    let extends = args
        .get(2)
        .and_then(|value| match value {
            Value::Obj(options) => prop_by_name(*options, "extends", &vm.heap),
            _ => None,
        })
        .and_then(|value| match value {
            Value::Str(id) => {
                let text = vm.heap.get_str(id).to_owned();
                (!text.is_empty()).then(|| text.to_ascii_lowercase())
            }
            _ => None,
        });
    let mut state = host_state.lock().unwrap_or_else(PoisonError::into_inner);
    let node_proto = state.node_proto;
    let autonomous = extends.is_none();
    state.custom_elements.push(CustomElementDefinition {
        name: name.clone(),
        constructor,
        extends: extends.clone(),
        observed,
        prototype,
    });
    let pending = state
        .when_defined
        .iter()
        .position(|(key, _)| *key == name)
        .map(|index| state.when_defined.remove(index).1);
    drop(state);
    // HTML §4.13.5.1 step 18: upgrade candidates in shadow-including tree
    // order. The tag prototype is installed afterwards so an element that had
    // no wrapper yet is upgraded starting from its standard interface.
    upgrade_candidates(vm, host_state, doc, &name, extends.as_deref(), constructor);
    if autonomous {
        super::dom_interfaces::set_custom_tag_prototype(&mut vm.heap, node_proto, &name, prototype);
    }
    if let Some(promise) = pending {
        vm.resolve_promise_with(promise, Value::Undefined);
    }
    Value::Undefined
}

/// Walks the shadow-including tree and constructs every matching element.
fn upgrade_candidates(
    vm: &mut Vm,
    host_state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    name: &str,
    extends: Option<&str>,
    constructor: Value,
) {
    let Value::Func(constructor) = constructor else {
        return;
    };
    let candidates = {
        let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
        let mut out = Vec::new();
        collect_candidates(&guard, guard.root(), name, extends, 0, &mut out);
        out
    };
    for node in candidates {
        let wrapper = {
            let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
            let node_proto = host_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .node_proto;
            super::dom_interfaces::wrap_node_in(&guard, node, node_proto, &mut vm.heap)
        };
        // Queue instead of calling: the constructor runs once the host native
        // returns, so `super()` inside it reaches the host again (a nested
        // construction during the same host call would find `vm.host` empty).
        vm.queue_callback(constructor, wrapper, Vec::new());
    }
}

fn collect_candidates(
    doc: &Document,
    node: NodeId,
    name: &str,
    extends: Option<&str>,
    depth: usize,
    out: &mut Vec<NodeId>,
) {
    if depth > 4096 {
        return;
    }
    if let Some(element) = doc.try_node(node).and_then(|n| n.as_element()) {
        let matches = match extends {
            Some(ext) => {
                element.local_name.eq_ignore_ascii_case(ext)
                    && element.get_attribute("is") == Some(name)
            }
            None => element.local_name == name,
        };
        if matches {
            out.push(node);
        }
    }
    if let Some(root) = doc.shadow_root(node) {
        collect_candidates(doc, root, name, extends, depth + 1, out);
    }
    let mut child = doc.try_node(node).and_then(|n| n.first_child);
    while let Some(id) = child {
        collect_candidates(doc, id, name, extends, depth + 1, out);
        child = doc.try_node(id).and_then(|n| n.next_sibling);
    }
}

fn when_defined(args: &[Value], host_state: &Arc<Mutex<NativeHostState>>, vm: &mut Vm) -> Value {
    let name = args
        .first()
        .map_or_else(String::new, |value| value.format(&vm.heap));
    if !is_valid_name(&name) {
        let error = exception_object(vm, "SyntaxError", "The name is not valid");
        return super::exec_promise::rejected(error, &mut vm.heap);
    }
    let mut state = host_state.lock().unwrap_or_else(PoisonError::into_inner);
    if state
        .custom_elements
        .iter()
        .any(|definition| definition.name == name)
    {
        return super::exec_promise::fulfilled(Value::Undefined, vm);
    }
    if let Some((_, promise)) = state.when_defined.iter().find(|(key, _)| *key == name) {
        return Value::Obj(*promise);
    }
    let promise = vm.new_pending_promise();
    state.when_defined.push((name, promise));
    Value::Obj(promise)
}

fn is_constructor(value: Value, heap: &Heap) -> bool {
    match value {
        Value::Func(_) => true,
        Value::NativeFunc(id) => matches!(id, 101 | 210..=214 | 241..=245 | 255..=257 | 259),
        // Proxy objects are plain objects in this VM but stand in for a
        // constructor in the fixtures; `__megiCtor` marks built-in ctor objects.
        Value::Obj(obj) => {
            heap.find_prop_name(obj, "proxy").is_some()
                || heap.find_prop_name(obj, "__megiCtor").is_some()
        }
        _ => false,
    }
}

fn is_callable(value: Value) -> bool {
    matches!(value, Value::Func(_) | Value::NativeFunc(_))
}

/// WebIDL §3.2.21 sequence<DOMString> conversion for the common array case.
fn convert_sequence(value: Value, heap: &mut Heap) -> Result<Vec<String>, ()> {
    match value {
        Value::Undefined | Value::Null => Ok(Vec::new()),
        Value::Obj(object) => {
            if let Some(elements) = heap.array_elements(object) {
                return Ok(elements
                    .iter()
                    .map(|element| element.format(heap))
                    .collect());
            }
            Err(())
        }
        _ => Err(()),
    }
}

/// Builds a DOMException-shaped object with `name` and `message`.
fn exception_object(vm: &mut Vm, name: &str, message: &str) -> Value {
    let obj = vm.heap.alloc_object(None);
    let name_key = vm.heap.intern("name");
    let name_val = vm.heap.intern(name);
    vm.heap.set_prop(obj, name_key, Value::Str(name_val));
    let message_key = vm.heap.intern("message");
    let message_val = vm.heap.intern(message);
    vm.heap.set_prop(obj, message_key, Value::Str(message_val));
    Value::Obj(obj)
}
