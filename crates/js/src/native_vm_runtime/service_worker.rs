//! Service Worker registration and navigation interception for the
//! Boa-free [`JsRuntime`] (Service Workers §5, Cache API §5.4 subsets).
//!
//! Worker scripts run in a bare `Vm` whose host implements
//! `addEventListener`, `Response`, `caches` (open/match/put over a store
//! shared with the runtime), and fetch-event `respondWith`/`waitUntil`.
//! Registration evaluation is deferred to the microtask checkpoint.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::SwNavigationResponse;
use crate::providers::WorkerLoader;
use crate::vm::dom_host_state::prop_by_name;
use crate::vm::value::FuncId;
use crate::vm::{DomRuntime, Value, Vm, VmHost};

/// Shared cache store: cache name -> request URL -> stored response.
/// Live service-worker realms by script URL: (Vm, shared handler state).
/// Created on first evaluation and reused across install/fetch events so
/// top-level worker state persists (Service Workers §4).
pub(super) type SwRealms = HashMap<String, (Vm, Arc<Mutex<SwState>>)>;

pub(super) type SwCaches = Arc<Mutex<HashMap<String, HashMap<String, SwNavigationResponse>>>>;

pub(super) fn new_sw_caches() -> SwCaches {
    Arc::new(Mutex::new(HashMap::new()))
}

#[derive(Default)]
pub(super) struct SwState {
    pub(super) fetch_handler: Option<FuncId>,
    pub(super) install_handler: Option<FuncId>,
    pub(super) respond_arg: Option<Value>,
    pub(super) caches: Option<SwCaches>,
    /// Promises passed to `waitUntil()` on install/fetch events.
    pub(super) wait_until: Vec<Value>,
}

struct SwVmHost {
    shared: Arc<Mutex<SwState>>,
}

fn request_key(value: Value, vm: &Vm) -> String {
    match value {
        Value::Str(id) => vm.heap.get_str(id).to_owned(),
        Value::Obj(object) => {
            prop_by_name(object, "url", &vm.heap).map_or_else(String::new, |v| v.format(&vm.heap))
        }
        other => other.format(&vm.heap),
    }
}

fn stored_response_obj(vm: &mut Vm, stored: &SwNavigationResponse) -> Value {
    let obj = vm.heap.alloc_object(None);
    let sk = vm.heap.intern("status");
    vm.heap
        .set_prop(obj, sk, Value::Int(i32::from(stored.status)));
    let body_text = String::from_utf8_lossy(&stored.body).into_owned();
    let bk = vm.heap.intern("body");
    let bv = vm.heap.intern(&body_text);
    vm.heap.set_prop(obj, bk, Value::Str(bv));
    let headers_obj = vm.heap.alloc_object(None);
    for (name, value) in &stored.headers {
        let key = vm.heap.intern(&name.to_ascii_lowercase());
        let val = vm.heap.intern(value);
        vm.heap.set_prop(headers_obj, key, Value::Str(val));
    }
    let hk = vm.heap.intern("headers");
    vm.heap.set_prop(obj, hk, Value::Obj(headers_obj));
    Value::Obj(obj)
}

fn lookup_cache(
    caches: &SwCaches,
    cache_name: Option<&str>,
    key: &str,
) -> Option<SwNavigationResponse> {
    let store = caches.lock().unwrap_or_else(PoisonError::into_inner);
    match cache_name {
        Some(name) => store.get(name).and_then(|cache| cache.get(key)).cloned(),
        None => store.values().find_map(|cache| cache.get(key)).cloned(),
    }
}

impl VmHost for SwVmHost {
    fn call(&mut self, id: u16, _this_val: Value, args: &[Value], vm: &mut Vm) -> Value {
        match id {
            446 => {
                let kind = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                if let Some(Value::Func(cb)) = args.get(1).copied() {
                    let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
                    match kind.as_str() {
                        "fetch" => shared.fetch_handler = Some(cb),
                        "install" => shared.install_handler = Some(cb),
                        _ => {}
                    }
                }
                Value::Undefined
            }
            447 => {
                if let Some(resp_val) = args.first().copied() {
                    self.shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .respond_arg = Some(resp_val);
                }
                Value::Undefined
            }
            448 => {
                // Response constructor: Response(body, init?) or the
                // object form {status, bodyText|body, headers} the demo
                // worker uses.
                let (body_text, mut status, headers_value) = match args.first().copied() {
                    Some(Value::Obj(init)) => {
                        let body = prop_by_name(init, "bodyText", &vm.heap)
                            .or_else(|| prop_by_name(init, "body", &vm.heap))
                            .map_or_else(String::new, |v| v.format(&vm.heap));
                        let status = prop_by_name(init, "status", &vm.heap)
                            .map_or(200, |v| v.to_i32(&vm.heap).clamp(100, 599));
                        let headers = prop_by_name(init, "headers", &vm.heap);
                        (body, status, headers)
                    }
                    Some(other) => (other.format(&vm.heap), 200, None),
                    None => (String::new(), 200, None),
                };
                if let Some(Value::Obj(init)) = args.get(1).copied()
                    && let Some(sv) = prop_by_name(init, "status", &vm.heap)
                {
                    status = sv.to_i32(&vm.heap).clamp(100, 599);
                }
                let obj = vm.heap.alloc_object(None);
                let bk = vm.heap.intern("body");
                let bv = vm.heap.intern(&body_text);
                vm.heap.set_prop(obj, bk, Value::Str(bv));
                let sk = vm.heap.intern("status");
                vm.heap.set_prop(obj, sk, Value::Int(status));
                let headers_obj = normalize_headers_value(headers_value, vm);
                let hk = vm.heap.intern("headers");
                vm.heap.set_prop(obj, hk, Value::Obj(headers_obj));
                Value::Obj(obj)
            }
            672 => {
                // caches.open(name) -> Promise<Cache>
                let name = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                let cache_obj = vm.heap.alloc_object(None);
                let nk = vm.heap.intern("__cacheName");
                let nv = vm.heap.intern(&name);
                vm.heap.set_prop(cache_obj, nk, Value::Str(nv));
                for (method, mid) in [("put", 673_u16), ("match", 674)] {
                    let key = vm.heap.intern(method);
                    vm.heap.set_prop(cache_obj, key, Value::NativeFunc(mid));
                }
                crate::vm::exec_promise::fulfilled(Value::Obj(cache_obj), vm)
            }
            673 => {
                // Cache.put(request, response)
                let Value::Obj(cache_obj) = _this_val else {
                    return Value::Undefined;
                };
                let name = prop_by_name(cache_obj, "__cacheName", &vm.heap)
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                if let (Some(request), Some(response)) =
                    (args.first().copied(), args.get(1).copied())
                {
                    let key = request_key(request, vm);
                    let stored = extract_response(response, vm);
                    let caches = self
                        .shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .caches
                        .clone();
                    if let Some(caches) = caches {
                        caches
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .entry(name)
                            .or_default()
                            .insert(key, stored);
                    }
                }
                crate::vm::exec_promise::fulfilled(Value::Undefined, vm)
            }
            674 => {
                // Cache.match(request)
                let Value::Obj(cache_obj) = _this_val else {
                    return crate::vm::exec_promise::fulfilled(Value::Undefined, vm);
                };
                let name = prop_by_name(cache_obj, "__cacheName", &vm.heap)
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                let caches = self
                    .shared
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .caches
                    .clone();
                let found = args.first().copied().and_then(|request| {
                    let key = request_key(request, vm);
                    caches
                        .as_ref()
                        .and_then(|store| lookup_cache(store, Some(&name), &key))
                });
                let value = found
                    .as_ref()
                    .map_or(Value::Undefined, |stored| stored_response_obj(vm, stored));
                crate::vm::exec_promise::fulfilled(value, vm)
            }
            675 => {
                // caches.match(request)
                let caches = self
                    .shared
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .caches
                    .clone();
                let found = args.first().copied().and_then(|request| {
                    let key = request_key(request, vm);
                    caches
                        .as_ref()
                        .and_then(|store| lookup_cache(store, None, &key))
                });
                let value = found
                    .as_ref()
                    .map_or(Value::Undefined, |stored| stored_response_obj(vm, stored));
                crate::vm::exec_promise::fulfilled(value, vm)
            }
            676 => {
                if let Some(promise) = args.first().copied() {
                    self.shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .wait_until
                        .push(promise);
                }
                Value::Undefined
            }
            _ => Value::Undefined,
        }
    }
}

fn normalize_headers_value(value: Option<Value>, vm: &mut Vm) -> crate::vm::value::ObjId {
    let headers_obj = vm.heap.alloc_object(None);
    if let Some(Value::Obj(source)) = value {
        if let Some(rows) = vm.heap.array_elements(source) {
            // Array-of-pairs form: [["content-type", "..."]].
            let rows: Vec<Value> = rows.to_vec();
            let mut pairs: Vec<(String, String)> = Vec::new();
            for row in rows {
                if let Value::Obj(row_obj) = row
                    && let Some(parts) = vm.heap.array_elements(row_obj)
                    && parts.len() >= 2
                {
                    pairs.push((
                        parts[0].format(&vm.heap).to_ascii_lowercase(),
                        parts[1].format(&vm.heap),
                    ));
                }
            }
            for (name, value) in pairs {
                let key = vm.heap.intern(&name);
                let val = vm.heap.intern(&value);
                vm.heap.set_prop(headers_obj, key, Value::Str(val));
            }
        } else if let Some(source_obj) = vm.heap.object(source) {
            let pairs: Vec<(String, String)> = {
                let shape = vm.heap.shape(source_obj.shape);
                shape
                    .props
                    .iter()
                    .filter_map(|(key, slot)| {
                        source_obj
                            .slots
                            .get(*slot as usize)
                            .map(|v| (vm.heap.get_str(*key).to_owned(), v.format(&vm.heap)))
                    })
                    .collect()
            };
            for (name, value) in pairs {
                let val = vm.heap.intern(&value);
                let k = vm.heap.intern(&name.to_ascii_lowercase());
                vm.heap.set_prop(headers_obj, k, Value::Str(val));
            }
        }
    }
    headers_obj
}

pub(super) fn extract_response(val: Value, vm: &Vm) -> SwNavigationResponse {
    if let Value::Obj(oid) = val {
        let status = prop_by_name(oid, "status", &vm.heap)
            .map_or(200, |v| v.to_f64(&vm.heap).clamp(100.0, 599.0) as u16);
        let body = prop_by_name(oid, "body", &vm.heap)
            .map_or_else(String::new, |v| v.format(&vm.heap))
            .into_bytes();
        let mut headers = Vec::new();
        if let Some(Value::Obj(hobj)) = prop_by_name(oid, "headers", &vm.heap)
            && let Some(ho) = vm.heap.object(hobj)
        {
            let shape = vm.heap.shape(ho.shape);
            for (&k, &slot) in &shape.props {
                if let Some(v) = ho.slots.get(slot as usize) {
                    headers.push((vm.heap.get_str(k).to_owned(), v.format(&vm.heap)));
                }
            }
        }
        return SwNavigationResponse {
            status,
            headers,
            body,
        };
    }
    SwNavigationResponse {
        status: 200,
        headers: Vec::new(),
        body: val.format(&vm.heap).into_bytes(),
    }
}

/// Evaluates a worker script in a fresh SW realm sharing `caches`.
pub(super) fn eval_sw(source: &str, shared: &Arc<Mutex<SwState>>, caches: &SwCaches) -> Option<Vm> {
    {
        let mut st = shared.lock().unwrap_or_else(PoisonError::into_inner);
        st.caches = Some(Arc::clone(caches));
    }
    let mut vm = Vm::new().with_host(Box::new(SwVmHost {
        shared: Arc::clone(shared),
    }));
    let self_k = vm.heap.intern("self");
    vm.heap
        .set_prop(vm.global_obj, self_k, Value::Obj(vm.global_obj));
    for (name, id) in [
        ("addEventListener", 446_u16),
        ("Response", 448),
        ("__megi_sw_wait_until", 676),
    ] {
        let k = vm.heap.intern(name);
        vm.heap.set_prop(vm.global_obj, k, Value::NativeFunc(id));
    }
    let caches_obj = vm.heap.alloc_object(None);
    for (name, id) in [("open", 672_u16), ("match", 675)] {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(caches_obj, key, Value::NativeFunc(id));
    }
    let caches_key = vm.heap.intern("caches");
    vm.heap
        .set_prop(vm.global_obj, caches_key, Value::Obj(caches_obj));
    if vm.eval(source).is_err() {
        return None;
    }
    Some(vm)
}

fn extendable_event(vm: &mut Vm, ty: &str) -> Value {
    let ev = vm.heap.alloc_object(None);
    let tk = vm.heap.intern("type");
    let tv = vm.heap.intern(ty);
    vm.heap.set_prop(ev, tk, Value::Str(tv));
    let wk = vm.heap.intern("waitUntil");
    vm.heap.set_prop(ev, wk, Value::NativeFunc(676));
    Value::Obj(ev)
}

/// Runs microtasks until every recorded `waitUntil()` promise settles
/// (bounded rounds); a rejection fails the install (Service Workers §5.2).
pub(super) fn drain_wait_until(vm: &mut Vm, shared: &Arc<Mutex<SwState>>) -> Result<(), String> {
    let mut seen: Vec<Value> = Vec::new();
    for _ in 0..100 {
        vm.run_microtasks();
        {
            let mut st = shared.lock().unwrap_or_else(PoisonError::into_inner);
            seen.append(&mut st.wait_until);
        }
        let mut pending = false;
        for value in &seen {
            if let Value::Obj(id) = value {
                match crate::vm::exec_promise::promise_state(&vm.heap, *id) {
                    Some((_, true)) => {
                        return Err("service worker waitUntil promise rejected".to_owned());
                    }
                    Some(_) => {}
                    None => {
                        pending = crate::vm::exec_promise::is_pending_our_promise(&vm.heap, *id);
                    }
                }
            }
        }
        if !pending {
            return Ok(());
        }
    }
    Ok(())
}

/// Drains pending `navigator.serviceWorker.register()` calls: loads and
/// evaluates each worker script, dispatches `install`, and settles the
/// registration promise with `{ state: "activated", scope, active }`.
pub(super) fn drain_registrations(
    inner: &mut DomRuntime,
    loader: Option<&WorkerLoader>,
    caches: &SwCaches,
    realms: &mut SwRealms,
) -> usize {
    let jobs = {
        let state = inner.host_state();
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut st.sw_pending_registrations)
    };
    if jobs.is_empty() {
        return 0;
    }
    let count = jobs.len();
    for job in jobs {
        let outcome: Result<crate::vm::value::ObjId, String> = (|| {
            // Reuse the realm for this script URL when one exists (a
            // re-registration); otherwise evaluate it once and keep it
            // for later fetch events.
            let (mut vm, shared) = match realms.remove(&job.url) {
                Some(pair) => pair,
                None => {
                    let load = loader.ok_or_else(|| "no worker loader installed".to_owned())?;
                    let source = load(&job.url).map_err(|e| e.to_string())?;
                    let shared = Arc::new(Mutex::new(SwState::default()));
                    let vm = eval_sw(&source, &shared, caches)
                        .ok_or_else(|| "service worker script failed to evaluate".to_owned())?;
                    (vm, shared)
                }
            };
            let install_handler = shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .install_handler;
            if let Some(handler) = install_handler {
                let ev = extendable_event(&mut vm, "install");
                vm.call_callback_with_this(handler, Value::Obj(vm.global_obj), vec![ev]);
                if let Some(error) = vm.take_last_error() {
                    return Err(error.to_string());
                }
                drain_wait_until(&mut vm, &shared)?;
            }
            realms.insert(job.url.clone(), (vm, shared));
            let reg = inner.vm.heap.alloc_object(None);
            let sk = inner.vm.heap.intern("state");
            let sv = inner.vm.heap.intern("activated");
            inner.vm.heap.set_prop(reg, sk, Value::Str(sv));
            let cok = inner.vm.heap.intern("scope");
            let cov = inner.vm.heap.intern(&job.scope);
            inner.vm.heap.set_prop(reg, cok, Value::Str(cov));
            let active = inner.vm.heap.alloc_object(None);
            let uk = inner.vm.heap.intern("scriptURL");
            let uv = inner.vm.heap.intern(&job.url);
            inner.vm.heap.set_prop(active, uk, Value::Str(uv));
            let ak = inner.vm.heap.intern("active");
            inner.vm.heap.set_prop(reg, ak, Value::Obj(active));
            Ok(reg)
        })();
        match outcome {
            Ok(reg) => inner.vm.settle_promise(job.promise, Value::Obj(reg), false),
            Err(message) => {
                let message_value = Value::Str(inner.vm.heap.intern(&message));
                let error = crate::vm::exec_collections::error_builtin(
                    91,
                    Value::Undefined,
                    &[message_value],
                    &mut inner.vm.heap,
                );
                inner.vm.settle_promise(job.promise, error, true);
            }
        }
    }
    count
}
