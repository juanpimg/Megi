//! `XMLHttpRequest` and `WebSocket` handlers for `DomRuntime`. Split from
//! `dom_net_canvas` for the per-file size cap.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use megi_core::Document;

use super::Vm;
use super::dom_fetch::read_prop_str;
use super::dom_host_state::{NativeHostState, XhrEntry, install_accessor, prop_by_name};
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
        ("addEventListener", 332),
        ("removeEventListener", 334),
        ("dispatchEvent", 333),
    ] {
        let pk = heap.intern(name);
        heap.set_prop(proto, pk, Value::NativeFunc(fid));
    }
    for (name, value) in [
        ("UNSENT", 0_i32),
        ("OPENED", 1),
        ("HEADERS_RECEIVED", 2),
        ("LOADING", 3),
        ("DONE", 4),
    ] {
        let pk = heap.intern(name);
        heap.set_prop(proto, pk, Value::Int(value));
    }
    // responseText throws for json/arraybuffer/blob (1088); responseType is
    // validated on set (1089 get / 1090 set) over the hidden __responseType.
    install_accessor(heap, proto, "responseText", Some(1088), None);
    install_accessor(heap, proto, "responseType", Some(1089), Some(1090));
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
    for (k, v) in [("readyState", 0_i32), ("status", 0), ("timeout", 0)] {
        let pk = heap.intern(k);
        heap.set_prop(obj, pk, Value::Int(v));
    }
    let empty = heap.intern("");
    for name in [
        "statusText",
        "responseURL",
        "__responseText",
        "__responseType",
    ] {
        let pk = heap.intern(name);
        heap.set_prop(obj, pk, Value::Str(empty));
    }
    let rk = heap.intern("response");
    heap.set_prop(obj, rk, Value::Null);
    let sk = heap.intern("__sent");
    heap.set_prop(obj, sk, Value::Bool(false));
    let wck = heap.intern("withCredentials");
    heap.set_prop(obj, wck, Value::Bool(false));
    let upload = heap.alloc_object(None);
    let mk = heap.intern("__megiXhrUpload");
    heap.set_prop(upload, mk, Value::Bool(true));
    for (name, fid) in [
        ("addEventListener", 332_u16),
        ("removeEventListener", 334),
        ("dispatchEvent", 333),
    ] {
        let pk = heap.intern(name);
        heap.set_prop(upload, pk, Value::NativeFunc(fid));
    }
    let uk = heap.intern("upload");
    heap.set_prop(obj, uk, Value::Obj(upload));
    Value::Obj(obj)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_xhr_method(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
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
            // XHR §4.5.1: the method must be a valid HTTP token (no
            // trimming); CONNECT/TRACE/TRACK are forbidden (SecurityError).
            let raw_method = args
                .first()
                .map_or_else(|| "GET".to_owned(), |v| v.format(&vm.heap));
            if !super::dom_fetch_headers::is_valid_header_name(&raw_method) {
                super::dom_interfaces::throw_named(vm, "SyntaxError", "Invalid method");
                return Value::Undefined;
            }
            if ["connect", "trace", "track"]
                .iter()
                .any(|m| raw_method.eq_ignore_ascii_case(m))
            {
                super::dom_interfaces::throw_named(vm, "SecurityError", "Forbidden method");
                return Value::Undefined;
            }
            let upper = raw_method.to_ascii_uppercase();
            let method =
                if ["DELETE", "GET", "HEAD", "OPTIONS", "POST", "PUT"].contains(&upper.as_str()) {
                    upper
                } else {
                    raw_method
                };
            let url = args.get(1).map_or_else(String::new, |v| v.format(&vm.heap));
            let sync = args.get(2).is_some_and(|v| !v.to_bool(&vm.heap));
            {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                let entry = st.xhrs.entry(xid).or_insert(XhrEntry {
                    method: "GET".to_owned(),
                    url: String::new(),
                    headers: Vec::new(),
                    sync: false,
                });
                entry.method = method.clone();
                entry.url = url;
                entry.sync = sync;
                entry.headers.clear();
            }
            let mk = vm.heap.intern("_method");
            let mv = vm.heap.intern(&method);
            vm.heap.set_prop(oid, mk, Value::Str(mv));
            let sk = vm.heap.intern("__sent");
            vm.heap.set_prop(oid, sk, Value::Bool(false));
            let stk = vm.heap.intern("status");
            vm.heap.set_prop(oid, stk, Value::Int(0));
            let stek = vm.heap.intern("statusText");
            let empty = vm.heap.intern("");
            vm.heap.set_prop(oid, stek, Value::Str(empty));
            let rk_resp = vm.heap.intern("response");
            vm.heap.set_prop(oid, rk_resp, Value::Null);
            super::dom_xhr_lifecycle::set_ready_state(vm, doc, state, oid, 1);
        }
        406 => {
            // XHR §4.5.2: only in OPENED state before send; forbidden
            // headers are silently ignored; repeats combine with ", ".
            let ready_state =
                prop_by_name(oid, "readyState", &vm.heap).map_or(0, |v| v.to_i32(&vm.heap));
            let sent = prop_by_name(oid, "__sent", &vm.heap).is_some_and(|v| v.to_bool(&vm.heap));
            if ready_state != 1 || sent {
                super::dom_interfaces::throw_named(
                    vm,
                    "InvalidStateError",
                    "Failed to execute 'setRequestHeader' on 'XMLHttpRequest': The object's state must be OPENED.",
                );
                return Value::Undefined;
            }
            let name = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let val = args.get(1).map_or_else(String::new, |v| v.format(&vm.heap));
            if super::dom_fetch_headers::is_forbidden_request_header(&name)
                || name.eq_ignore_ascii_case("user-agent")
            {
                return Value::Undefined;
            }
            if let Some(entry) = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .xhrs
                .get_mut(&xid)
            {
                if let Some((_, existing)) = entry
                    .headers
                    .iter_mut()
                    .find(|(k, _)| k.eq_ignore_ascii_case(&name))
                {
                    existing.push_str(", ");
                    existing.push_str(&val);
                } else {
                    entry.headers.push((name, val));
                }
            }
        }
        407 => {
            // XHR §4.6: send() requires OPENED state and runs once. Async
            // sends defer to the microtask checkpoint (abort can cancel);
            // synchronous sends complete inline and throw on network error.
            let ready_state =
                prop_by_name(oid, "readyState", &vm.heap).map_or(0, |v| v.to_i32(&vm.heap));
            let sent = prop_by_name(oid, "__sent", &vm.heap).is_some_and(|v| v.to_bool(&vm.heap));
            if ready_state != 1 || sent {
                super::dom_interfaces::throw_named(
                    vm,
                    "InvalidStateError",
                    "Failed to execute 'send' on 'XMLHttpRequest': The object's state must be OPENED.",
                );
                return Value::Undefined;
            }
            let sk = vm.heap.intern("__sent");
            vm.heap.set_prop(oid, sk, Value::Bool(true));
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
                let Some((method, url, mut headers, sync)) = entry else {
                    super::dom_interfaces::throw_named(
                        vm,
                        "InvalidStateError",
                        "Failed to execute 'send' on 'XMLHttpRequest': no request state.",
                    );
                    return Value::Undefined;
                };
                let body_value = args
                    .first()
                    .filter(|v| !matches!(v, Value::Undefined | Value::Null))
                    .copied();
                let body = match body_value {
                    Some(Value::Obj(body_obj))
                        if prop_by_name(body_obj, "__megiFormData", &vm.heap)
                            .is_some_and(|v| v.to_bool(&vm.heap)) =>
                    {
                        if !headers
                            .iter()
                            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                        {
                            headers.push((
                                "content-type".to_owned(),
                                "multipart/form-data; boundary=----megiformboundary".to_owned(),
                            ));
                        }
                        Some(super::dom_form_data::serialize_form_data(
                            body_obj, &vm.heap,
                        ))
                    }
                    Some(value @ Value::Obj(body_obj)) => {
                        if !headers
                            .iter()
                            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                            && let Some(kind) = read_prop_str(body_obj, "type", &vm.heap)
                            && !kind.is_empty()
                        {
                            headers.push(("content-type".to_owned(), kind));
                        }
                        super::dom_fetch::extract_body_bytes(value, &vm.heap)
                    }
                    Some(value) => super::dom_fetch::extract_body_bytes(value, &vm.heap),
                    None => None,
                };
                // Persist send-time headers (incl. body Content-Type) so the
                // deferred drain reads the final request.
                {
                    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(entry) = st.xhrs.get_mut(&xid) {
                        entry.headers.clone_from(&headers);
                    }
                }
                let credentials_include = prop_by_name(oid, "withCredentials", &vm.heap)
                    .is_some_and(|v| v.to_bool(&vm.heap));
                let timeout_ms = prop_by_name(oid, "timeout", &vm.heap)
                    .map_or(0, |v| i64::from(v.to_i32(&vm.heap)));
                let upload = super::dom_xhr_lifecycle::upload_of(vm, oid);
                let body_len = body.as_ref().map_or(0, Vec::len) as i64;
                super::dom_xhr_lifecycle::fire_xhr_event(vm, doc, state, oid, "loadstart", 0, 0);
                if body.is_some()
                    && let Some(upload) = upload
                {
                    super::dom_xhr_lifecycle::fire_xhr_event(
                        vm,
                        doc,
                        state,
                        upload,
                        "loadstart",
                        0,
                        body_len,
                    );
                }
                if sync {
                    let req = crate::host::FetchRequest {
                        url,
                        method,
                        headers,
                        body,
                        redirect: None,
                        credentials: Some(
                            if credentials_include {
                                "include"
                            } else {
                                "same-origin"
                            }
                            .to_owned(),
                        ),
                    };
                    match prov {
                        Some(fetch_fn) => match fetch_fn(req) {
                            Ok(res) => {
                                super::dom_xhr_lifecycle::complete_success(
                                    vm, doc, state, oid, upload, body_len, &res,
                                );
                            }
                            Err(_) => {
                                super::dom_interfaces::throw_named(
                                    vm,
                                    "NetworkError",
                                    "Failed to execute 'send' on 'XMLHttpRequest': network error",
                                );
                            }
                        },
                        None => {
                            super::dom_interfaces::throw_named(
                                vm,
                                "NetworkError",
                                "Failed to execute 'send' on 'XMLHttpRequest': network error",
                            );
                        }
                    }
                } else {
                    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    st.pending_xhrs.push(super::dom_xhr_lifecycle::PendingXhr {
                        oid,
                        xid,
                        upload,
                        body,
                        timeout_ms,
                        credentials_include,
                        started: Instant::now(),
                    });
                }
            }
            #[cfg(not(feature = "native-vm"))]
            let _ = doc;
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
            // abort() (XHR §4.6.4): cancel a pending async send — the
            // provider is never called — firing readystatechange/abort/
            // loadend, then reset readyState to UNSENT without an event.
            let upload = super::dom_xhr_lifecycle::upload_of(vm, oid);
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let had_job = st.pending_xhrs.iter().position(|j| j.oid == oid);
            if let Some(pos) = had_job {
                st.pending_xhrs.remove(pos);
            }
            drop(st);
            if had_job.is_some() {
                if let Some(upload) = upload {
                    super::dom_xhr_lifecycle::fire_xhr_event(vm, doc, state, upload, "abort", 0, 0);
                    super::dom_xhr_lifecycle::fire_xhr_event(
                        vm, doc, state, upload, "loadend", 0, 0,
                    );
                }
                super::dom_xhr_lifecycle::set_ready_state(vm, doc, state, oid, 4);
                super::dom_xhr_lifecycle::fire_xhr_event(vm, doc, state, oid, "abort", 0, 0);
                super::dom_xhr_lifecycle::fire_xhr_event(vm, doc, state, oid, "loadend", 0, 0);
            }
            let rk = vm.heap.intern("readyState");
            vm.heap.set_prop(oid, rk, Value::Int(0));
            let sk = vm.heap.intern("__sent");
            vm.heap.set_prop(oid, sk, Value::Bool(false));
            let _ = vm.last_error.take();
        }
        1088 => {
            // responseText getter: InvalidStateError for json/arraybuffer/blob.
            let response_type = read_prop_str(oid, "__responseType", &vm.heap).unwrap_or_default();
            if matches!(response_type.as_str(), "json" | "arraybuffer" | "blob") {
                super::dom_interfaces::throw_named(
                    vm,
                    "InvalidStateError",
                    &format!(
                        "Failed to read the 'responseText' property from 'XMLHttpRequest': The value is only accessible if the responseType is '' or 'text' (was '{response_type}')."
                    ),
                );
                return Value::Undefined;
            }
            return prop_by_name(oid, "__responseText", &vm.heap)
                .unwrap_or(Value::Str(vm.heap.intern("")));
        }
        1089 => {
            return prop_by_name(oid, "__responseType", &vm.heap)
                .unwrap_or(Value::Str(vm.heap.intern("")));
        }
        1090 => {
            // responseType setter: unknown values are ignored (XHR §4.5.6);
            // setting late (LOADING/DONE) throws InvalidStateError.
            let value = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            if !["", "text", "json", "arraybuffer", "blob", "document"].contains(&value.as_str()) {
                return Value::Undefined;
            }
            let ready_state =
                prop_by_name(oid, "readyState", &vm.heap).map_or(0, |v| v.to_i32(&vm.heap));
            if ready_state >= 3 {
                super::dom_interfaces::throw_named(
                    vm,
                    "InvalidStateError",
                    "Failed to set the 'responseType' property on 'XMLHttpRequest': The responseType can only be set before the request is sent.",
                );
                return Value::Undefined;
            }
            let rk = vm.heap.intern("__responseType");
            let vv = vm.heap.intern(&value);
            vm.heap.set_prop(oid, rk, Value::Str(vv));
        }
        _ => {}
    }
    Value::Undefined
}
