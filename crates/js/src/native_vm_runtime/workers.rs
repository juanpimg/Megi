//! Web Worker execution loop (`run_worker_tasks`) for Boa-free [`JsRuntime`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::error::JsError;
use crate::providers::WorkerLoader;
use crate::vm::value::ObjId;
use crate::vm::{DomRuntime, Value, Vm, VmHost, prop_by_name};

struct WorkerVmHost {
    outbound: Arc<Mutex<Vec<String>>>,
}

impl VmHost for WorkerVmHost {
    fn call(&mut self, id: u16, _this_val: Value, args: &[Value], vm: &mut Vm) -> Value {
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
        let mut vm = Vm::new().with_host(Box::new(WorkerVmHost {
            outbound: Arc::clone(&outbound),
        }));
        let self_k = vm.heap.intern("self");
        vm.heap
            .set_prop(vm.global_obj, self_k, Value::Obj(vm.global_obj));
        let pm_k = vm.heap.intern("postMessage");
        vm.heap
            .set_prop(vm.global_obj, pm_k, Value::NativeFunc(445));
        if let Err(error) = vm.eval(&src) {
            // A worker whose top-level throws reports an error event to the
            // main thread (HTML §10.2.2) instead of failing the page load.
            let _ = deliver_worker_error(main_rt, main_obj, &error, &mut vm);
            continue;
        }
        workers.insert(
            wid,
            WorkerInstance {
                vm,
                main_obj,
                outbound,
            },
        );
    }

    let inboxes: HashMap<u32, Vec<String>> = {
        let state = main_rt.host_state();
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut st.worker_inboxes)
    };

    let mut delivered = 0_usize;
    for (wid, msgs) in inboxes {
        let Some(w) = workers.get_mut(&wid) else {
            continue;
        };
        for msg in msgs {
            if delivered >= max_steps {
                break;
            }
            if let Some(Value::Func(cb)) = prop_by_name(w.vm.global_obj, "onmessage", &w.vm.heap) {
                let ev = w.vm.heap.alloc_object(None);
                let dk = w.vm.heap.intern("data");
                let dv = parse_message(&mut w.vm, &msg);
                w.vm.heap.set_prop(ev, dk, dv);
                w.vm.call_callback_with_this(cb, Value::Obj(w.vm.global_obj), vec![Value::Obj(ev)]);
                w.vm.drain_pending_callbacks();
                if let Some(error) = w.vm.take_last_error() {
                    let _ = deliver_worker_error_typed(main_rt, w.main_obj, &error);
                }
                delivered = delivered.saturating_add(1);
            }
        }
    }

    let mut outbound_pairs = Vec::new();
    for w in workers.values() {
        let out: Vec<String> =
            std::mem::take(&mut *w.outbound.lock().unwrap_or_else(PoisonError::into_inner));
        for msg in out {
            outbound_pairs.push((w.main_obj, msg));
        }
    }
    for (main_obj, msg) in outbound_pairs {
        if delivered >= max_steps {
            break;
        }
        if let Some(Value::Func(cb)) = prop_by_name(main_obj, "onmessage", &main_rt.vm.heap) {
            let ev = main_rt.vm.heap.alloc_object(None);
            let dk = main_rt.vm.heap.intern("data");
            let dv = parse_message(&mut main_rt.vm, &msg);
            main_rt.vm.heap.set_prop(ev, dk, dv);
            main_rt
                .vm
                .call_callback_with_this(cb, Value::Obj(main_obj), vec![Value::Obj(ev)]);
            main_rt.vm.drain_pending_callbacks();
            delivered = delivered.saturating_add(1);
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
fn error_message(vm: &Vm, error: &crate::vm::VmError) -> String {
    if let crate::vm::VmError::Thrown(Value::Obj(id)) = error {
        if let Some(message) = crate::vm::prop_by_name(*id, "message", &vm.heap) {
            let text = message.format(&vm.heap);
            if !text.is_empty() {
                return text;
            }
        }
    }
    error.to_string()
}

/// Delivers an `error` event (`{ message }`) to the worker object's
/// `onerror` handler on the main thread. Returns true if delivered.
fn deliver_worker_error_typed(
    main_rt: &mut DomRuntime,
    main_obj: ObjId,
    error: &crate::vm::VmError,
) -> bool {
    let message = error_message(&main_rt.vm, error);
    deliver_error_message(main_rt, main_obj, &message)
}

fn deliver_worker_error(
    main_rt: &mut DomRuntime,
    main_obj: ObjId,
    error: &crate::vm::VmError,
    worker_vm: &Vm,
) -> bool {
    let message = error_message(worker_vm, error);
    deliver_error_message(main_rt, main_obj, &message)
}

fn deliver_error_message(main_rt: &mut DomRuntime, main_obj: ObjId, message: &str) -> bool {
    let Some(Value::Func(cb)) = prop_by_name(main_obj, "onerror", &main_rt.vm.heap) else {
        return false;
    };
    let ev = main_rt.vm.heap.alloc_object(None);
    let mk = main_rt.vm.heap.intern("message");
    let mv = main_rt.vm.heap.intern(message);
    main_rt.vm.heap.set_prop(ev, mk, Value::Str(mv));
    main_rt
        .vm
        .call_callback_with_this(cb, Value::Obj(main_obj), vec![Value::Obj(ev)]);
    main_rt.vm.drain_pending_callbacks();
    let _ = main_rt.vm.take_last_error();
    true
}
