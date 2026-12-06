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
            let msg = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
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
        vm.eval(&src).map_err(|e| JsError::Runtime(e.to_string()))?;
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
                let dv = w.vm.heap.intern(&msg);
                w.vm.heap.set_prop(ev, dk, Value::Str(dv));
                w.vm.call_callback_with_this(cb, Value::Obj(w.vm.global_obj), vec![Value::Obj(ev)]);
                w.vm.drain_pending_callbacks();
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
            let dv = main_rt.vm.heap.intern(&msg);
            main_rt.vm.heap.set_prop(ev, dk, Value::Str(dv));
            main_rt
                .vm
                .call_callback_with_this(cb, Value::Obj(main_obj), vec![Value::Obj(ev)]);
            main_rt.vm.drain_pending_callbacks();
            delivered = delivered.saturating_add(1);
        }
    }
    Ok(delivered)
}
