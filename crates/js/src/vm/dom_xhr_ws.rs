//! `XMLHttpRequest` and `WebSocket` handlers for `DomRuntime`. Split from
//! `dom_net_canvas` for the per-file size cap.

use std::sync::{Arc, Mutex, PoisonError};

use super::Vm;
use super::dom_fetch::read_prop_str;
use super::dom_host_state::{NativeHostState, XhrEntry, prop_by_name};
use super::heap::Heap;
use super::value::Value;

pub(super) fn create_xhr(state: &Arc<Mutex<NativeHostState>>, heap: &mut Heap) -> Value {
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
    let obj = heap.alloc_object(None);
    let ik = heap.intern("__xhr");
    heap.set_prop(obj, ik, Value::Int(xid as i32));
    for (k, v) in [("readyState", 0_i32), ("status", 0)] {
        let pk = heap.intern(k);
        heap.set_prop(obj, pk, Value::Int(v));
    }
    let rtk = heap.intern("responseText");
    let empty = heap.intern("");
    heap.set_prop(obj, rtk, Value::Str(empty));
    for (name, fid) in [
        ("open", 405_u16),
        ("setRequestHeader", 406),
        ("send", 407),
        ("getAllResponseHeaders", 408),
        ("getResponseHeader", 409),
    ] {
        let pk = heap.intern(name);
        heap.set_prop(obj, pk, Value::NativeFunc(fid));
    }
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
            #[cfg(any(feature = "js", feature = "native-vm"))]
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
    #[cfg(any(feature = "js", feature = "native-vm"))]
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
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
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
    #[cfg(any(feature = "js", feature = "native-vm"))]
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
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (id, this_val, args, state, heap);
    Value::Undefined
}
