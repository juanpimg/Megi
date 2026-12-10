//! WebSocket event polling/delivery for the native runtime.

use std::sync::PoisonError;

use super::JsRuntime;

impl JsRuntime {
    pub fn poll_websockets(&mut self) -> usize {
        use crate::host::WebSocketEvent;
        use crate::vm::{Value, prop_by_name};

        let batches: Vec<_> = {
            let h = self.host_lock();
            let mut st = h.lock().unwrap_or_else(PoisonError::into_inner);
            let sids: Vec<u32> = st.sockets.keys().copied().collect();
            let mut out = Vec::new();
            for sid in sids {
                let events = st
                    .sockets
                    .get_mut(&sid)
                    .map_or_else(Vec::new, |ws| ws.poll());
                if !events.is_empty()
                    && let Some(&obj) = st.socket_objs.get(&sid)
                {
                    out.push((obj, events));
                }
            }
            out
        };

        let mut count = 0_usize;
        for (obj, events) in batches {
            for ev in events {
                count = count.saturating_add(1);
                let (cb_name, arg) = match ev {
                    WebSocketEvent::Open => {
                        let rk = self.inner.vm.heap.intern("readyState");
                        self.inner.vm.heap.set_prop(obj, rk, Value::Int(1));
                        ("onopen", Value::Obj(self.inner.vm.heap.alloc_object(None)))
                    }
                    WebSocketEvent::Close(code) => {
                        let rk = self.inner.vm.heap.intern("readyState");
                        self.inner.vm.heap.set_prop(obj, rk, Value::Int(3));
                        let eobj = self.inner.vm.heap.alloc_object(None);
                        let ck = self.inner.vm.heap.intern("code");
                        self.inner
                            .vm
                            .heap
                            .set_prop(eobj, ck, Value::Int(i32::from(code)));
                        ("onclose", Value::Obj(eobj))
                    }
                    WebSocketEvent::Message(txt) => {
                        let eobj = self.inner.vm.heap.alloc_object(None);
                        let dk = self.inner.vm.heap.intern("data");
                        let dv = self.inner.vm.heap.intern(&txt);
                        self.inner.vm.heap.set_prop(eobj, dk, Value::Str(dv));
                        ("onmessage", Value::Obj(eobj))
                    }
                    WebSocketEvent::Binary(bytes) => {
                        let ab = self.inner.vm.heap.alloc_bytes(bytes, 0);
                        let eobj = self.inner.vm.heap.alloc_object(None);
                        let dk = self.inner.vm.heap.intern("data");
                        self.inner.vm.heap.set_prop(eobj, dk, Value::Obj(ab));
                        ("onmessage", Value::Obj(eobj))
                    }
                    WebSocketEvent::Error(msg) => {
                        let eobj = self.inner.vm.heap.alloc_object(None);
                        let mk = self.inner.vm.heap.intern("message");
                        let mv = self.inner.vm.heap.intern(&msg);
                        self.inner.vm.heap.set_prop(eobj, mk, Value::Str(mv));
                        ("onerror", Value::Obj(eobj))
                    }
                };
                if let Some(Value::Func(cb)) = prop_by_name(obj, cb_name, &self.inner.vm.heap) {
                    self.inner
                        .vm
                        .call_callback_with_this(cb, Value::Obj(obj), vec![arg]);
                    self.inner.vm.drain_pending_callbacks();
                }
            }
        }
        count
    }
}
