//! `XMLHttpRequest` and `WebSocket` handlers for `DomRuntime`. Split from
//! `dom_net_canvas` for the per-file size cap.

use std::sync::{Arc, Mutex, PoisonError};

use super::Vm;
use super::dom_fetch::read_prop_str;
use super::dom_host_state::{NativeHostState, XhrEntry, prop_by_name};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Shared `XMLHttpRequest.prototype` (created once per realm and stashed
/// on the global under a hidden key for `instanceof` resolution).
fn xhr_prototype(heap: &mut Heap, global_obj: ObjId) -> ObjId {
    let key = heap.intern("__megi_xhr_prototype");
    if let Some((Value::Obj(proto), _)) = heap.get_prop(global_obj, key) {
        return proto;
    }
    let proto = heap.alloc_object(None);
    for (name, fid) in [
        ("open", 405_u16),
        ("setRequestHeader", 406),
        ("send", 407),
        ("getAllResponseHeaders", 408),
        ("getResponseHeader", 409),
        ("abort", 1081),
    ] {
        let pk = heap.intern(name);
        heap.set_prop(proto, pk, Value::NativeFunc(fid));
    }
    let ctor_key = heap.intern("constructor");
    heap.set_prop(proto, ctor_key, Value::NativeFunc(404));
    heap.set_prop(global_obj, key, Value::Obj(proto));
    proto
}

pub(super) fn create_xhr(
    state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
    global_obj: ObjId,
) -> Value {
    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
    let xid = st.next_xhr;
    st.next_xhr = st.next_xhr.saturating_add(1);
    st.xhrs.insert(
        xid,
        XhrEntry {
            method: "GET".to_owned(),
            url: String::new(),
            headers: Vec::new(),
            sync: false,
        },
    );
    drop(st);
    // Instances chain to the shared prototype (methods + constructor);
    // per-instance state stays on the instance itself.
    let proto = xhr_prototype(heap, global_obj);
    let obj = heap.alloc_object(Some(proto));
    let ik = heap.intern("__xhr");
    heap.set_prop(obj, ik, Value::Int(xid as i32));
    for (k, v) in [("readyState", 0_i32), ("status", 0)] {
        let pk = heap.intern(k);
        heap.set_prop(obj, pk, Value::Int(v));
    }
    let empty = heap.intern("");
    for name in ["responseText", "responseType"] {
        let pk = heap.intern(name);
        heap.set_prop(obj, pk, Value::Str(empty));
    }
    let upload = heap.alloc_object(None);
    let uk = heap.intern("upload");
    heap.set_prop(obj, uk, Value::Obj(upload));
    Value::Obj(obj)
}

pub(super) fn handle_xhr_method(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    let Value::Obj(oid) = this_val else {
        return Value::Undefined;
    };
    let Some(xid_v) = prop_by_name(oid, "__xhr", &vm.heap) else {
        return Value::Undefined;
    };
    let xid = xid_v.to_i32(&vm.heap) as u32;
    match id {
        405 => {
            let method = args
                .first()
                .map_or_else(|| "GET".to_owned(), |v| v.format(&vm.heap));
            let url = args.get(1).map_or_else(String::new, |v| v.format(&vm.heap));
            let sync = args.get(2).is_some_and(|v| !v.to_bool(&vm.heap));
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(entry) = st.xhrs.get_mut(&xid) {
                entry.method = method;
                entry.url = url;
                entry.sync = sync;
            }
            let rk = vm.heap.intern("readyState");
            vm.heap.set_prop(oid, rk, Value::Int(1));
        }
        406 => {
            let name = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let val = args.get(1).map_or_else(String::new, |v| v.format(&vm.heap));
            if let Some(entry) = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .xhrs
                .get_mut(&xid)
            {
                entry.headers.push((name, val));
            }
        }
        407 => {
            #[cfg(feature = "native-vm")]
            {
                let (prov, entry) = {
                    let st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    let entry = st
                        .xhrs
                        .get(&xid)
                        .map(|e| (e.method.clone(), e.url.clone(), e.headers.clone(), e.sync));
                    (st.fetch.clone(), entry)
                };
                if let (Some(fetch_fn), Some((method, url, headers, sync))) = (prov, entry) {
                    let body = args
                        .first()
                        .filter(|v| !matches!(v, Value::Undefined | Value::Null))
                        .map(|v| v.format(&vm.heap).into_bytes());
                    let req = crate::host::FetchRequest {
                        url,
                        method,
                        headers,
                        body,
                        redirect: None,
                        credentials: None,
                    };
                    match fetch_fn(req) {
                        Ok(res) => {
                            let sk = vm.heap.intern("status");
                            vm.heap.set_prop(oid, sk, Value::Int(i32::from(res.status)));
                            let rk = vm.heap.intern("readyState");
                            vm.heap.set_prop(oid, rk, Value::Int(4));
                            let body_s = String::from_utf8_lossy(&res.body);
                            let rtk = vm.heap.intern("responseText");
                            let rtv = vm.heap.intern(&body_s);
                            vm.heap.set_prop(oid, rtk, Value::Str(rtv));
                            let raw_hdrs = res
                                .headers
                                .iter()
                                .map(|(k, v)| format!("{k}: {v}\r\n"))
                                .collect::<String>();
                            let rhk = vm.heap.intern("__headers");
                            let rhv = vm.heap.intern(&raw_hdrs);
                            vm.heap.set_prop(oid, rhk, Value::Str(rhv));
                            if let Some(Value::Func(cb)) = prop_by_name(oid, "onload", &vm.heap) {
                                vm.queue_callback(cb, this_val, Vec::new());
                            }
                        }
                        Err(_) => {
                            if sync {
                                // Synchronous XHR: network/CSP/mixed-content
                                // failures throw (XHR §4.6.3), they do not
                                // silently complete with status 0.
                                super::dom_interfaces::throw_named(
                                    vm,
                                    "NetworkError",
                                    "Failed to execute 'send' on 'XMLHttpRequest': network error",
                                );
                            } else if let Some(Value::Func(cb)) =
                                prop_by_name(oid, "onerror", &vm.heap)
                            {
                                vm.queue_callback(cb, this_val, Vec::new());
                            }
                        }
                    }
                }
            }
        }
        408 => {
            let h = read_prop_str(oid, "__headers", &vm.heap).unwrap_or_default();
            return Value::Str(vm.heap.intern(&h));
        }
        409 => {
            let needle = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap).to_ascii_lowercase());
            let raw = read_prop_str(oid, "__headers", &vm.heap).unwrap_or_default();
            for line in raw.lines() {
                if let Some((k, v)) = line.split_once(':')
                    && k.trim().to_ascii_lowercase() == needle
                {
                    return Value::Str(vm.heap.intern(v.trim()));
                }
            }
            return Value::Null;
        }
        1081 => {
            // abort(): terminate the request and reset to UNSENT.
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .xhrs
                .remove(&xid);
            let rk = vm.heap.intern("readyState");
            vm.heap.set_prop(oid, rk, Value::Int(0));
        }
        _ => {}
    }
    Value::Undefined
}

pub(super) fn create_websocket(
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    let url = args
        .first()
        .map_or_else(String::new, |v| v.format(&vm.heap));
    let obj = vm.heap.alloc_object(None);
    let uk = vm.heap.intern("url");
    let uv = vm.heap.intern(&url);
    vm.heap.set_prop(obj, uk, Value::Str(uv));
    let rk = vm.heap.intern("readyState");
    vm.heap.set_prop(obj, rk, Value::Int(0));
    #[cfg(feature = "native-vm")]
    {
        let (prov, under_cap, limit) = {
            let st = state.lock().unwrap_or_else(PoisonError::into_inner);
            (
                st.websocket.clone(),
                st.sockets.len() < st.max_websockets,
                st.max_websockets,
            )
        };
        if !under_cap {
            let message = format!("WebSocket connection limit exceeded ({limit} per document)");
            let state_key = vm.heap.intern("readyState");
            vm.heap.set_prop(obj, state_key, Value::Int(3));
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .ws_errors
                .push((obj, message));
        } else if let Some(ws_fn) = prov {
            match ws_fn(&url) {
                Ok(transport) => {
                    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    let sid = st.next_socket;
                    st.next_socket = st.next_socket.saturating_add(1);
                    st.sockets.insert(sid, transport);
                    st.socket_objs.insert(sid, obj);
                    let ik = vm.heap.intern("__ws");
                    vm.heap.set_prop(obj, ik, Value::Int(sid as i32));
                }
                Err(error) => {
                    let state_key = vm.heap.intern("readyState");
                    vm.heap.set_prop(obj, state_key, Value::Int(3));
                    state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .ws_errors
                        .push((obj, error.to_string()));
                }
            }
        }
    }
    #[cfg(not(feature = "native-vm"))]
    let _ = state;
    for (name, fid) in [("send", 411_u16), ("close", 412)] {
        let pk = vm.heap.intern(name);
        vm.heap.set_prop(obj, pk, Value::NativeFunc(fid));
    }
    Value::Obj(obj)
}

pub(super) fn handle_ws_method(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    #[cfg(feature = "native-vm")]
    if let Value::Obj(oid) = this_val
        && let Some(sid_v) = prop_by_name(oid, "__ws", heap)
    {
        let sid = sid_v.to_i32(heap) as u32;
        if id == 411 {
            let msg = args.first().map_or_else(String::new, |v| v.format(heap));
            if let Some(ws) = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sockets
                .get_mut(&sid)
            {
                let _ = ws.send(&msg);
            }
        } else if let Some(ws) = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sockets
            .get_mut(&sid)
        {
            ws.close();
            let rk = heap.intern("readyState");
            heap.set_prop(oid, rk, Value::Int(3));
        }
    }
    #[cfg(not(feature = "native-vm"))]
    let _ = (id, this_val, args, state, heap);
    Value::Undefined
}

/// Real `abort` Event instance for signal dispatch: Event-prototype
/// chained, marked, targeting the signal.
fn abort_event(vm: &mut Vm, state: &Arc<Mutex<NativeHostState>>, signal: ObjId) -> Value {
    let proto = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        match prop_by_name(st.node_proto, "__megiProtoEvent", &vm.heap) {
            Some(Value::Obj(proto)) => Some(proto),
            _ => None,
        }
    };
    let ev = vm.heap.alloc_object(proto);
    for (name, value) in [
        ("type", Value::Str(vm.heap.intern("abort"))),
        ("target", Value::Obj(signal)),
        ("__megi_event", Value::Bool(true)),
        ("bubbles", Value::Bool(false)),
        ("cancelable", Value::Bool(false)),
        ("defaultPrevented", Value::Bool(false)),
        ("eventPhase", Value::Int(0)),
    ] {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(ev, key, value);
    }
    Value::Obj(ev)
}

/// AbortController/AbortSignal natives (621/622/663/665): controller
/// construction, abort with listener removal + synchronous dispatch, and
/// signal listener registration (late registration notified immediately).
pub(super) fn handle_abort_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    match id {
        621 => {
            // AbortController constructor (DOM §4.1): { signal, abort() }.
            let signal = vm.heap.alloc_object(None);
            let aborted_key = vm.heap.intern("aborted");
            vm.heap.set_prop(signal, aborted_key, Value::Bool(false));
            for (name, mid) in [("addEventListener", 663_u16), ("removeEventListener", 665)] {
                let key = vm.heap.intern(name);
                vm.heap.set_prop(signal, key, Value::NativeFunc(mid));
            }
            let controller = vm.heap.alloc_object(None);
            let signal_key = vm.heap.intern("signal");
            vm.heap.set_prop(controller, signal_key, Value::Obj(signal));
            let abort_key = vm.heap.intern("abort");
            vm.heap
                .set_prop(controller, abort_key, Value::NativeFunc(622));
            Value::Obj(controller)
        }
        622 => {
            if let Value::Obj(controller) = this_val
                && let Some(Value::Obj(signal)) = prop_by_name(controller, "signal", &vm.heap)
            {
                let aborted_key = vm.heap.intern("aborted");
                vm.heap.set_prop(signal, aborted_key, Value::Bool(true));
                let reason_key = vm.heap.intern("reason");
                let reason = args
                    .first()
                    .copied()
                    .unwrap_or_else(|| Value::Str(vm.heap.intern("AbortError")));
                vm.heap.set_prop(signal, reason_key, reason);
                // DOM §4.1: aborting removes every listener registered with
                // this signal, then dispatches a real abort Event to the
                // signal's own listeners (synchronously, like the prelude).
                let listeners = {
                    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    for list in st.listeners.values_mut() {
                        list.retain(|entry| entry.signal_obj != Some(signal));
                    }
                    st.signal_listeners
                        .get(&signal)
                        .cloned()
                        .unwrap_or_default()
                };
                if !listeners.is_empty() {
                    let ev = abort_event(vm, state, signal);
                    for func in listeners {
                        vm.call_callback_with_this(func, Value::Obj(signal), vec![ev]);
                        let _ = vm.last_error.take();
                    }
                }
            }
            Value::Undefined
        }
        663 => {
            // AbortSignal.addEventListener("abort", fn) (native fallback;
            // the prelude AbortSignal normally replaces this).
            if let (Value::Obj(signal), Some(Value::Func(func))) = (this_val, args.get(1).copied())
            {
                let ty = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                if ty == "abort" {
                    let aborted = prop_by_name(signal, "aborted", &vm.heap)
                        .is_some_and(|v| v.to_bool(&vm.heap));
                    if aborted {
                        // Registered after abort: notified immediately with
                        // a real abort Event (the prelude does the same).
                        let ev = abort_event(vm, state, signal);
                        vm.call_callback_with_this(func, Value::Obj(signal), vec![ev]);
                        let _ = vm.last_error.take();
                    } else {
                        state
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .signal_listeners
                            .entry(signal)
                            .or_default()
                            .push(func);
                    }
                }
            }
            Value::Undefined
        }
        665 => {
            if let (Value::Obj(signal), Some(Value::Func(func))) = (this_val, args.get(1).copied())
            {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(list) = st.signal_listeners.get_mut(&signal) {
                    list.retain(|f| *f != func);
                }
            }
            Value::Undefined
        }
        _ => Value::Undefined,
    }
}
