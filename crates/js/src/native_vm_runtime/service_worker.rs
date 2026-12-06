//! Service Worker navigation interception for Boa-free [`JsRuntime`].

use std::sync::{Arc, Mutex, PoisonError};

use crate::SwNavigationResponse;
use crate::providers::WorkerLoader;
use crate::vm::value::FuncId;
use crate::vm::{Value, Vm, VmHost, prop_by_name};

#[derive(Default)]
struct SwState {
    fetch_handler: Option<FuncId>,
    response: Option<SwNavigationResponse>,
}

struct SwVmHost {
    shared: Arc<Mutex<SwState>>,
}

impl VmHost for SwVmHost {
    fn call(&mut self, id: u16, _this_val: Value, args: &[Value], vm: &mut Vm) -> Value {
        match id {
            446 => {
                let kind = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                if kind == "fetch"
                    && let Some(Value::Func(cb)) = args.get(1).copied()
                {
                    self.shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .fetch_handler = Some(cb);
                }
                Value::Undefined
            }
            447 => {
                if let Some(resp_val) = args.first().copied() {
                    let parsed = extract_response(resp_val, vm);
                    self.shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .response = Some(parsed);
                }
                Value::Undefined
            }
            448 => {
                let body = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                let mut status = 200_i32;
                let mut headers_obj = None;
                if let Some(Value::Obj(init)) = args.get(1).copied() {
                    if let Some(sv) = prop_by_name(init, "status", &vm.heap) {
                        status = sv.to_i32(&vm.heap);
                    }
                    if let Some(Value::Obj(h)) = prop_by_name(init, "headers", &vm.heap) {
                        headers_obj = Some(h);
                    }
                }
                let obj = vm.heap.alloc_object(None);
                let bk = vm.heap.intern("body");
                let bv = vm.heap.intern(&body);
                vm.heap.set_prop(obj, bk, Value::Str(bv));
                let sk = vm.heap.intern("status");
                vm.heap.set_prop(obj, sk, Value::Int(status));
                if let Some(h) = headers_obj {
                    let hk = vm.heap.intern("headers");
                    vm.heap.set_prop(obj, hk, Value::Obj(h));
                }
                Value::Obj(obj)
            }
            _ => Value::Undefined,
        }
    }
}

fn extract_response(val: Value, vm: &Vm) -> SwNavigationResponse {
    if let Value::Obj(oid) = val {
        let status = prop_by_name(oid, "status", &vm.heap)
            .map_or(200, |v| v.to_i32(&vm.heap).clamp(100, 599) as u16);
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

/// Evaluates the latest registered Service Worker script and dispatches a `fetch` event.
pub(super) fn try_navigation(
    sw_url: &str,
    loader: Option<&WorkerLoader>,
    target_url: &str,
) -> Option<SwNavigationResponse> {
    let source = loader?(sw_url).ok()?;
    let shared = Arc::new(Mutex::new(SwState::default()));
    let mut vm = Vm::new().with_host(Box::new(SwVmHost {
        shared: Arc::clone(&shared),
    }));
    let self_k = vm.heap.intern("self");
    vm.heap
        .set_prop(vm.global_obj, self_k, Value::Obj(vm.global_obj));
    for (name, id) in [("addEventListener", 446_u16), ("Response", 448)] {
        let k = vm.heap.intern(name);
        vm.heap.set_prop(vm.global_obj, k, Value::NativeFunc(id));
    }
    if vm.eval(&source).is_err() {
        return None;
    }
    let handler = shared
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .fetch_handler?;

    let req = vm.heap.alloc_object(None);
    let uk = vm.heap.intern("url");
    let uv = vm.heap.intern(target_url);
    vm.heap.set_prop(req, uk, Value::Str(uv));

    let ev = vm.heap.alloc_object(None);
    let rqk = vm.heap.intern("request");
    vm.heap.set_prop(ev, rqk, Value::Obj(req));
    let rwk = vm.heap.intern("respondWith");
    vm.heap.set_prop(ev, rwk, Value::NativeFunc(447));

    vm.call_callback_with_this(handler, Value::Obj(vm.global_obj), vec![Value::Obj(ev)]);
    let mut st = shared.lock().unwrap_or_else(PoisonError::into_inner);
    st.response.take()
}
