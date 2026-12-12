//! `WebSocket` handlers for `DomRuntime` (split from `dom_xhr_ws` for
//! the per-file size cap).

use std::sync::{Arc, Mutex, PoisonError};

use super::Vm;
use super::dom_host_state::{NativeHostState, prop_by_name};
use super::heap::Heap;
use super::value::Value;

pub(super) fn create_websocket(
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    let url = args
        .first()
        .map_or_else(String::new, |v| v.format(&vm.heap));
    let obj = vm.heap.alloc_object(None);
    let uk = vm.heap.intern("url");
    let uv = vm.heap.intern(&url);
    vm.heap.set_prop(obj, uk, Value::Str(uv));
    let rk = vm.heap.intern("readyState");
    vm.heap.set_prop(obj, rk, Value::Int(0));
    #[cfg(feature = "native-vm")]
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
    #[cfg(not(feature = "native-vm"))]
    let _ = state;
    for (name, fid) in [("send", 411_u16), ("close", 412)] {
        let pk = vm.heap.intern(name);
        vm.heap.set_prop(obj, pk, Value::NativeFunc(fid));
    }
    Value::Obj(obj)
}

pub(super) fn handle_ws_method(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    #[cfg(feature = "native-vm")]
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
    #[cfg(not(feature = "native-vm"))]
    let _ = (id, this_val, args, state, heap);
    Value::Undefined
}
