//! `CustomElementRegistry` for the native VM (WHATWG HTML §4.13).
//!
//! The Boa runtime implemented the registry partly in Rust and partly in a JS
//! prelude. This is a native port: `define` performs the spec's validation in
//! order, stores the definition in [`NativeHostState`], and resolves pending
//! `whenDefined` promises. Element upgrade is driven from the DOM operations.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;

use super::Vm;
use super::dom_host_state::{NativeHostState, prop_by_name};
use super::dom_interfaces::throw_named;
use super::heap::Heap;
use super::value::{ObjId, StrId, Value};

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
    // HTML §4.13.5.1: the definition-running flag is set for the whole
    // algorithm, including OrdinaryGet of callbacks. Save/restore makes a
    // nested define from a Proxy trap behave correctly.
    let previous = {
        let mut state = host_state.lock().unwrap_or_else(PoisonError::into_inner);
        let previous = state.custom_element_definition_running;
        state.custom_element_definition_running = true;
        previous
    };
    let result = define_inner(args, host_state, doc, vm, !previous);
    host_state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .custom_element_definition_running = previous;
    result
}

fn define_inner(
    args: &[Value],
    host_state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
    flag_set_by_caller: bool,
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
        if state.custom_element_definition_running && !flag_set_by_caller {
            drop(state);
            return throw_named(
                vm,
                "NotSupportedError",
                "An element definition is already running",
            );
        }
    }
    // OrdinaryGet on the constructor: a Proxy dispatches its `get` trap
    // (ECMA-262 §10.5.8), otherwise the property is read from the target.
    let prototype = match get_property(vm, constructor, "prototype") {
        Ok(value) => value,
        // A trap routed an exception to an outer handler; it owns the program.
        Err(()) => return Value::Undefined,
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
        let value = match get_property(vm, Value::Obj(prototype), callback) {
            Ok(value) => value,
            Err(()) => return Value::Undefined,
        };
        if !matches!(value, Value::Undefined) && !is_callable(value) {
            return throw_named(vm, "TypeError", "Callback is not callable");
        }
        callbacks.push((!matches!(value, Value::Undefined)).then_some(value));
    }

    // Step 13: observedAttributes only when attributeChangedCallback exists.
    let mut observed = Vec::new();
    if callbacks[3].is_some() {
        let value = match get_property(vm, constructor, "observedAttributes") {
            Ok(value) => value,
            Err(()) => return Value::Undefined,
        };
        match convert_sequence(value, vm) {
            Ok(list) => observed = list,
            Err(SequenceError::NotIterable) => {
                return throw_named(vm, "TypeError", "observedAttributes is not iterable");
            }
            Err(SequenceError::Aborted) => return Value::Undefined,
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
    // Mirror the name into the Document so `:defined` (Selectors §5.4) sees
    // the definition during style matching, exactly as the Boa binding did.
    doc.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .define_custom_element(&name);
    // HTML §4.13.5.1 step 18: upgrade candidates in shadow-including tree
    // order. The tag prototype is installed afterwards so an element that had
    // no wrapper yet is upgraded starting from its standard interface.
    super::dom_upgrade::upgrade_candidates(
        vm,
        host_state,
        doc,
        &name,
        extends.as_deref(),
        constructor,
    );
    if autonomous {
        super::dom_interfaces::set_custom_tag_prototype(&mut vm.heap, node_proto, &name, prototype);
    }
    if let Some(promise) = pending {
        // §4.13.11: whenDefined resolves with the constructor.
        vm.resolve_promise_with(promise, constructor);
    }
    Value::Undefined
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
    if let Some(definition) = state
        .custom_elements
        .iter()
        .find(|definition| definition.name == name)
    {
        let constructor = definition.constructor;
        drop(state);
        return super::exec_promise::fulfilled(constructor, vm);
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

/// Sequence conversion failure: not iterable (TypeError) or a trap routed an
/// exception to an outer handler (stop the algorithm).
enum SequenceError {
    NotIterable,
    Aborted,
}

/// WebIDL §3.2.21 sequence<DOMString> conversion: arrays first, then the
/// `@@iterator` protocol (`__megiIterator` is this VM's symbol key).
fn convert_sequence(value: Value, vm: &mut Vm) -> Result<Vec<String>, SequenceError> {
    match value {
        Value::Undefined | Value::Null => Ok(Vec::new()),
        Value::Obj(object) => {
            if let Some(elements) = vm.heap.array_elements(object) {
                return Ok(elements
                    .iter()
                    .map(|element| element.format(&vm.heap))
                    .collect());
            }
            let method_key = vm.heap.intern("__megiIterator");
            let method = vm
                .heap
                .get_prop(object, method_key)
                .map_or(Value::Undefined, |(value, _)| value);
            let Value::Func(method) = method else {
                return Err(SequenceError::NotIterable);
            };
            let caller = vm.frames.last().map(|frame| (frame.base, frame.pc));
            let iterator = vm.call_callback_with_this(method, Value::Obj(object), Vec::new());
            if vm.frames.last().map(|frame| (frame.base, frame.pc)) != caller {
                return Err(SequenceError::Aborted);
            }
            let Value::Obj(iterator_obj) = iterator else {
                return Err(SequenceError::NotIterable);
            };
            let next_key = vm.heap.intern("next");
            let next = vm
                .heap
                .get_prop(iterator_obj, next_key)
                .map_or(Value::Undefined, |(value, _)| value);
            let Value::Func(next) = next else {
                return Err(SequenceError::NotIterable);
            };
            let mut out = Vec::new();
            for _ in 0..1_000_000 {
                let caller = vm.frames.last().map(|frame| (frame.base, frame.pc));
                let step = vm.call_callback_with_this(next, Value::Obj(iterator_obj), Vec::new());
                if vm.frames.last().map(|frame| (frame.base, frame.pc)) != caller {
                    return Err(SequenceError::Aborted);
                }
                let Value::Obj(step_obj) = step else {
                    return Err(SequenceError::NotIterable);
                };
                let done_key = vm.heap.intern("done");
                let done = vm
                    .heap
                    .get_prop(step_obj, done_key)
                    .map_or(Value::Undefined, |(value, _)| value)
                    .to_bool(&vm.heap);
                if done {
                    return Ok(out);
                }
                let value_key = vm.heap.intern("value");
                let item = vm
                    .heap
                    .get_prop(step_obj, value_key)
                    .map_or(Value::Undefined, |(value, _)| value);
                out.push(item.format(&vm.heap));
            }
            Err(SequenceError::NotIterable)
        }
        _ => Err(SequenceError::NotIterable),
    }
}

/// OrdinaryGet with the Proxy `get` trap (ECMA-262 §10.5.8). The VM's property
/// path has no proxy dispatch, so the registry performs it for the reads that
/// WebIDL and HTML §4.13.5 prescribe.
///
/// `Err(())` means a trap routed an exception to an outer handler: the caller
/// must stop without touching the VM again.
pub(super) fn get_property(vm: &mut Vm, value: Value, key: &str) -> Result<Value, ()> {
    let key_id = vm.heap.intern(key);
    get_property_by_id(vm, value, key_id)
}

fn get_property_by_id(vm: &mut Vm, value: Value, key: StrId) -> Result<Value, ()> {
    if let Value::Obj(object) = value
        && let Some(target) = vm.heap.find_prop_name(object, "proxy")
    {
        let handler = vm
            .heap
            .find_prop_name(object, "handler")
            .unwrap_or(Value::Undefined);
        let get_key = vm.heap.intern("get");
        let trap = match handler {
            Value::Obj(handler_obj) => vm.heap.get_prop(handler_obj, get_key).map(|(v, _)| v),
            _ => None,
        };
        if let Some(Value::Func(trap)) = trap {
            let caller = vm.frames.last().map(|frame| (frame.base, frame.pc));
            let result =
                vm.call_callback_with_this(trap, handler, vec![target, Value::Str(key), value]);
            if vm.frames.last().map(|frame| (frame.base, frame.pc)) != caller {
                return Err(());
            }
            return Ok(result);
        }
        return get_property_by_id(vm, target, key);
    }
    Ok(match value {
        Value::Func(func) => {
            if vm.heap.get_str(key) == "prototype" {
                return Ok(Value::Obj(vm.heap.ensure_function_prototype(func)));
            }
            let props = vm.heap.function(func).and_then(|function| function.props);
            props
                .and_then(|props| vm.heap.get_prop(props, key))
                .map_or(Value::Undefined, |(prop, _)| prop)
        }
        Value::Obj(object) => vm
            .heap
            .get_prop(object, key)
            .map_or(Value::Undefined, |(prop, _)| prop),
        _ => Value::Undefined,
    })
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
