//! Web Worker execution loop (`run_worker_tasks`) for Boa-free [`JsRuntime`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::error::JsError;
use crate::providers::WorkerLoader;
use crate::vm::value::{FuncId, ObjId};
use crate::vm::{DomRuntime, Value, Vm, VmHost, prop_by_name};

struct WorkerVmHost {
    outbound: Arc<Mutex<Vec<String>>>,
    listeners: Arc<Mutex<Vec<(String, FuncId)>>>,
}

impl VmHost for WorkerVmHost {
    fn call(&mut self, id: u16, _this_val: Value, args: &[Value], vm: &mut Vm) -> Value {
        if id == 332 {
            // addEventListener(type, callback) in the worker global scope.
            if let Some(Value::Func(func)) = args.get(1).copied() {
                let ty = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                let mut list = self
                    .listeners
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if !list.iter().any(|(t, f)| *t == ty && *f == func) {
                    list.push((ty, func));
                }
            }
            return Value::Undefined;
        }
        if id == 334 {
            if let Some(Value::Func(func)) = args.get(1).copied() {
                let ty = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                self.listeners
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .retain(|(t, f)| !(*t == ty && *f == func));
            }
            return Value::Undefined;
        }
        if id == 445 {
            let msg = match args.first().copied() {
                Some(
                    v @ (Value::Obj(_)
                    | Value::Str(_)
                    | Value::Int(_)
                    | Value::Num(_)
                    | Value::Bool(_)),
                ) => crate::vm::exec_json::json_builtin(38, &[v], &mut vm.heap).format(&vm.heap),
                Some(v) => v.format(&vm.heap),
                None => String::new(),
            };
            self.outbound
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(msg);
        }
        Value::Undefined
    }
}

/// One live dedicated Web Worker instance backed by its own isolated `Vm`.
pub(super) struct WorkerInstance {
    vm: Vm,
    main_obj: ObjId,
    outbound: Arc<Mutex<Vec<String>>>,
    listeners: Arc<Mutex<Vec<(String, FuncId)>>>,
}

/// Instantiates queued `new Worker(url)` calls and pumps bidirectional messages.
pub(super) fn run_worker_tasks(
    main_rt: &mut DomRuntime,
    worker_loader: Option<&WorkerLoader>,
    workers: &mut HashMap<u32, WorkerInstance>,
    max_steps: usize,
) -> Result<usize, JsError> {
    let (requests, terminated) = {
        let state = main_rt.host_state();
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        (
            std::mem::take(&mut st.worker_requests),
            std::mem::take(&mut st.terminated_workers),
        )
    };
    for tid in terminated {
        workers.remove(&tid);
    }

    for (wid, url, main_obj) in requests {
        let Some(loader) = worker_loader else {
            return Err(JsError::Runtime(format!(
                "no WorkerLoader installed for `{url}`"
            )));
        };
        let src = loader(&url)?;
        let outbound = Arc::new(Mutex::new(Vec::new()));
        let listeners: Arc<Mutex<Vec<(String, FuncId)>>> = Arc::new(Mutex::new(Vec::new()));
        let mut vm = Vm::new().with_host(Box::new(WorkerVmHost {
            outbound: Arc::clone(&outbound),
            listeners: Arc::clone(&listeners),
        }));
        let self_k = vm.heap.intern("self");
        vm.heap
            .set_prop(vm.global_obj, self_k, Value::Obj(vm.global_obj));
        let pm_k = vm.heap.intern("postMessage");
        vm.heap
            .set_prop(vm.global_obj, pm_k, Value::NativeFunc(445));
        for (name, id) in [("addEventListener", 332_u16), ("removeEventListener", 334)] {
            let k = vm.heap.intern(name);
            vm.heap.set_prop(vm.global_obj, k, Value::NativeFunc(id));
        }
        if let Err(error) = vm.eval(&src) {
            // A worker whose top-level throws reports an error event to the
            // main thread (HTML §10.2.2) instead of failing the page load.
            let _ = deliver_worker_error(main_rt, main_obj, &error, &vm);
            continue;
        }
        workers.insert(
            wid,
            WorkerInstance {
                vm,
                main_obj,
                outbound,
                listeners,
            },
        );
    }

    // Inbound (main -> worker): take each worker's queue only when
    // delivering, and put back whatever the budget could not deliver.
    let mut delivered = 0_usize;
    let wids: Vec<u32> = {
        let state = main_rt.host_state();
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        st.worker_inboxes.keys().copied().collect()
    };
    for wid in wids {
        if delivered >= max_steps {
            break;
        }
        if !workers.contains_key(&wid) {
            // Worker terminated: its queued messages are dropped with it.
            let state = main_rt.host_state();
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.worker_inboxes.remove(&wid);
            continue;
        }
        let msgs = {
            let state = main_rt.host_state();
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.worker_inboxes.remove(&wid).unwrap_or_default()
        };
        let w = workers.get_mut(&wid).expect("worker checked above");
        let mut remaining: Vec<String> = Vec::new();
        for msg in msgs {
            if delivered >= max_steps {
                remaining.push(msg);
                continue;
            }
            let listener_funcs: Vec<FuncId> = w
                .listeners
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .filter(|(ty, _)| ty == "message")
                .map(|(_, f)| *f)
                .collect();
            let onmessage = prop_by_name(w.vm.global_obj, "onmessage", &w.vm.heap);
            let mut handlers: Vec<FuncId> = listener_funcs;
            if let Some(Value::Func(cb)) = onmessage {
                handlers.push(cb);
            }
            if handlers.is_empty() {
                continue;
            }
            let ev = w.vm.heap.alloc_object(None);
            let dk = w.vm.heap.intern("data");
            let dv = parse_message(&mut w.vm, &msg);
            w.vm.heap.set_prop(ev, dk, dv);
            for cb in handlers {
                if delivered >= max_steps {
                    break;
                }
                w.vm.call_callback_with_this(cb, Value::Obj(w.vm.global_obj), vec![Value::Obj(ev)]);
                w.vm.drain_pending_callbacks();
                if let Some(error) = w.vm.take_last_error() {
                    let _ = deliver_worker_error(main_rt, w.main_obj, &error, &w.vm);
                }
                delivered = delivered.saturating_add(1);
            }
        }
        if !remaining.is_empty() {
            let state = main_rt.host_state();
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let entry = st.worker_inboxes.entry(wid).or_default();
            entry.splice(0..0, remaining);
        }
    }

    // Outbound (worker -> main): same take/put-back discipline.
    let main_objs: Vec<u32> = workers.keys().copied().collect();
    for wid in main_objs {
        if delivered >= max_steps {
            break;
        }
        let Some(w) = workers.get_mut(&wid) else {
            continue;
        };
        let out: Vec<String> =
            std::mem::take(&mut *w.outbound.lock().unwrap_or_else(PoisonError::into_inner));
        let mut remaining: Vec<String> = Vec::new();
        for msg in out {
            if delivered >= max_steps {
                remaining.push(msg);
                continue;
            }
            let onmessage = prop_by_name(w.main_obj, "onmessage", &main_rt.vm.heap);
            let listener_funcs: Vec<FuncId> = {
                let state = main_rt.host_state();
                let st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.worker_listeners
                    .get(&w.main_obj)
                    .map_or_else(Vec::new, |entries| {
                        entries
                            .iter()
                            .filter(|(ty, _)| ty == "message")
                            .map(|(_, f)| *f)
                            .collect()
                    })
            };
            if onmessage.is_none() && listener_funcs.is_empty() {
                continue;
            }
            let ev = main_rt.vm.heap.alloc_object(None);
            let dk = main_rt.vm.heap.intern("data");
            let dv = parse_message(&mut main_rt.vm, &msg);
            main_rt.vm.heap.set_prop(ev, dk, dv);
            let mut cbs: Vec<FuncId> = listener_funcs;
            if let Some(Value::Func(cb)) = onmessage {
                cbs.push(cb);
            }
            for cb in cbs {
                if delivered >= max_steps {
                    break;
                }
                main_rt.vm.call_callback_with_this(
                    cb,
                    Value::Obj(w.main_obj),
                    vec![Value::Obj(ev)],
                );
                main_rt.vm.drain_pending_callbacks();
                delivered = delivered.saturating_add(1);
            }
        }
        if !remaining.is_empty() {
            let mut outbound = w.outbound.lock().unwrap_or_else(PoisonError::into_inner);
            outbound.splice(0..0, remaining);
        }
    }
    Ok(delivered)
}

/// Reconstructs a transported message value from its JSON text in the
/// receiving realm, falling back to the raw string.
fn parse_message(vm: &mut Vm, json: &str) -> Value {
    let text = Value::Str(vm.heap.intern(json));
    let parsed = crate::vm::exec_json::json_builtin(37, &[text], &mut vm.heap);
    match parsed {
        Value::Undefined => Value::Str(vm.heap.intern(json)),
        other => other,
    }
}

/// Extracts a human-readable message from a thrown VM error.
fn error_message_units(vm: &Vm, error: &crate::vm::VmError) -> Vec<u16> {
    if let crate::vm::VmError::Thrown(Value::Obj(id)) = error
        && let Some(message) = crate::vm::prop_by_name(*id, "message", &vm.heap)
    {
        let units = message.format_units(&vm.heap);
        if !units.is_empty() {
            return units;
        }
    }
    error.to_string().encode_utf16().collect()
}

/// Delivers an `error` event (`{ message }`) to the worker object's
/// `onerror` handler on the main thread. Returns true if delivered.
fn deliver_worker_error(
    main_rt: &mut DomRuntime,
    main_obj: ObjId,
    error: &crate::vm::VmError,
    worker_vm: &Vm,
) -> bool {
    let message = error_message_units(worker_vm, error);
    deliver_error_message(main_rt, main_obj, &message)
}

fn deliver_error_message(main_rt: &mut DomRuntime, main_obj: ObjId, units: &[u16]) -> bool {
    let Some(Value::Func(cb)) = prop_by_name(main_obj, "onerror", &main_rt.vm.heap) else {
        return false;
    };
    let ev = main_rt.vm.heap.alloc_object(None);
    let mk = main_rt.vm.heap.intern("message");
    let mv = main_rt.vm.heap.intern_units(units);
    main_rt.vm.heap.set_prop(ev, mk, Value::Str(mv));
    main_rt
        .vm
        .call_callback_with_this(cb, Value::Obj(main_obj), vec![Value::Obj(ev)]);
    main_rt.vm.drain_pending_callbacks();
    let _ = main_rt.vm.take_last_error();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_worker_messages_survive_zero_budget_and_reach_listeners() {
        let doc = megi_html::parse_document("<html><body></body></html>", false);
        let mut main_rt = DomRuntime::new(doc, "about:blank");
        let outbound = Arc::new(Mutex::new(Vec::new()));
        let listeners: Arc<Mutex<Vec<(String, FuncId)>>> = Arc::new(Mutex::new(Vec::new()));
        let mut vm = Vm::new().with_host(Box::new(WorkerVmHost {
            outbound: Arc::clone(&outbound),
            listeners: Arc::clone(&listeners),
        }));
        for (name, id) in [("addEventListener", 332_u16), ("removeEventListener", 334)] {
            let k = vm.heap.intern(name);
            vm.heap.set_prop(vm.global_obj, k, Value::NativeFunc(id));
        }
        let self_k = vm.heap.intern("self");
        vm.heap
            .set_prop(vm.global_obj, self_k, Value::Obj(vm.global_obj));
        vm.eval(
            "globalThis.__got = ''; globalThis.__got2 = ''; \
             self.onmessage = function (e) { globalThis.__got = e.data; }; \
             addEventListener('message', function (e) { globalThis.__got2 = e.data; });",
        )
        .expect("worker script");
        let main_obj = main_rt.vm.heap.alloc_object(None);
        let mut workers: HashMap<u32, WorkerInstance> = HashMap::new();
        workers.insert(
            7,
            WorkerInstance {
                vm,
                main_obj,
                outbound,
                listeners,
            },
        );
        {
            let state = main_rt.host_state();
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.worker_inboxes
                .insert(7, vec!["41".to_owned(), "42".to_owned()]);
        }
        run_worker_tasks(&mut main_rt, None, &mut workers, 0).expect("zero budget");
        {
            let state = main_rt.host_state();
            let st = state.lock().unwrap_or_else(PoisonError::into_inner);
            assert_eq!(
                st.worker_inboxes.get(&7).map(Vec::len),
                Some(2),
                "undelivered messages must stay queued"
            );
        }
        run_worker_tasks(&mut main_rt, None, &mut workers, 10).expect("deliver");
        let w = workers.get_mut(&7).expect("worker");
        assert_eq!(
            w.vm.eval("globalThis.__got")
                .expect("onmessage got")
                .format(&w.vm.heap),
            "42"
        );
        assert_eq!(
            w.vm.eval("globalThis.__got2")
                .expect("listener got")
                .format(&w.vm.heap),
            "42"
        );
    }
}

#[cfg(test)]
mod listener_tests {
    use super::*;
    use crate::vm::DomRuntime;

    #[test]
    fn worker_messages_reach_main_thread_add_event_listeners() {
        let doc = megi_html::parse_document("<html><body></body></html>", false);
        let mut main_rt = DomRuntime::new(doc, "https://x.test/");
        main_rt
            .vm
            .eval(
                "globalThis.__mainGot = ''; \
                 var w = new Worker('w.js'); \
                 w.addEventListener('message', function (e) { globalThis.__mainGot = e.data; }); \
                 w.postMessage(41); w;",
            )
            .expect("worker setup");
        let loader: WorkerLoader = Arc::new(|_url| {
            Ok("self.onmessage = function (e) { postMessage('back:' + e.data); };".to_owned())
        });
        let mut workers: HashMap<u32, WorkerInstance> = HashMap::new();
        run_worker_tasks(&mut main_rt, Some(&loader), &mut workers, 10).expect("pump");
        assert_eq!(
            main_rt
                .vm
                .eval("globalThis.__mainGot")
                .expect("main got")
                .format(&main_rt.vm.heap),
            "back:41"
        );
    }

    #[test]
    fn lone_surrogate_survives_worker_round_trip() {
        // JSON transport escapes lone halves as \udXXX, so a lone
        // surrogate string echoes back with its unit intact.
        let doc = megi_html::parse_document("<html><body></body></html>", false);
        let mut main_rt = DomRuntime::new(doc, "https://x.test/");
        main_rt
            .vm
            .eval(
                "globalThis.__code = -1; \
                 var w = new Worker('w.js'); \
                 w.addEventListener('message', function (e) { globalThis.__code = e.data.charCodeAt(0); }); \
                 w.postMessage('\\uD834'); w;",
            )
            .expect("worker setup");
        let loader: WorkerLoader = Arc::new(|_url| {
            Ok("self.onmessage = function (e) { postMessage(e.data); };".to_owned())
        });
        let mut workers: HashMap<u32, WorkerInstance> = HashMap::new();
        run_worker_tasks(&mut main_rt, Some(&loader), &mut workers, 10).expect("pump");
        assert_eq!(
            main_rt
                .vm
                .eval("globalThis.__code")
                .expect("main got")
                .format(&main_rt.vm.heap),
            "55348"
        );
    }

    #[test]
    fn lone_surrogate_worker_error_message_round_trips() {
        // The error event delivered to the main thread carries the
        // thrown Error's message in WTF-16 units (no lossy decode).
        let doc = megi_html::parse_document("<html><body></body></html>", false);
        let mut main_rt = DomRuntime::new(doc, "https://x.test/");
        main_rt
            .vm
            .eval(
                "globalThis.__code = -1; \
                 var w = new Worker('w.js'); \
                 w.onerror = function (e) { globalThis.__code = e.message.charCodeAt(0); }; \
                 w.postMessage('go'); w;",
            )
            .expect("worker setup");
        let loader: WorkerLoader = Arc::new(|_url| {
            Ok("self.onmessage = function (e) { throw new Error('\\uD834'); };".to_owned())
        });
        let mut workers: HashMap<u32, WorkerInstance> = HashMap::new();
        run_worker_tasks(&mut main_rt, Some(&loader), &mut workers, 10).expect("pump");
        assert_eq!(
            main_rt
                .vm
                .eval("globalThis.__code")
                .expect("main got")
                .format(&main_rt.vm.heap),
            "55348"
        );
    }
}
