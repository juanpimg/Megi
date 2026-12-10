//! Cross-realm `<iframe>` bridge for the native VM (WHATWG HTML §4.12.5 / DOM §2.9).
//!
//! Child realms are full `DomRuntime`s held in the parent `NativeHostState`.
//! Parent-side accessors (`contentDocument`/`contentWindow`) return
//! parent-realm proxy objects whose native methods operate on the child
//! document through the shared state map. Messages move as JSON text plus
//! sender origin, delivered at the frame checkpoint (`run_frame_tasks`).

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Attribute, Document, NodeId};

use super::Vm;
use super::dom_host_state::{NativeHostState, node_from, prop_by_name};
use super::dom_runtime::DomRuntime;
use super::heap::Heap;
use super::value::Value;

/// One live child `<iframe>` realm.
pub(crate) struct ChildFrameState {
    pub runtime: DomRuntime,
    pub sandbox: crate::host::SandboxFlags,
    pub url: String,
    pub scripts_ran: bool,
    /// Child-to-parent messages: (JSON text, sender origin).
    pub parent_inbox: Arc<Mutex<Vec<(String, String)>>>,
}

fn pack(node: NodeId) -> Value {
    Value::from_f64(f64::from(node.get()))
}

fn unpack(value: Option<Value>, heap: &Heap) -> Option<NodeId> {
    let raw = value?.to_f64(heap);
    if !raw.is_finite() || raw < 0.0 || raw > f64::from(u32::MAX) {
        return None;
    }
    NodeId::from_raw(raw as u32)
}

/// Builds a child realm: installs `parent`/`top` postMessage proxies and
/// applies sandbox opacity to origin surfaces.
pub(crate) fn make_child_frame(
    child_doc: Document,
    url: String,
    sandbox: crate::host::SandboxFlags,
) -> ChildFrameState {
    let opaque = !sandbox.allow_same_origin;
    let parent_inbox = Arc::new(Mutex::new(Vec::new()));
    let mut runtime = DomRuntime::new(child_doc, url.clone());
    {
        let child_state = runtime.host_state();
        let mut st = child_state.lock().unwrap_or_else(PoisonError::into_inner);
        st.opaque_origin = opaque;
        st.parent_inbox = Arc::clone(&parent_inbox);
    }
    if opaque {
        // Sandboxed opaque origin: location.origin and window.origin read "null".
        let loc =
            prop_by_name(runtime.vm.global_obj, "location", &runtime.vm.heap).and_then(
                |v| match v {
                    Value::Obj(id) => Some(id),
                    _ => None,
                },
            );
        if let Some(loc) = loc {
            let origin_key = runtime.vm.heap.intern("origin");
            let null_id = runtime.vm.heap.intern("null");
            runtime
                .vm
                .heap
                .set_prop(loc, origin_key, Value::Str(null_id));
        }
        let origin_key = runtime.vm.heap.intern("origin");
        let null_id = runtime.vm.heap.intern("null");
        runtime
            .vm
            .heap
            .set_prop(runtime.vm.global_obj, origin_key, Value::Str(null_id));
    }
    // window.parent / window.top: cross-realm postMessage proxies (§10.2.4).
    for name in ["parent", "top"] {
        let proxy = runtime.vm.heap.alloc_object(None);
        let marker = runtime.vm.heap.intern("__megiParentProxy");
        runtime.vm.heap.set_prop(proxy, marker, Value::Bool(true));
        let pm = runtime.vm.heap.intern("postMessage");
        runtime.vm.heap.set_prop(proxy, pm, Value::NativeFunc(650));
        let key = runtime.vm.heap.intern(name);
        runtime
            .vm
            .heap
            .set_prop(runtime.vm.global_obj, key, Value::Obj(proxy));
    }
    ChildFrameState {
        runtime,
        sandbox,
        url,
        scripts_ran: false,
        parent_inbox,
    }
}

/// Ensures a child realm exists for `iframe` in the parent document,
/// creating it from srcdoc/src on first access. Returns true if present.
pub(crate) fn ensure_child_frame(
    state: &Arc<Mutex<NativeHostState>>,
    parent_doc: &Document,
    iframe: NodeId,
) -> bool {
    {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        if st.child_frames.contains_key(&iframe) {
            return true;
        }
    }
    let Some(element) = parent_doc.try_node(iframe).and_then(|n| n.as_element()) else {
        return false;
    };
    let sandbox = element.get_attribute("sandbox").map_or_else(
        crate::host::SandboxFlags::default,
        crate::host::SandboxFlags::from_attribute,
    );
    let (url, child_doc) = if let Some(srcdoc) = element.get_attribute("srcdoc") {
        (
            "about:srcdoc".to_owned(),
            megi_html::parse_document(srcdoc, false),
        )
    } else if let Some(src) = element.get_attribute("src") {
        let loader = {
            #[cfg(any(feature = "js", feature = "native-vm"))]
            {
                state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .frame_loader
                    .clone()
            }
            #[cfg(not(any(feature = "js", feature = "native-vm")))]
            {
                None
            }
        };
        // The render loader expects an absolute URL: resolve like the Boa
        // frame bridge did (host.resolve_url against the document URL).
        let resolved_src = {
            #[cfg(any(feature = "js", feature = "native-vm"))]
            {
                let base = state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .url
                    .clone();
                crate::host::resolve_url_against(&base, src)
            }
            #[cfg(not(any(feature = "js", feature = "native-vm")))]
            {
                src.to_owned()
            }
        };
        match loader {
            Some(load) => match load(&resolved_src) {
                Ok((resolved, html)) => (resolved, megi_html::parse_document(&html, false)),
                Err(_) => ("about:blank".to_owned(), Document::new()),
            },
            None => ("about:blank".to_owned(), Document::new()),
        }
    } else {
        ("about:blank".to_owned(), Document::new())
    };
    let child = make_child_frame(child_doc, url, sandbox);
    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
    st.child_frames.entry(iframe).or_insert(child);
    true
}

fn frame_origin(state: &NativeHostState, iframe: NodeId) -> Option<String> {
    let frame = state.child_frames.get(&iframe)?;
    Some(crate::host::origin_for_url(
        &frame.url,
        !frame.sandbox.allow_same_origin,
    ))
}

fn same_origin(state: &NativeHostState, iframe: NodeId) -> bool {
    let Some(frame) = state.child_frames.get(&iframe) else {
        return false;
    };
    if frame.url == "about:srcdoc" || frame.url == "about:blank" {
        return true;
    }
    if !frame.sandbox.allow_same_origin {
        return false;
    }
    let child_origin = crate::host::origin_for_url(&frame.url, false);
    let parent_origin = crate::host::origin_for_url(&state.url, state.opaque_origin);
    child_origin == parent_origin
}

/// Proxy object for a child document node, cached per (iframe, node).
fn child_node_proxy(
    vm: &mut Vm,
    state: &Arc<Mutex<NativeHostState>>,
    iframe: NodeId,
    child_node: NodeId,
) -> Value {
    {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(existing) = st.frame_node_proxies.get(&(iframe, child_node)) {
            return Value::Obj(*existing);
        }
    }
    let obj = vm.heap.alloc_object(None);
    let iframe_key = vm.heap.intern("__iframeNode");
    vm.heap.set_prop(obj, iframe_key, pack(iframe));
    let child_key = vm.heap.intern("__childNode");
    vm.heap.set_prop(obj, child_key, pack(child_node));
    for (name, id) in [
        ("setAttribute", 652_u16),
        ("getAttribute", 653),
        ("appendChild", 659),
        ("querySelector", 660),
        ("querySelectorAll", 661),
    ] {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(obj, key, Value::NativeFunc(id));
    }
    let key = vm.heap.intern("textContent");
    let aid = vm.heap.alloc_accessor(super::value::Accessor {
        get: Some(Value::NativeFunc(654)),
        set: Some(Value::NativeFunc(655)),
    });
    vm.heap.set_prop(obj, key, Value::Accessor(aid));
    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = st.frame_node_proxies.get(&(iframe, child_node)) {
        return Value::Obj(*existing);
    }
    st.frame_node_proxies.insert((iframe, child_node), obj);
    Value::Obj(obj)
}

/// Resolves the child document for a proxy's `__iframeNode` property.
fn child_doc_for(
    state: &Arc<Mutex<NativeHostState>>,
    iframe: NodeId,
) -> Option<Arc<Mutex<Document>>> {
    let st = state.lock().unwrap_or_else(PoisonError::into_inner);
    st.child_frames.get(&iframe).map(|f| f.runtime.document())
}

/// Handles native ids `646..=661` (frame accessors, proxies, postMessage).
pub(super) fn handle_frame_bridge_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    match id {
        646 => {
            // HTMLIFrameElement.contentDocument
            let Some(iframe) = node_from(this_val, &vm.heap) else {
                return Value::Null;
            };
            {
                let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                if !ensure_child_frame(state, &guard, iframe) {
                    return Value::Null;
                }
            }
            let allowed = {
                let st = state.lock().unwrap_or_else(PoisonError::into_inner);
                same_origin(&st, iframe)
            };
            if !allowed {
                return Value::Null;
            }
            if let Some(cached) = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .frame_doc_proxies
                .get(&iframe)
                .copied()
            {
                return Value::Obj(cached);
            }
            let proxy = vm.heap.alloc_object(None);
            let iframe_key = vm.heap.intern("__iframeNode");
            vm.heap.set_prop(proxy, iframe_key, pack(iframe));
            for name in ["body", "head", "documentElement"] {
                let child_node = child_doc_for(state, iframe).and_then(|cdoc| {
                    let guard = cdoc.lock().unwrap_or_else(PoisonError::into_inner);
                    match name {
                        "body" => guard.body(),
                        "head" => guard.head(),
                        _ => guard.document_element(),
                    }
                });
                let key = vm.heap.intern(name);
                let value =
                    child_node.map_or(Value::Null, |n| child_node_proxy(vm, state, iframe, n));
                vm.heap.set_prop(proxy, key, value);
            }
            for (name, mid) in [
                ("getElementById", 656_u16),
                ("querySelector", 657),
                ("querySelectorAll", 658),
            ] {
                let key = vm.heap.intern(name);
                vm.heap.set_prop(proxy, key, Value::NativeFunc(mid));
            }
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .frame_doc_proxies
                .insert(iframe, proxy);
            Value::Obj(proxy)
        }
        647 => {
            // HTMLIFrameElement.contentWindow
            let Some(iframe) = node_from(this_val, &vm.heap) else {
                return Value::Null;
            };
            {
                let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                if !ensure_child_frame(state, &guard, iframe) {
                    return Value::Null;
                }
            }
            if let Some(cached) = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .frame_window_proxies
                .get(&iframe)
                .copied()
            {
                return Value::Obj(cached);
            }
            let proxy = vm.heap.alloc_object(None);
            let iframe_key = vm.heap.intern("__iframeNode");
            vm.heap.set_prop(proxy, iframe_key, pack(iframe));
            let pm = vm.heap.intern("postMessage");
            vm.heap.set_prop(proxy, pm, Value::NativeFunc(651));
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .frame_window_proxies
                .insert(iframe, proxy);
            Value::Obj(proxy)
        }
        650 => {
            // Child window.parent.postMessage(message, targetOrigin)
            let payload = match args.first().copied() {
                Some(
                    v @ (Value::Obj(_)
                    | Value::Str(_)
                    | Value::Int(_)
                    | Value::Num(_)
                    | Value::Bool(_)),
                ) => super::exec_json::json_builtin(38, &[v], &mut vm.heap).format(&vm.heap),
                Some(v) => v.format(&vm.heap),
                None => String::new(),
            };
            let (origin, inbox) = {
                let st = state.lock().unwrap_or_else(PoisonError::into_inner);
                (
                    crate::host::origin_for_url(&st.url, st.opaque_origin),
                    Arc::clone(&st.parent_inbox),
                )
            };
            inbox
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((payload, origin));
            Value::Undefined
        }
        651 => {
            // Parent-side contentWindow.postMessage(message, targetOrigin)
            let Value::Obj(proxy) = this_val else {
                return Value::Undefined;
            };
            let iframe_prop = prop_by_name(proxy, "__iframeNode", &vm.heap);
            let Some(iframe) = unpack(iframe_prop, &vm.heap) else {
                return Value::Undefined;
            };
            let target_origin = args.get(1).map_or_else(String::new, |v| v.format(&vm.heap));
            let payload = match args.first().copied() {
                Some(
                    v @ (Value::Obj(_)
                    | Value::Str(_)
                    | Value::Int(_)
                    | Value::Num(_)
                    | Value::Bool(_)),
                ) => super::exec_json::json_builtin(38, &[v], &mut vm.heap).format(&vm.heap),
                Some(v) => v.format(&vm.heap),
                None => String::new(),
            };
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let child_origin = frame_origin(&st, iframe).unwrap_or_else(|| "null".to_owned());
            let sender_origin = crate::host::origin_for_url(&st.url, st.opaque_origin);
            if target_origin == "*"
                || target_origin == child_origin
                || (child_origin == "null" && target_origin == "null")
            {
                st.frame_inboxes
                    .entry(iframe)
                    .or_default()
                    .push((payload, sender_origin));
            }
            Value::Undefined
        }
        652..=661 => handle_child_proxy_op(id, this_val, args, state, vm),
        _ => Value::Undefined,
    }
}

fn proxy_iframe(this_val: Value, heap: &Heap) -> Option<NodeId> {
    let Value::Obj(obj) = this_val else {
        return None;
    };
    unpack(prop_by_name(obj, "__iframeNode", heap), heap)
}

fn handle_child_proxy_op(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    let Some(iframe) = proxy_iframe(this_val, &vm.heap) else {
        return Value::Undefined;
    };
    let Some(child_doc) = child_doc_for(state, iframe) else {
        return Value::Null;
    };
    let child_node_of = |heap: &Heap| -> Option<NodeId> {
        let Value::Obj(obj) = this_val else {
            return None;
        };
        unpack(prop_by_name(obj, "__childNode", heap), heap)
    };
    match id {
        652 => {
            // childNode.setAttribute(name, value)
            if let (Some(node), Some(name)) = (
                child_node_of(&vm.heap),
                args.first().map(|v| v.format(&vm.heap)),
            ) {
                let value = args.get(1).map_or_else(String::new, |v| v.format(&vm.heap));
                let mut guard = child_doc.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(el) = guard.try_node_mut(node).and_then(|n| n.as_element_mut()) {
                    el.set_attribute(Attribute::new(&name, &value), true);
                }
            }
            Value::Undefined
        }
        653 => {
            let name = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let value = child_node_of(&vm.heap).and_then(|node| {
                let guard = child_doc.lock().unwrap_or_else(PoisonError::into_inner);
                guard
                    .try_node(node)
                    .and_then(|n| n.as_element())
                    .and_then(|e| e.get_attribute(&name))
                    .map(str::to_owned)
            });
            value.map_or(Value::Null, |v| Value::Str(vm.heap.intern(&v)))
        }
        654 => {
            let text = child_node_of(&vm.heap).map_or_else(String::new, |node| {
                child_doc
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .text_content(node)
            });
            Value::Str(vm.heap.intern(&text))
        }
        655 => {
            if let Some(node) = child_node_of(&vm.heap) {
                let value = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                let _ = child_doc
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .set_text_content(node, &value);
            }
            Value::Undefined
        }
        656 => {
            // contentDocument.getElementById(id)
            let needle = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let found = {
                let guard = child_doc.lock().unwrap_or_else(PoisonError::into_inner);
                guard.get_element_by_id(&needle)
            };
            found.map_or(Value::Null, |node| {
                child_node_proxy(vm, state, iframe, node)
            })
        }
        657 | 658 => {
            // contentDocument.querySelector(All)(selector): simple #id/.class/tag
            // via the shared document query helper.
            let selector = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let nodes = {
                let guard = child_doc.lock().unwrap_or_else(PoisonError::into_inner);
                super::dom_host_state::query_selector(&guard, &selector)
            };
            if id == 657 {
                nodes.first().copied().map_or(Value::Null, |node| {
                    child_node_proxy(vm, state, iframe, node)
                })
            } else {
                let wrapped: Vec<Value> = nodes
                    .iter()
                    .map(|&node| child_node_proxy(vm, state, iframe, node))
                    .collect();
                Value::Obj(vm.heap.alloc_array(wrapped))
            }
        }
        659 => {
            // childNode.appendChild(childProxy)
            let Some(parent) = child_node_of(&vm.heap) else {
                return Value::Undefined;
            };
            let child_arg = args.first().copied().unwrap_or(Value::Undefined);
            let Some(child) = (match child_arg {
                Value::Obj(o) => unpack(prop_by_name(o, "__childNode", &vm.heap), &vm.heap),
                _ => None,
            }) else {
                return Value::Undefined;
            };
            let mut guard = child_doc.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = guard.insert_node(parent, child, None);
            child_arg
        }
        660 | 661 => {
            // childNode.querySelector(All)(selector) scoped to the subtree.
            let selector = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let Some(scope) = child_node_of(&vm.heap) else {
                return Value::Undefined;
            };
            let nodes = {
                let guard = child_doc.lock().unwrap_or_else(PoisonError::into_inner);
                super::dom_host_state::query_selector(&guard, &selector)
                    .into_iter()
                    .filter(|candidate| {
                        guard
                            .descendants(scope)
                            .any(|descendant| descendant == *candidate)
                    })
                    .collect::<Vec<_>>()
            };
            if id == 660 {
                nodes.first().copied().map_or(Value::Null, |node| {
                    child_node_proxy(vm, state, iframe, node)
                })
            } else {
                let wrapped: Vec<Value> = nodes
                    .iter()
                    .map(|&node| child_node_proxy(vm, state, iframe, node))
                    .collect();
                Value::Obj(vm.heap.alloc_array(wrapped))
            }
        }
        _ => Value::Undefined,
    }
}

/// Builds a `message` event object in `vm`'s realm for delivery.
pub(crate) fn make_message_event(vm: &mut Vm, data_json: &str, origin: &str) -> Value {
    let ev = vm.heap.alloc_object(None);
    let type_key = vm.heap.intern("type");
    let type_id = vm.heap.intern("message");
    vm.heap.set_prop(ev, type_key, Value::Str(type_id));
    let data_value = {
        let text = Value::Str(vm.heap.intern(data_json));
        match super::exec_json::json_builtin(37, &[text], &mut vm.heap) {
            Value::Undefined => Value::Str(vm.heap.intern(data_json)),
            other => other,
        }
    };
    let data_key = vm.heap.intern("data");
    vm.heap.set_prop(ev, data_key, data_value);
    let origin_key = vm.heap.intern("origin");
    let origin_id = vm.heap.intern(origin);
    vm.heap.set_prop(ev, origin_key, Value::Str(origin_id));
    Value::Obj(ev)
}
