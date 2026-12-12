//! `fetch()` (native, deferred-signal and prelude-bridge forms) and
//! Response helpers for `DomRuntime`. Split from `dom_net_canvas` for the
//! per-file size cap.

#[cfg(feature = "native-vm")]
use std::sync::PoisonError;
use std::sync::{Arc, Mutex};

use super::Vm;
#[cfg(feature = "native-vm")]
use super::dom_form_data::serialize_form_data;
use super::dom_host_state::{NativeHostState, prop_by_name};
use super::heap::Heap;
use super::value::{ObjId, Value};

pub(super) fn fulfilled_promise(value: Value, heap: &mut Heap) -> Value {
    let obj = heap.alloc_object(None);
    let vk = heap.intern("__value");
    heap.set_prop(obj, vk, value);
    let tk = heap.intern("then");
    heap.set_prop(obj, tk, Value::NativeFunc(100));
    let ck = heap.intern("catch");
    heap.set_prop(obj, ck, Value::NativeFunc(500));
    Value::Obj(obj)
}

/// Raw bytes of a byte-backed object: the shared storage window when
/// present, else the element list of typed arrays materialized as elements.
#[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
fn byte_values(obj: ObjId, heap: &Heap) -> Option<Vec<u8>> {
    if let Some((_, _, window)) = heap.typed_window(obj) {
        return Some(window.to_vec());
    }
    let typed = heap
        .object(obj)
        .is_some_and(|o| o.bytes_kind != super::typed_data::KIND_ARRAY_BUFFER);
    if typed && let Some(elements) = heap.array_elements(obj) {
        return Some(
            elements
                .iter()
                .map(|v| v.to_i32(heap) as u8)
                .collect::<Vec<u8>>(),
        );
    }
    None
}

/// Extracts request-body bytes from a JS value: Blob-likes via their
/// `_bytes` view, byte-backed views/ArrayBuffers via the shared storage
/// window (no UTF-8 corruption), everything else via its string form.
#[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
pub(super) fn extract_body_bytes(value: Value, heap: &Heap) -> Option<Vec<u8>> {
    match value {
        Value::Obj(obj) => {
            if let Some(Value::Obj(bytes)) = prop_by_name(obj, "_bytes", heap)
                && let Some(found) = byte_values(bytes, heap)
            {
                return Some(found);
            }
            if let Some(found) = byte_values(obj, heap) {
                return Some(found);
            }
            Some(value.format(heap).into_bytes())
        }
        Value::Undefined | Value::Null => None,
        other => Some(other.format(heap).into_bytes()),
    }
}

pub(super) fn read_prop_str(obj: ObjId, key: &str, heap: &Heap) -> Option<String> {
    prop_by_name(obj, key, heap).map(|v| v.format(heap))
}

pub(super) fn handle_fetch_native_bridge(
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    #[cfg(feature = "native-vm")]
    {
        let arg_str = |i: usize| args.get(i).map_or_else(String::new, |v| v.format(&vm.heap));
        let raw_url = arg_str(0);
        let method = {
            let m = arg_str(1);
            if m.is_empty() { "GET".to_owned() } else { m }
        };
        let url = {
            let base = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .url
                .clone();
            crate::host::resolve_url_against(&base, &raw_url)
        };
        let mut headers: Vec<(String, String)> = Vec::new();
        for line in arg_str(2).lines() {
            if line.is_empty() {
                continue;
            }
            let Some((k, v)) = line.split_once(':') else {
                super::dom_interfaces::throw_named(vm, "TypeError", "invalid header name");
                return Value::Undefined;
            };
            let name = k.trim().to_owned();
            let value = v.trim_matches(|c| c == ' ' || c == '\t').to_owned();
            if !super::dom_fetch_headers::is_valid_header_name(&name) {
                super::dom_interfaces::throw_named(vm, "TypeError", "invalid header name");
                return Value::Undefined;
            }
            if !super::dom_fetch_headers::is_valid_header_value(&value) {
                super::dom_interfaces::throw_named(vm, "TypeError", "invalid header value");
                return Value::Undefined;
            }
            if super::dom_fetch_headers::is_forbidden_request_header(&name) {
                super::dom_interfaces::throw_named(
                    vm,
                    "TypeError",
                    &format!("forbidden request header `{name}`"),
                );
                return Value::Undefined;
            }
            headers.push((name, value));
        }
        if headers.len() > 64 {
            super::dom_interfaces::throw_named(vm, "TypeError", "headers limit exceeded");
            return Value::Undefined;
        }
        let is_binary = args.get(5).is_some_and(|v| v.to_bool(&vm.heap));
        let body: Option<Vec<u8>> = match args.get(3).copied() {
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
                Some(serialize_form_data(body_obj, &vm.heap))
            }
            Some(v @ (Value::Obj(_) | Value::Str(_) | Value::Int(_) | Value::Num(_))) => {
                let text = v.format(&vm.heap);
                if is_binary {
                    Some(text.chars().map(|c| (c as u32) as u8).collect())
                } else {
                    Some(text.into_bytes())
                }
            }
            _ => None,
        };
        let credentials = match args.get(6).copied() {
            Some(Value::Str(_)) => Some(arg_str(6)),
            _ => None,
        };
        let redirect = match args.get(4).copied() {
            Some(Value::Str(_)) => {
                let mode = arg_str(4);
                if mode.is_empty() { None } else { Some(mode) }
            }
            _ => None,
        };
        let provider = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fetch
            .clone();
        let Some(provider) = provider else {
            super::dom_interfaces::throw_named(vm, "TypeError", "fetch is not available");
            return Value::Undefined;
        };
        let req = crate::host::FetchRequest {
            url,
            method,
            headers,
            body,
            redirect,
            credentials,
        };
        match provider(req) {
            Ok(res) => {
                let raw = vm.heap.alloc_object(None);
                let set = |heap: &mut Heap, obj: ObjId, name: &str, value: Value| {
                    let key = heap.intern(name);
                    heap.set_prop(obj, key, value);
                };
                let status_text = vm.heap.intern(&res.status_text);
                set(
                    &mut vm.heap,
                    raw,
                    "status",
                    Value::Int(i32::from(res.status)),
                );
                set(&mut vm.heap, raw, "statusText", Value::Str(status_text));
                let url_text = vm.heap.intern(&res.url);
                set(&mut vm.heap, raw, "url", Value::Str(url_text));
                let body_text = String::from_utf8_lossy(&res.body).into_owned();
                let body_id = vm.heap.intern(&body_text);
                set(&mut vm.heap, raw, "bodyText", Value::Str(body_id));
                let byte_values: Vec<Value> =
                    res.body.iter().map(|b| Value::Int(i32::from(*b))).collect();
                let bytes_array = vm.heap.alloc_array(byte_values);
                set(&mut vm.heap, raw, "bodyBytes", Value::Obj(bytes_array));
                let mut header_rows = Vec::with_capacity(res.headers.len());
                for (hk, hv) in &res.headers {
                    let k = vm.heap.intern(hk);
                    let v = vm.heap.intern(hv);
                    let row = vm.heap.alloc_array(vec![Value::Str(k), Value::Str(v)]);
                    header_rows.push(Value::Obj(row));
                }
                let headers_array = vm.heap.alloc_array(header_rows);
                set(&mut vm.heap, raw, "headers", Value::Obj(headers_array));
                Value::Obj(raw)
            }
            Err(error) => {
                super::dom_interfaces::throw_named(
                    vm,
                    "TypeError",
                    &format!("fetch failed: {error}"),
                );
                Value::Undefined
            }
        }
    }
    #[cfg(not(feature = "native-vm"))]
    {
        let _ = (args, state, vm);
        Value::Undefined
    }
}

pub(super) fn handle_fetch(
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    let raw_url = args
        .first()
        .map_or_else(String::new, |v| v.format(&vm.heap));
    let url = {
        #[cfg(feature = "native-vm")]
        {
            let host = state.lock().unwrap_or_else(PoisonError::into_inner);
            crate::host::resolve_url_against(&host.url, &raw_url)
        }
        #[cfg(not(feature = "native-vm"))]
        {
            raw_url.clone()
        }
    };
    #[cfg(feature = "native-vm")]
    let prov = state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .fetch
        .clone();
    #[cfg(feature = "native-vm")]
    if let Some(fetch_fn) = prov {
        let (method, body, headers, signal) = if let Some(Value::Obj(init)) = args.get(1).copied() {
            let m = read_prop_str(init, "method", &vm.heap).unwrap_or_else(|| "GET".to_owned());
            let signal = prop_by_name(init, "signal", &vm.heap).and_then(|v| match v {
                Value::Obj(id) => Some(id),
                _ => None,
            });
            let (b, hdrs) = match prop_by_name(init, "body", &vm.heap) {
                Some(Value::Obj(body_obj))
                    if prop_by_name(body_obj, "__megiFormData", &vm.heap)
                        .is_some_and(|v| v.to_bool(&vm.heap)) =>
                {
                    let bytes = serialize_form_data(body_obj, &vm.heap);
                    (
                        Some(bytes),
                        vec![(
                            "content-type".to_owned(),
                            "multipart/form-data; boundary=----megiformboundary".to_owned(),
                        )],
                    )
                }
                Some(other) => (Some(other.format(&vm.heap).into_bytes()), Vec::new()),
                None => (None, Vec::new()),
            };
            (m, b, hdrs, signal)
        } else {
            ("GET".to_owned(), None, Vec::new(), None)
        };
        let req = crate::host::FetchRequest {
            url: url.clone(),
            method,
            headers,
            body,
            redirect: None,
            credentials: None,
        };
        if let Some(signal) = signal {
            // Deferred fetch (Fetch §2.2): the request runs at the microtask
            // checkpoint, so a synchronous abort() after fetch() rejects
            // before the provider is ever called.
            let promise = vm.new_pending_promise();
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pending_fetches
                .push(super::dom_host_state::PendingFetch {
                    promise,
                    request: req,
                    signal,
                });
            return Value::Obj(promise);
        }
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
    // Response.body: a buffered ReadableStream readable via getReader().
    let bytes: Vec<Value> = body
        .bytes()
        .map(|byte| Value::Int(i32::from(byte)))
        .collect();
    let bytes_array = heap.alloc_array(bytes);
    let stream = heap.alloc_object(None);
    let bk = heap.intern("__bytes");
    heap.set_prop(stream, bk, Value::Obj(bytes_array));
    let gk = heap.intern("getReader");
    heap.set_prop(stream, gk, Value::NativeFunc(623));
    let body_key = heap.intern("body");
    heap.set_prop(obj, body_key, Value::Obj(stream));
    Value::Obj(obj)
}

/// Drains fetches deferred for AbortSignal handling: aborted signals reject
/// with AbortError without touching the provider; others run now.
pub(super) fn drain_pending_fetches(vm: &mut Vm, state: &Arc<Mutex<NativeHostState>>) -> usize {
    #[cfg(feature = "native-vm")]
    {
        let jobs = {
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut st.pending_fetches)
        };
        if jobs.is_empty() {
            return 0;
        }
        let provider = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fetch
            .clone();
        let count = jobs.len();
        for job in jobs {
            let aborted =
                prop_by_name(job.signal, "aborted", &vm.heap).is_some_and(|v| v.to_bool(&vm.heap));
            if aborted {
                let message = Value::Str(vm.heap.intern("The user aborted a request."));
                let error = super::exec_collections::error_builtin(
                    90,
                    Value::Undefined,
                    &[message],
                    &mut vm.heap,
                );
                if let Value::Obj(err_obj) = error {
                    let name_key = vm.heap.intern("name");
                    let name_val = vm.heap.intern("AbortError");
                    vm.heap.set_prop(err_obj, name_key, Value::Str(name_val));
                }
                vm.settle_promise(job.promise, error, true);
                continue;
            }
            match provider
                .as_ref()
                .and_then(|f| f(job.request).ok().map(Some).unwrap_or(None))
            {
                Some(res) => {
                    let resp = build_fetch_response_obj(
                        res.status,
                        &res.status_text,
                        &res.url,
                        &String::from_utf8_lossy(&res.body),
                        &res.headers,
                        &mut vm.heap,
                    );
                    vm.settle_promise(job.promise, resp, false);
                }
                None => {
                    let message =
                        Value::Str(vm.heap.intern("fetch failed: aborted or no provider"));
                    let error = super::exec_collections::error_builtin(
                        91,
                        Value::Undefined,
                        &[message],
                        &mut vm.heap,
                    );
                    vm.settle_promise(job.promise, error, true);
                }
            }
        }
        count
    }
    #[cfg(not(feature = "native-vm"))]
    {
        let _ = (vm, state);
        0
    }
}

pub(super) fn handle_fetch_response_method(id: u16, this_val: Value, heap: &mut Heap) -> Value {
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
