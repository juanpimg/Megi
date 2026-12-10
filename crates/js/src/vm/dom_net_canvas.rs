//! Network (`fetch`, `XMLHttpRequest`, `WebSocket`), Canvas 2D, and `requestAnimationFrame`
//! handlers for `DomRuntime`. Zero `boa_engine`, zero `unsafe`.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;

use super::Vm;
use super::dom_host_state::{NativeHostState, XhrEntry, node_from, prop_by_name};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Dispatches native ids `401..=419 | 427..=430 | 581..=601 | 621..=632 | 645`.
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
        414..=417 | 427..=430 | 581..=601 => {
            super::dom_canvas_ops::handle_canvas_op(id, this_val, args, state, &mut vm.heap)
        }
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
                let listeners = state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .signal_listeners
                    .get(&signal)
                    .cloned()
                    .unwrap_or_default();
                if !listeners.is_empty() {
                    let ev = vm.heap.alloc_object(None);
                    let type_key = vm.heap.intern("type");
                    let type_id = vm.heap.intern("abort");
                    vm.heap.set_prop(ev, type_key, Value::Str(type_id));
                    for func in listeners {
                        vm.queue_callback(func, Value::Obj(signal), vec![Value::Obj(ev)]);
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
                    state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .signal_listeners
                        .entry(signal)
                        .or_default()
                        .push(func);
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
        664 => handle_fetch_native_bridge(args, state, vm),
        623 => {
            // ReadableStream.getReader(): reader over the buffered bytes.
            let Value::Obj(stream) = this_val else {
                return Value::Undefined;
            };
            let reader = vm.heap.alloc_object(None);
            let stream_key = vm.heap.intern("__stream");
            vm.heap.set_prop(reader, stream_key, Value::Obj(stream));
            let pos_key = vm.heap.intern("__pos");
            vm.heap.set_prop(reader, pos_key, Value::Int(0));
            for (name, id) in [("read", 624_u16), ("cancel", 625)] {
                let key = vm.heap.intern(name);
                vm.heap.set_prop(reader, key, Value::NativeFunc(id));
            }
            Value::Obj(reader)
        }
        624 => {
            // ReadableStream reader.read(): one buffered chunk, then done.
            let Value::Obj(reader) = this_val else {
                return fulfilled_promise(Value::Undefined, &mut vm.heap);
            };
            let pos = prop_by_name(reader, "__pos", &vm.heap)
                .map_or(0, |v| v.to_i32(&vm.heap))
                .max(0) as usize;
            let bytes_value = prop_by_name(reader, "__stream", &vm.heap).and_then(|v| match v {
                Value::Obj(stream) => prop_by_name(stream, "__bytes", &vm.heap),
                _ => None,
            });
            let bytes: Vec<Value> = match bytes_value {
                Some(Value::Obj(array)) => vm
                    .heap
                    .array_elements(array)
                    .map_or_else(Vec::new, <[Value]>::to_vec),
                _ => Vec::new(),
            };
            let result = vm.heap.alloc_object(None);
            if pos < bytes.len() {
                let pos_key = vm.heap.intern("__pos");
                vm.heap
                    .set_prop(reader, pos_key, Value::Int(bytes.len() as i32));
                let chunk = vm.heap.alloc_array(bytes);
                let done_key = vm.heap.intern("done");
                vm.heap.set_prop(result, done_key, Value::Bool(false));
                let value_key = vm.heap.intern("value");
                vm.heap.set_prop(result, value_key, Value::Obj(chunk));
            } else {
                let done_key = vm.heap.intern("done");
                vm.heap.set_prop(result, done_key, Value::Bool(true));
                let value_key = vm.heap.intern("value");
                vm.heap.set_prop(result, value_key, Value::Undefined);
            }
            fulfilled_promise(Value::Obj(result), &mut vm.heap)
        }
        625 => fulfilled_promise(Value::Undefined, &mut vm.heap),
        540 => Value::Int(0),
        541 => {
            let buffer = vm.heap.alloc_object(None);
            Value::Obj(buffer)
        }
        542..=544 => Value::Undefined,
        666..=669 => handle_webgl_op(id, this_val, args, state, &mut vm.heap),
        645 => {
            // __megiDynamicImport(specifier, baseUrl): deferred to the
            // microtask checkpoint, where the runtime loads the graph.
            let specifier = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let base_url = args.get(1).map_or_else(String::new, |v| v.format(&vm.heap));
            let base_url = if base_url.is_empty() {
                #[cfg(any(feature = "js", feature = "native-vm"))]
                {
                    state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .url
                        .clone()
                }
                #[cfg(not(any(feature = "js", feature = "native-vm")))]
                {
                    base_url
                }
            } else {
                base_url
            };
            let promise = vm.new_pending_promise();
            #[cfg(any(feature = "js", feature = "native-vm"))]
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pending_dynamic_imports
                .push(super::dom_host_state::PendingDynamicImport {
                    promise,
                    specifier,
                    base_url,
                });
            Value::Obj(promise)
        }
        626 => create_form_data(args, doc, &mut vm.heap),
        627..=632 => handle_form_data_method(id, this_val, args, &mut vm.heap),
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
/// `__megi_fetch_native(url, method, headersText, body, redirect, isBinary,
/// credentials)` bridge for the JS fetch wrapper in the gap prelude:
/// runs the provider synchronously and returns a raw response map, or
/// throws a TypeError the wrapper converts into a rejection.
/// Software WebGL draw ops on the shared CanvasSurface.
fn handle_webgl_op(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    {
        let Some(nid) = node_from(this_val, heap) else {
            return Value::Undefined;
        };
        let farg = |i: usize| args.get(i).map_or(0.0, |v| v.to_f64(heap));
        match id {
            666 => {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.canvas_store.with_surface_mut(nid, |s| {
                    s.webgl_clear_color(
                        farg(0) as f32,
                        farg(1) as f32,
                        farg(2) as f32,
                        farg(3) as f32,
                    );
                });
            }
            667 => {
                let mask = farg(0) as u32;
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.canvas_store
                    .with_surface_mut(nid, |s| s.webgl_clear(mask));
            }
            668 => {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.canvas_store.with_surface_mut(nid, |s| {
                    s.webgl_viewport(
                        farg(0) as i32,
                        farg(1) as i32,
                        farg(2) as i32,
                        farg(3) as i32,
                    );
                });
            }
            669 => {
                // drawArrays(mode, first, count): TRIANGLES only; vertices
                // come from the `gl.vertices` convenience array (the same
                // software path the Boa binding feeds).
                let mode = farg(0) as i32;
                let first = farg(1).max(0.0) as usize;
                let count = farg(2).max(0.0) as usize;
                if mode == 4 {
                    let flat: Vec<f32> = match prop_by_name(
                        match this_val {
                            Value::Obj(o) => o,
                            _ => return Value::Undefined,
                        },
                        "vertices",
                        heap,
                    ) {
                        Some(Value::Obj(array)) => {
                            heap.array_elements(array).map_or_else(Vec::new, |els| {
                                els.iter().map(|v| v.to_f64(heap) as f32).collect()
                            })
                        }
                        _ => Vec::new(),
                    };
                    let pairs: Vec<(f32, f32)> = flat
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .skip(first)
                        .take(count)
                        .map(|pair| (pair[0], pair[1]))
                        .collect();
                    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    st.canvas_store.with_surface_mut(nid, |s| {
                        s.set_webgl_vertices(pairs);
                        s.webgl_draw_arrays(mode as u32, first, count);
                    });
                }
            }
            _ => {}
        }
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (id, this_val, args, state, heap);
    Value::Undefined
}

fn handle_fetch_native_bridge(
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    #[cfg(any(feature = "js", feature = "native-vm"))]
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
        let mut headers: Vec<(String, String)> = arg_str(2)
            .lines()
            .filter_map(|line| {
                let (k, v) = line.split_once(':')?;
                Some((k.trim().to_owned(), v.trim().to_owned()))
            })
            .collect();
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
        let provider = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fetch
            .clone();
        let Some(provider) = provider else {
            super::dom_interfaces::throw_named(
                vm,
                "TypeError",
                "fetch failed: no network provider installed",
            );
            return Value::Undefined;
        };
        let req = crate::host::FetchRequest {
            url,
            method,
            headers,
            body,
            redirect: None,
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
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    {
        let _ = (args, state, vm);
        Value::Undefined
    }
}

fn handle_fetch(args: &[Value], state: &Arc<Mutex<NativeHostState>>, vm: &mut Vm) -> Value {
    let raw_url = args
        .first()
        .map_or_else(String::new, |v| v.format(&vm.heap));
    let url = {
        #[cfg(any(feature = "js", feature = "native-vm"))]
        {
            let host = state.lock().unwrap_or_else(PoisonError::into_inner);
            crate::host::resolve_url_against(&host.url, &raw_url)
        }
        #[cfg(not(any(feature = "js", feature = "native-vm")))]
        {
            raw_url.clone()
        }
    };
    #[cfg(any(feature = "js", feature = "native-vm"))]
    let prov = state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .fetch
        .clone();
    #[cfg(any(feature = "js", feature = "native-vm"))]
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

/// Reads a FormData object's entries as (name, value) string pairs.
fn form_data_entries(obj: ObjId, heap: &Heap) -> Vec<(String, String)> {
    let Some(Value::Obj(entries)) = prop_by_name(obj, "__entries", heap) else {
        return Vec::new();
    };
    let Some(rows) = heap.array_elements(entries) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for row in rows {
        if let Value::Obj(row_obj) = row
            && let Some(parts) = heap.array_elements(*row_obj)
            && parts.len() >= 2
        {
            out.push((parts[0].format(heap), parts[1].format(heap)));
        }
    }
    out
}

fn store_form_data_entries(obj: ObjId, heap: &mut Heap, entries: &[(String, String)]) {
    let mut rows = Vec::with_capacity(entries.len());
    for (name, value) in entries {
        let name_id = heap.intern(name);
        let value_id = heap.intern(value);
        let row = heap.alloc_array(vec![Value::Str(name_id), Value::Str(value_id)]);
        rows.push(Value::Obj(row));
    }
    let array = heap.alloc_array(rows);
    let key = heap.intern("__entries");
    heap.set_prop(obj, key, Value::Obj(array));
}

/// Serializes entries as multipart/form-data with the historical boundary.
fn serialize_form_data(obj: ObjId, heap: &Heap) -> Vec<u8> {
    const BOUNDARY: &str = "----megiformboundary";
    let mut out = String::new();
    for (name, value) in form_data_entries(obj, heap) {
        out.push_str(&format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        ));
    }
    out.push_str(&format!("--{BOUNDARY}--\r\n"));
    out.into_bytes()
}

fn create_form_data(args: &[Value], doc: &Arc<Mutex<Document>>, heap: &mut Heap) -> Value {
    let obj = heap.alloc_object(None);
    let marker = heap.intern("__megiFormData");
    heap.set_prop(obj, marker, Value::Bool(true));
    for (name, id) in [
        ("append", 627_u16),
        ("set", 628),
        ("get", 629),
        ("getAll", 630),
        ("has", 631),
        ("delete", 632),
    ] {
        let key = heap.intern(name);
        heap.set_prop(obj, key, Value::NativeFunc(id));
    }
    let mut entries: Vec<(String, String)> = Vec::new();
    if let Some(form) = args.first().and_then(|v| node_from(*v, heap)) {
        // FormData(form) (HTML §4.10.21.3): successful controls in tree order.
        let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
        for nid in guard.descendants(form) {
            let Some(el) = guard.try_node(nid).and_then(|n| n.as_element()) else {
                continue;
            };
            let tag = el.local_name.to_ascii_lowercase();
            if !matches!(tag.as_str(), "input" | "textarea" | "select") {
                continue;
            }
            let Some(name) = el.get_attribute("name").filter(|n| !n.is_empty()) else {
                continue;
            };
            let name = name.to_owned();
            if el.get_attribute("disabled").is_some() {
                continue;
            }
            let value = match tag.as_str() {
                "textarea" => guard.text_content(nid),
                "select" => {
                    let mut chosen = String::new();
                    for child in guard.descendants(nid) {
                        let Some(opt) = guard.try_node(child).and_then(|n| n.as_element()) else {
                            continue;
                        };
                        if !opt.local_name.eq_ignore_ascii_case("option") {
                            continue;
                        }
                        if chosen.is_empty() || opt.get_attribute("selected").is_some() {
                            chosen = opt
                                .get_attribute("value")
                                .map(str::to_owned)
                                .unwrap_or_else(|| guard.text_content(child));
                        }
                        if opt.get_attribute("selected").is_some() {
                            break;
                        }
                    }
                    chosen
                }
                _ => {
                    let ty = el
                        .get_attribute("type")
                        .unwrap_or("text")
                        .to_ascii_lowercase();
                    match ty.as_str() {
                        "submit" | "button" | "reset" | "file" | "image" => continue,
                        "checkbox" | "radio" => {
                            if el.get_attribute("checked").is_none() {
                                continue;
                            }
                            el.get_attribute("value").unwrap_or("on").to_owned()
                        }
                        _ => el.get_attribute("value").unwrap_or("").to_owned(),
                    }
                }
            };
            entries.push((name, value));
        }
    }
    store_form_data_entries(obj, heap, &entries);
    Value::Obj(obj)
}

fn handle_form_data_method(id: u16, this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
    let Value::Obj(obj) = this_val else {
        return Value::Undefined;
    };
    let name = args.first().map_or_else(String::new, |v| v.format(heap));
    let mut entries = form_data_entries(obj, heap);
    match id {
        627 => {
            let value = args.get(1).map_or_else(String::new, |v| v.format(heap));
            entries.push((name, value));
            store_form_data_entries(obj, heap, &entries);
            Value::Undefined
        }
        628 => {
            let value = args.get(1).map_or_else(String::new, |v| v.format(heap));
            let replaced_entries: Vec<(String, String)> = {
                let mut out = Vec::with_capacity(entries.len());
                let mut replaced = false;
                for (n, v) in entries {
                    if n == name {
                        if !replaced {
                            out.push((n, value.clone()));
                            replaced = true;
                        }
                    } else {
                        out.push((n, v));
                    }
                }
                if !replaced {
                    out.push((name.clone(), value));
                }
                out
            };
            entries = replaced_entries;
            store_form_data_entries(obj, heap, &entries);
            Value::Undefined
        }
        629 => entries
            .iter()
            .find(|(n, _)| *n == name)
            .map_or(Value::Null, |(_, v)| {
                let id = heap.intern(v);
                Value::Str(id)
            }),
        630 => {
            let values: Vec<Value> = entries
                .iter()
                .filter(|(n, _)| *n == name)
                .map(|(_, v)| {
                    let id = heap.intern(v);
                    Value::Str(id)
                })
                .collect();
            Value::Obj(heap.alloc_array(values))
        }
        631 => Value::Bool(entries.iter().any(|(n, _)| *n == name)),
        _ => {
            entries.retain(|(n, _)| *n != name);
            store_form_data_entries(obj, heap, &entries);
            Value::Undefined
        }
    }
}

/// Drains fetches deferred for AbortSignal handling: aborted signals reject
/// with AbortError without touching the provider; others run now.
pub(super) fn drain_pending_fetches(vm: &mut Vm, state: &Arc<Mutex<NativeHostState>>) -> usize {
    #[cfg(any(feature = "js", feature = "native-vm"))]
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
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    {
        let _ = (vm, state);
        0
    }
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
    if kind == "webgl" || kind == "experimental-webgl" {
        // Software WebGL 1 context backed by the shared CanvasSurface (the
        // deterministic rasterizer in canvas/webgl.rs paints from it): the
        // context object carries __node so draw calls land on this canvas.
        let Some(nid) = node_from(this_val, heap) else {
            return Value::Null;
        };
        #[cfg(any(feature = "js", feature = "native-vm"))]
        {
            let (w, h) = {
                let d = doc.lock().unwrap_or_else(PoisonError::into_inner);
                let el = d.try_node(nid).and_then(|n| n.as_element());
                let parse_dim = |attr: &str, def: u32| {
                    if let Value::Obj(wrapper) = this_val
                        && let Some(v) = prop_by_name(wrapper, attr, heap)
                    {
                        let n = v.to_f64(heap);
                        if n > 0.0 && n.is_finite() {
                            return n as u32;
                        }
                    }
                    el.and_then(|e| e.get_attribute(attr))
                        .and_then(|v| v.trim().parse::<u32>().ok())
                        .filter(|&n| n > 0)
                        .unwrap_or(def)
                };
                (parse_dim("width", 300), parse_dim("height", 150))
            };
            let claimed = {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.canvas_store
                    .surface_for(nid, w, h)
                    .is_some_and(|surface| surface.claim_context(true))
            };
            if !claimed {
                return Value::Null;
            }
        }
        let context = heap.alloc_object(None);
        let nk = heap.intern("__node");
        heap.set_prop(context, nk, Value::from_f64(f64::from(nid.get())));
        for (name, id) in [
            ("getError", 540_u16),
            ("createBuffer", 541),
            ("bindBuffer", 542),
            ("bufferData", 543),
            ("bufferSubData", 544),
            ("clearColor", 666),
            ("clear", 667),
            ("viewport", 668),
            ("drawArrays", 669),
        ] {
            let key = heap.intern(name);
            heap.set_prop(context, key, Value::NativeFunc(id));
        }
        for (name, value) in [
            ("ARRAY_BUFFER", 34962),
            ("ELEMENT_ARRAY_BUFFER", 34963),
            ("STATIC_DRAW", 35044),
            ("DYNAMIC_DRAW", 35048),
            ("COLOR_BUFFER_BIT", 16384),
            ("DEPTH_BUFFER_BIT", 256),
            ("TRIANGLES", 4),
            ("NO_ERROR", 0),
        ] {
            let key = heap.intern(name);
            heap.set_prop(context, key, Value::Int(value));
        }
        return Value::Obj(context);
    }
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
            // HTMLCanvasElement width/height reflect the content attributes,
            // but scripts commonly assign the JS properties before calling
            // getContext (`stamp.width = 8`); the reflected property wins
            // when present, matching the Boa binding's behaviour.
            let parse_dim = |attr: &str, def: u32| {
                if let Value::Obj(wrapper) = this_val
                    && let Some(v) = prop_by_name(wrapper, attr, heap)
                {
                    let n = v.to_f64(heap);
                    if n > 0.0 && n.is_finite() {
                        return n as u32;
                    }
                }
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
