//! XMLHttpRequest completion lifecycle (split from `dom_xhr_ws` for the
//! per-file size cap): deferred sends, ProgressEvent firing, and the
//! success/error/timeout completion sequences (XHR section 4.6).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use megi_core::Document;

use super::Vm;
use super::dom_fetch::read_prop_str;
use super::dom_host_state::{ListenerTarget, NativeHostState, prop_by_name};
use super::value::{ObjId, Value};

/// One async `send()` deferred to the microtask checkpoint (XHR §4.6):
/// drains through the provider like a fetch, so `abort()` before the drain
/// cancels without ever calling it.
pub(super) struct PendingXhr {
    pub oid: ObjId,
    pub xid: u32,
    pub upload: Option<ObjId>,
    pub body: Option<Vec<u8>>,
    pub timeout_ms: i64,
    pub credentials_include: bool,
    pub started: Instant,
}

/// Sets readyState and fires `readystatechange` (XHR §4.5.5).
pub(super) fn set_ready_state(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
    oid: ObjId,
    ready_state: i32,
) {
    let rk = vm.heap.intern("readyState");
    vm.heap.set_prop(oid, rk, Value::Int(ready_state));
    fire_xhr_event(vm, doc, state, oid, "readystatechange", 0, 0);
}

/// Fires a ProgressEvent at an XHR (or its upload object) target.
pub(super) fn fire_xhr_event(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
    target: ObjId,
    ty: &str,
    loaded: i64,
    total: i64,
) {
    let proto = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        match prop_by_name(st.node_proto, "__megiProtoProgressEvent", &vm.heap) {
            Some(Value::Obj(proto)) => Some(proto),
            _ => None,
        }
    };
    let ev = vm.heap.alloc_object(proto);
    for (name, value) in [
        ("type", Value::Str(vm.heap.intern(ty))),
        ("bubbles", Value::Bool(false)),
        ("cancelable", Value::Bool(false)),
        ("defaultPrevented", Value::Bool(false)),
        ("__megi_event", Value::Bool(true)),
        ("eventPhase", Value::Int(0)),
        ("loaded", Value::Int(loaded as i32)),
        ("total", Value::Int(total as i32)),
        ("lengthComputable", Value::Bool(total > 0)),
        ("target", Value::Obj(target)),
        ("currentTarget", Value::Obj(target)),
    ] {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(ev, key, value);
    }
    let _ = super::dom_events::dispatch_existing_event(
        vm,
        doc,
        state,
        ListenerTarget::Object(target),
        ev,
        ty,
        false,
    );
}

pub(super) fn upload_of(vm: &mut Vm, oid: ObjId) -> Option<ObjId> {
    match prop_by_name(oid, "upload", &vm.heap) {
        Some(Value::Obj(upload)) => Some(upload),
        _ => None,
    }
}

/// Response headers serialized for `getAllResponseHeaders()`: lowercase
/// names, duplicates combined with `, `, CRLF terminators (XHR §4.5.7).
fn combined_headers(headers: &[(String, String)]) -> String {
    let mut combined: Vec<(String, String)> = Vec::new();
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        if let Some((_, existing)) = combined.iter_mut().find(|(k, _)| *k == lower) {
            existing.push_str(", ");
            existing.push_str(value);
        } else {
            combined.push((lower, value.clone()));
        }
    }
    combined
        .iter()
        .map(|(k, v)| format!("{k}: {v}\r\n"))
        .collect()
}

/// Successful completion (XHR §4.6.3 async steps): response state, then
/// readystatechange 2/3/4, upload load, progress, load, loadend.
pub(super) fn complete_success(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
    oid: ObjId,
    upload: Option<ObjId>,
    upload_len: i64,
    res: &crate::host::FetchResult,
) {
    let set = |vm: &mut Vm, name: &str, value: Value| {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(oid, key, value);
    };
    set(vm, "status", Value::Int(i32::from(res.status)));
    let status_text = vm.heap.intern(&res.status_text);
    set(vm, "statusText", Value::Str(status_text));
    let url = vm.heap.intern(&res.url);
    set(vm, "responseURL", Value::Str(url));
    let raw_headers = combined_headers(&res.headers);
    let headers_val = vm.heap.intern(&raw_headers);
    set(vm, "__headers", Value::Str(headers_val));
    let text = String::from_utf8_lossy(&res.body).into_owned();
    let text_val = vm.heap.intern(&text);
    set(vm, "__responseText", Value::Str(text_val));
    let response_type = read_prop_str(oid, "__responseType", &vm.heap).unwrap_or_default();
    let response = match response_type.as_str() {
        "json" => {
            let parsed = super::exec_json::json_builtin(37, &[Value::Str(text_val)], &mut vm.heap);
            if parsed == Value::Undefined {
                Value::Null
            } else {
                parsed
            }
        }
        "arraybuffer" => Value::Obj(
            vm.heap
                .alloc_bytes(res.body.clone(), super::typed_data::KIND_ARRAY_BUFFER),
        ),
        "blob" => {
            let blob = vm.heap.alloc_object(None);
            let bytes = vm
                .heap
                .alloc_bytes(res.body.clone(), super::typed_data::KIND_UINT8);
            let bk = vm.heap.intern("_bytes");
            vm.heap.set_prop(blob, bk, Value::Obj(bytes));
            let mime = res
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                .map_or_else(String::new, |(_, v)| v.clone());
            let tk = vm.heap.intern("type");
            let tv = vm.heap.intern(&mime);
            vm.heap.set_prop(blob, tk, Value::Str(tv));
            let sk = vm.heap.intern("size");
            vm.heap
                .set_prop(blob, sk, Value::Int(res.body.len() as i32));
            Value::Obj(blob)
        }
        _ => Value::Str(text_val),
    };
    set(vm, "response", response);
    set_ready_state(vm, doc, state, oid, 2);
    set_ready_state(vm, doc, state, oid, 3);
    set_ready_state(vm, doc, state, oid, 4);
    let len = res.body.len() as i64;
    if let Some(upload) = upload {
        fire_xhr_event(vm, doc, state, upload, "load", upload_len, upload_len);
        fire_xhr_event(vm, doc, state, upload, "loadend", upload_len, upload_len);
    }
    fire_xhr_event(vm, doc, state, oid, "progress", len, len);
    fire_xhr_event(vm, doc, state, oid, "load", len, len);
    fire_xhr_event(vm, doc, state, oid, "loadend", len, len);
    let _ = vm.last_error.take();
}

/// Network-error/timeout completion: readyState DONE, the named event on
/// the XHR (and its upload), then loadend; status resets to 0.
pub(super) fn complete_failure(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
    oid: ObjId,
    upload: Option<ObjId>,
    kind: &str,
) {
    let sk = vm.heap.intern("status");
    vm.heap.set_prop(oid, sk, Value::Int(0));
    set_ready_state(vm, doc, state, oid, 4);
    if let Some(upload) = upload {
        fire_xhr_event(vm, doc, state, upload, kind, 0, 0);
        fire_xhr_event(vm, doc, state, upload, "loadend", 0, 0);
    }
    fire_xhr_event(vm, doc, state, oid, kind, 0, 0);
    fire_xhr_event(vm, doc, state, oid, "loadend", 0, 0);
    let _ = vm.last_error.take();
}

/// Drains async sends at the microtask checkpoint: aborted jobs were
/// already removed by `abort()`; timeouts compare real elapsed time
/// (the provider is synchronous, so its duration is the network time).
pub(super) fn drain_pending_xhrs(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
) -> usize {
    #[cfg(feature = "native-vm")]
    {
        let jobs = {
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut st.pending_xhrs)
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
            let entry = {
                let st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.xhrs
                    .get(&job.xid)
                    .map(|e| (e.method.clone(), e.url.clone(), e.headers.clone()))
            };
            let Some((method, url, headers)) = entry else {
                continue;
            };
            let upload_len = job.body.as_ref().map_or(0, Vec::len) as i64;
            let req = crate::host::FetchRequest {
                url,
                method,
                headers,
                body: job.body,
                redirect: None,
                credentials: Some(
                    if job.credentials_include {
                        "include"
                    } else {
                        "same-origin"
                    }
                    .to_owned(),
                ),
            };
            let outcome = provider.as_ref().map(|fetch_fn| fetch_fn(req));
            match outcome {
                Some(Ok(_res))
                    if job.timeout_ms > 0
                        && job.started.elapsed().as_millis() as i64 > job.timeout_ms =>
                {
                    complete_failure(vm, doc, state, job.oid, job.upload, "timeout");
                }
                Some(Ok(res)) => {
                    complete_success(vm, doc, state, job.oid, job.upload, upload_len, &res);
                }
                _ => complete_failure(vm, doc, state, job.oid, job.upload, "error"),
            }
        }
        count
    }
    #[cfg(not(feature = "native-vm"))]
    {
        let _ = (vm, doc, state);
        0
    }
}
