//! Network (`fetch`, `XMLHttpRequest`, `WebSocket`), Canvas 2D, and `requestAnimationFrame`
//! handlers for `DomRuntime`. Zero `boa_engine`, zero `unsafe`.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;

use super::Vm;
use super::dom_host_state::{NativeHostState, XhrEntry, node_from, prop_by_name};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Dispatches native ids `401..=419 | 427..=430`.
pub(super) fn handle_net_canvas_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    match id {
        401 => handle_fetch(args, state, vm),
        402 | 403 => handle_fetch_response_method(id, this_val, &mut vm.heap),
        404 => create_xhr(state, &mut vm.heap),
        405..=409 => handle_xhr_method(id, this_val, args, state, vm),
        410 => create_websocket(args, state, vm),
        411 | 412 => handle_ws_method(id, this_val, args, state, &mut vm.heap),
        413 => handle_get_context(this_val, args, state, doc, &mut vm.heap),
        414..=417 | 427..=430 => handle_canvas_op(id, this_val, args, state, &mut vm.heap),
        418 => {
            let Some(Value::Func(func)) = args.first().copied() else {
                return Value::Int(0);
            };
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let rid = st.next_raf;
            st.next_raf = st.next_raf.saturating_add(1);
            st.raf_timers.push((rid, func));
            Value::Int(rid as i32)
        }
        419 => {
            let rid = args.first().map_or(0, |v| v.to_i32(&vm.heap));
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.raf_timers.retain(|(id, _)| *id as i32 != rid);
            Value::Undefined
        }
        _ => Value::Undefined,
    }
}

fn fulfilled_promise(value: Value, heap: &mut Heap) -> Value {
    let obj = heap.alloc_object(None);
    let vk = heap.intern("__value");
    heap.set_prop(obj, vk, value);
    let tk = heap.intern("then");
    heap.set_prop(obj, tk, Value::NativeFunc(100));
    Value::Obj(obj)
}

fn read_prop_str(obj: ObjId, key: &str, heap: &Heap) -> Option<String> {
    prop_by_name(obj, key, heap).map(|v| v.format(heap))
}

/// WHATWG URL §5: resolve a same-origin path against the document URL. The
/// JS crate has no `net` dependency (DAG §3), so only the base origin is needed
/// here; the embedder's provider parses and validates the full URL.
fn resolve_fetch_url(base: &str, input: &str) -> String {
    if input.contains("://") || input.starts_with("data:") || input.starts_with("file:") {
        return input.to_owned();
    }
    if let Some(marker) = base.find("://")
        && let Some(slash) = base[marker + 3..].find('/')
    {
        let origin = &base[..marker + 3 + slash];
        if let Some(path) = input.strip_prefix('/') {
            return format!("{origin}/{path}");
        }
    }
    input.to_owned()
}

fn handle_fetch(args: &[Value], state: &Arc<Mutex<NativeHostState>>, vm: &mut Vm) -> Value {
    let raw_url = args
        .first()
        .map_or_else(String::new, |v| v.format(&vm.heap));
    let url = {
        let host = state.lock().unwrap_or_else(PoisonError::into_inner);
        resolve_fetch_url(&host.url, &raw_url)
    };
    #[cfg(any(feature = "js", feature = "native-vm"))]
    let prov = state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .fetch
        .clone();
    #[cfg(any(feature = "js", feature = "native-vm"))]
    if let Some(fetch_fn) = prov {
        let (method, body, headers) = if let Some(Value::Obj(init)) = args.get(1).copied() {
            let m = read_prop_str(init, "method", &vm.heap).unwrap_or_else(|| "GET".to_owned());
            let b = read_prop_str(init, "body", &vm.heap).map(String::into_bytes);
            (m, b, Vec::new())
        } else {
            ("GET".to_owned(), None, Vec::new())
        };
        let req = crate::host::FetchRequest {
            url: url.clone(),
            method,
            headers,
            body,
            redirect: None,
            credentials: None,
        };
        match fetch_fn(req) {
            Ok(res) => {
                let resp = build_fetch_response_obj(
                    res.status,
                    &res.status_text,
                    &res.url,
                    &String::from_utf8_lossy(&res.body),
                    &res.headers,
                    &mut vm.heap,
                );
                return fulfilled_promise(resp, &mut vm.heap);
            }
            Err(err) => {
                let message = Value::Str(vm.heap.intern(&format!("fetch failed: {err}")));
                let error = super::exec_collections::error_builtin(
                    91,
                    Value::Undefined,
                    &[message],
                    &mut vm.heap,
                );
                return super::exec_promise::rejected(error, &mut vm.heap);
            }
        }
    }
    let _ = state;
    let body = vm.fetch_response_body.clone().unwrap_or_default();
    let resp = build_fetch_response_obj(200, "OK", &url, &body, &[], &mut vm.heap);
    fulfilled_promise(resp, &mut vm.heap)
}

fn build_fetch_response_obj(
    status: u16,
    status_text: &str,
    url: &str,
    body: &str,
    headers: &[(String, String)],
    heap: &mut Heap,
) -> Value {
    let obj = heap.alloc_object(None);
    let ok = (200..300).contains(&status);
    let okk = heap.intern("ok");
    heap.set_prop(obj, okk, Value::Bool(ok));
    let sk = heap.intern("status");
    heap.set_prop(obj, sk, Value::Int(i32::from(status)));
    for (k, v) in [("statusText", status_text), ("url", url), ("__body", body)] {
        let pk = heap.intern(k);
        let pv = heap.intern(v);
        heap.set_prop(obj, pk, Value::Str(pv));
    }
    let hobj = heap.alloc_object(None);
    for (hk, hv) in headers {
        let pk = heap.intern(&hk.to_ascii_lowercase());
        let pv = heap.intern(hv);
        heap.set_prop(hobj, pk, Value::Str(pv));
    }
    let hkey = heap.intern("headers");
    heap.set_prop(obj, hkey, Value::Obj(hobj));
    let tk = heap.intern("text");
    heap.set_prop(obj, tk, Value::NativeFunc(402));
    let jk = heap.intern("json");
    heap.set_prop(obj, jk, Value::NativeFunc(403));
    Value::Obj(obj)
}

fn handle_fetch_response_method(id: u16, this_val: Value, heap: &mut Heap) -> Value {
    let Value::Obj(oid) = this_val else {
        return fulfilled_promise(Value::Undefined, heap);
    };
    let body = read_prop_str(oid, "__body", heap).unwrap_or_default();
    let bv = Value::Str(heap.intern(&body));
    if id == 402 {
        return fulfilled_promise(bv, heap);
    }
    let parsed = super::exec_json::json_builtin(37, &[bv], heap);
    fulfilled_promise(parsed, heap)
}

fn create_xhr(state: &Arc<Mutex<NativeHostState>>, heap: &mut Heap) -> Value {
    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
    let xid = st.next_xhr;
    st.next_xhr = st.next_xhr.saturating_add(1);
    st.xhrs.insert(
        xid,
        XhrEntry {
            method: "GET".to_owned(),
            url: String::new(),
            headers: Vec::new(),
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

fn handle_xhr_method(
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
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(entry) = st.xhrs.get_mut(&xid) {
                entry.method = method;
                entry.url = url;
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
                        .map(|e| (e.method.clone(), e.url.clone(), e.headers.clone()));
                    (st.fetch.clone(), entry)
                };
                if let (Some(fetch_fn), Some((method, url, headers))) = (prov, entry) {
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
                            if let Some(Value::Func(cb)) = prop_by_name(oid, "onerror", &vm.heap) {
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

fn create_websocket(args: &[Value], state: &Arc<Mutex<NativeHostState>>, vm: &mut Vm) -> Value {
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

fn handle_ws_method(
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

fn handle_get_context(
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Value {
    let kind = args.first().map_or_else(String::new, |v| v.format(heap));
    if kind != "2d" {
        return Value::Null;
    }
    let Some(nid) = node_from(this_val, heap) else {
        return Value::Null;
    };
    #[cfg(any(feature = "js", feature = "native-vm"))]
    {
        let (w, h) = {
            let d = doc.lock().unwrap_or_else(PoisonError::into_inner);
            let el = d.try_node(nid).and_then(|n| n.as_element());
            let parse_dim = |attr: &str, def: u32| {
                el.and_then(|e| e.get_attribute(attr))
                    .and_then(|v| v.trim().parse::<u32>().ok())
                    .filter(|&n| n > 0)
                    .unwrap_or(def)
            };
            (parse_dim("width", 300), parse_dim("height", 150))
        };
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(surface) = st.canvas_store.surface_for(nid, w, h) {
            surface.claim_context(false);
        }
        let proto = st.canvas_ctx_proto;
        drop(st);
        let obj = heap.alloc_object(proto);
        let nk = heap.intern("__node");
        heap.set_prop(obj, nk, Value::from_f64(f64::from(nid.get())));
        for (k, v) in [("fillStyle", "#000000"), ("strokeStyle", "#000000")] {
            let pk = heap.intern(k);
            let pv = heap.intern(v);
            heap.set_prop(obj, pk, Value::Str(pv));
        }
        let lk = heap.intern("lineWidth");
        heap.set_prop(obj, lk, Value::from_f64(1.0));
        Value::Obj(obj)
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    {
        let _ = (state, doc, nid);
        Value::Null
    }
}

fn handle_canvas_op(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    if let (Some(nid), Value::Obj(oid)) = (node_from(this_val, heap), this_val) {
        let fill_css = read_prop_str(oid, "fillStyle", heap);
        let stroke_css = read_prop_str(oid, "strokeStyle", heap);
        let line_w = prop_by_name(oid, "lineWidth", heap).map_or(1.0, |v| v.to_f64(heap));
        let farg = |i: usize| args.get(i).map_or(0.0, |v| v.to_f64(heap));
        let (x, y, w, h) = (farg(0), farg(1), farg(2), farg(3));
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        st.canvas_store.with_surface_mut(nid, |s| {
            if let Some(css) = fill_css.as_deref().and_then(crate::canvas::Rgba::parse) {
                s.set_paint(true, crate::canvas::PaintStyle::Color(css));
            }
            if let Some(css) = stroke_css.as_deref().and_then(crate::canvas::Rgba::parse) {
                s.set_paint(false, crate::canvas::PaintStyle::Color(css));
            }
            s.set_line_width(line_w);
            match id {
                414 => s.fill_rect(x, y, w, h),
                415 => s.clear_rect(x, y, w, h),
                416 => s.stroke_rect(x, y, w, h),
                417 => s.begin_path(),
                427 => s.move_to(x, y),
                428 => s.line_to(x, y),
                429 => s.stroke_path(),
                430 => s.fill_path(),
                _ => {}
            }
        });
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (id, this_val, args, state, heap);
    Value::Undefined
}
