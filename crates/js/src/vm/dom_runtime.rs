//! Boa-free Web-standard DOM runtime built on [`super::Vm`] and [`megi_core::Document`].
//!
//! Unlike the legacy callback-style `DomHost` in `host.rs`, `DomRuntime` installs real
//! ECMAScript property accessors (`textContent`, `innerHTML`, `outerHTML`, `id`,
//! `className`, `tagName`, `children`, `parentNode`, `firstChild`, `nextSibling`,
//! `document.body`, `document.head`, `document.title`) backed by `Value::Accessor`.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;

use super::dom_events::{UiDispatch, UiEventFields, dispatch_ui_event_from_state};
use super::dom_host_state::{
    ListenerTarget, NativeHostState, install_accessor, resolve_listener_target, sync_storage_after,
    sync_storage_before,
};
use super::heap::Heap;
use super::value::{ObjId, Value};
use super::{Vm, VmError, VmHost};

/// Self-contained, `boa_engine`-free JS runtime bound to a `megi_core::Document`.
pub struct DomRuntime {
    pub vm: Vm,
    doc: Arc<Mutex<Document>>,
    host_state: Arc<Mutex<NativeHostState>>,
}

impl DomRuntime {
    /// Creates a native-VM runtime over `doc` and installs `document`/`window` globals.
    #[must_use]
    pub fn new(doc: Document, url: impl Into<String>) -> Self {
        let doc = Arc::new(Mutex::new(doc));
        let mut vm = Vm::new();
        let node_proto = install_node_prototype(&mut vm.heap, vm.global_obj);
        install_dom_interfaces(&mut vm.heap, vm.global_obj, node_proto);
        let url_str = url.into();
        let (web_apis, doc_obj) = super::dom_web_apis::install_web_apis(
            &mut vm.heap,
            vm.global_obj,
            node_proto,
            &url_str,
        );
        let mut state = NativeHostState::new(url_str, doc_obj, vm.global_obj, node_proto);
        super::dom_providers::install_provider_apis(
            &mut vm.heap,
            vm.global_obj,
            node_proto,
            doc_obj,
            &mut state,
        );
        super::dom_browser_apis::install_browser_apis(&mut vm.heap, vm.global_obj, doc_obj);
        let host_state = Arc::new(Mutex::new(state));
        vm = vm.with_host(Box::new(WebDomHost {
            doc: Arc::clone(&doc),
            node_proto,
            host_state: Arc::clone(&host_state),
            web_apis,
        }));
        Self {
            vm,
            doc,
            host_state,
        }
    }

    /// Returns shared host state (providers, cookies, readyState, canvas store, listeners).
    #[must_use]
    pub fn host_state(&self) -> Arc<Mutex<NativeHostState>> {
        Arc::clone(&self.host_state)
    }

    /// Evaluates a script string and returns its formatted completion value.
    pub fn eval(&mut self, script: &str) -> Result<String, VmError> {
        let value = self.vm.eval(script)?;
        Ok(value.format(&self.vm.heap))
    }

    /// Runs queued timers, microtasks, and resolved `Promise` continuations.
    /// Describes a VM error via the thrown object's `name`/`message` so the
    /// embedder sees `TypeError: ...` instead of a heap handle (Test262 §5.2).
    pub fn describe_error(&self, error: &VmError) -> String {
        if let VmError::Thrown(Value::Obj(id)) = error {
            let name = self
                .vm
                .heap
                .find_prop_name(*id, "name")
                .map(|value| value.format(&self.vm.heap))
                .unwrap_or_else(|| "Error".to_owned());
            let message = self
                .vm
                .heap
                .find_prop_name(*id, "message")
                .map(|value| value.format(&self.vm.heap));
            return match message {
                Some(message) if !message.is_empty() => format!("{name}: {message}"),
                _ => name,
            };
        }
        error.to_string()
    }

    /// HTML §8.1.3.7.6: an uncaught exception reaches `window.onerror`.
    pub fn dispatch_uncaught_error(&mut self, message: &str) -> Result<(), VmError> {
        let key = self.vm.heap.intern("onerror");
        let handler = self
            .vm
            .heap
            .get_prop(self.vm.global_obj, key)
            .map(|(value, _)| value);
        if let Some(Value::Func(func)) = handler {
            let message_value = self.vm.heap.intern(message);
            self.vm.call_callback_with_this(
                func,
                Value::Obj(self.vm.global_obj),
                vec![Value::Str(message_value)],
            );
        }
        Ok(())
    }

    /// Delivers queued WebSocket open errors to their JS `onerror` handlers.
    pub fn drain_ws_errors(&mut self) -> Result<(), VmError> {
        let errors = std::mem::take(
            &mut self
                .host_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .ws_errors,
        );
        for (object, message) in errors {
            let key = self.vm.heap.intern("onerror");
            let handler = self.vm.heap.get_prop(object, key).map(|(value, _)| value);
            if let Some(Value::Func(func)) = handler {
                let state_key = self.vm.heap.intern("readyState");
                self.vm.heap.set_prop(object, state_key, Value::Int(3));
                let event = self.vm.heap.alloc_object(None);
                let message_key = self.vm.heap.intern("message");
                let message_value = self.vm.heap.intern(&message);
                self.vm
                    .heap
                    .set_prop(event, message_key, Value::Str(message_value));
                self.vm
                    .call_callback_with_this(func, Value::Obj(object), vec![Value::Obj(event)]);
            }
        }
        Ok(())
    }

    pub fn run_timers(&mut self) {
        self.vm.run_timers();
    }

    /// Runs queued microtasks without advancing macrotask timers.
    pub fn run_microtasks(&mut self) {
        self.vm.run_microtasks();
    }

    /// Returns captured `console.log` lines.
    #[must_use]
    pub fn console_output(&self) -> &[String] {
        self.vm.console_output()
    }

    /// Drains captured `console.log` lines.
    pub fn drain_console(&mut self) -> Vec<String> {
        self.vm.drain_console()
    }

    /// Borrows the live document guard (ADR-002: Boa-free runtime).
    pub(crate) fn document_guard(&self) -> std::sync::MutexGuard<'_, Document> {
        self.doc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Shared handle to the live DOM document.
    #[must_use]
    pub fn document(&self) -> Arc<Mutex<Document>> {
        Arc::clone(&self.doc)
    }

    /// Replaces the backing document, returning the previous one.
    pub fn replace_document(&mut self, new_doc: Document) -> Document {
        let mut guard = self.doc.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut *guard, new_doc)
    }

    /// Dispatches a synthetic DOM event from Rust (`None` targets `window`).
    pub fn dispatch_event_from_host(
        &mut self,
        target: ListenerTarget,
        event_type: &str,
        bubbles: bool,
    ) -> Result<bool, VmError> {
        self.dispatch_ui_event_from_host(target, event_type, bubbles, true, &UiEventFields::Simple)
    }

    /// Dispatches a structured UI event from Rust to JS listeners.
    pub fn dispatch_ui_event_from_host(
        &mut self,
        target: ListenerTarget,
        event_type: &str,
        bubbles: bool,
        cancelable: bool,
        fields: &UiEventFields,
    ) -> Result<bool, VmError> {
        dispatch_ui_event_from_state(
            &mut self.vm,
            &self.doc,
            &self.host_state,
            UiDispatch {
                target,
                event_type,
                bubbles,
                cancelable,
                extra: fields,
            },
        )
    }

    /// Consumes the runtime and returns the mutated [`Document`].
    #[must_use]
    pub fn into_document(self) -> Document {
        drop(self.vm);
        match Arc::try_unwrap(self.doc) {
            Ok(mutex) => mutex.into_inner().unwrap_or_else(PoisonError::into_inner),
            Err(arc) => arc.lock().unwrap_or_else(PoisonError::into_inner).clone(),
        }
    }
}

struct WebDomHost {
    doc: Arc<Mutex<Document>>,
    node_proto: ObjId,
    host_state: Arc<Mutex<NativeHostState>>,
    web_apis: super::dom_web_apis::WebApiState,
}

impl WebDomHost {}

impl VmHost for WebDomHost {
    fn call(&mut self, id: u16, this_val: Value, args: &[Value], vm: &mut Vm) -> Value {
        let result = match id {
            65 => {
                let Some(Value::Func(func)) = args.first().copied() else {
                    return Value::Undefined;
                };
                let mut st = self
                    .host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let tid = st.next_timer;
                st.next_timer = st.next_timer.saturating_add(1);
                let delay = args
                    .get(1)
                    .map_or(0.0, |value| value.to_f64(&vm.heap))
                    .max(0.0) as u64;
                let now = st.now_ms;
                st.timers.push((tid, now.saturating_add(delay), 0, func));
                Value::Int(tid as i32)
            }
            450 => {
                // HTML §9.4: postMessage queues a task; the event loop
                // delivers it as a `message` event on the window.
                let message = args
                    .first()
                    .map_or_else(String::new, |value| value.format(&vm.heap));
                self.host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .message_queue
                    .push(message);
                Value::Undefined
            }
            67 => {
                let Some(Value::Func(func)) = args.first().copied() else {
                    return Value::Undefined;
                };
                let delay = args
                    .get(1)
                    .map_or(0.0, |value| value.to_f64(&vm.heap))
                    .max(1.0) as u64;
                let mut st = self
                    .host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let tid = st.next_timer;
                st.next_timer = st.next_timer.saturating_add(1);
                let now = st.now_ms;
                st.timers
                    .push((tid, now.saturating_add(delay), delay, func));
                Value::Int(tid as i32)
            }
            66 => {
                let Some(tid) = args.first().map(|v| v.to_i32(&vm.heap)) else {
                    return Value::Bool(false);
                };
                let mut st = self
                    .host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let before = st.timers.len();
                st.timers
                    .retain(|(existing, _, _, _)| *existing as i32 != tid);
                Value::Bool(st.timers.len() < before)
            }
            98 => {
                let Some(Value::Func(func)) = args.first().copied() else {
                    return Value::Undefined;
                };
                self.host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .timers
                    .push((u32::MAX, 0, 1, func));
                Value::Undefined
            }
            332 => {
                let Some(Value::Func(func)) = args.get(1).copied() else {
                    return Value::Undefined;
                };
                let ty = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                let mut st = self
                    .host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let target = resolve_listener_target(this_val, &st, &vm.heap);
                st.listeners.entry((target, ty)).or_default().push(func);
                Value::Bool(true)
            }
            333 => {
                let st = self
                    .host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let target = resolve_listener_target(this_val, &st, &vm.heap);
                let (ty, event_val) = match args.first().copied() {
                    Some(Value::Obj(ev_oid)) => {
                        let tkey = vm.heap.intern("type");
                        let ty = vm
                            .heap
                            .get_prop(ev_oid, tkey)
                            .map_or_else(String::new, |(v, _)| v.format(&vm.heap));
                        (ty, Value::Obj(ev_oid))
                    }
                    other => {
                        let ty = other.map_or_else(String::new, |v| v.format(&vm.heap));
                        let ev = vm.heap.alloc_object(None);
                        let tkey = vm.heap.intern("type");
                        let tval = vm.heap.intern(&ty);
                        vm.heap.set_prop(ev, tkey, Value::Str(tval));
                        (ty, Value::Obj(ev))
                    }
                };
                let funcs = st.listeners.get(&(target, ty)).cloned().unwrap_or_default();
                drop(st);
                for func in funcs {
                    vm.queue_callback(func, this_val, vec![event_val]);
                }
                Value::Bool(true)
            }
            352..=361 => {
                let is_local = (352..=356).contains(&id);
                {
                    let map = if is_local {
                        &mut self.web_apis.local_storage
                    } else {
                        &mut self.web_apis.session_storage
                    };
                    sync_storage_before(is_local, map, &self.host_state);
                }
                let out = super::dom_web_apis::handle_web_api(
                    id,
                    this_val,
                    args,
                    &mut self.web_apis,
                    &self.doc,
                    &mut vm.heap,
                );
                let map = if is_local {
                    &self.web_apis.local_storage
                } else {
                    &self.web_apis.session_storage
                };
                sync_storage_after(id, map, &self.host_state);
                out
            }
            id @ (350..=375 | 501..=512) => super::dom_web_apis::handle_web_api(
                id,
                this_val,
                args,
                &mut self.web_apis,
                &self.doc,
                &mut vm.heap,
            ),
            id @ (380..=400 | 421..=426) => super::dom_providers::handle_provider_api(
                id,
                this_val,
                args,
                &self.host_state,
                &self.doc,
                &mut vm.heap,
            ),
            id @ (401..=419 | 427..=430) => super::dom_net_canvas::handle_net_canvas_api(
                id,
                this_val,
                args,
                &self.host_state,
                &self.doc,
                vm,
            ),
            420 => Value::Bool(
                self.host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .allow_eval,
            ),
            431 | 432 => {
                if let Value::Obj(ev_oid) = this_val {
                    let allow = id == 432
                        || super::dom_host_state::prop_by_name(ev_oid, "cancelable", &vm.heap)
                            .is_none_or(|v| v.to_bool(&vm.heap));
                    if allow {
                        let k = vm.heap.intern(if id == 431 {
                            "defaultPrevented"
                        } else {
                            "__stopped"
                        });
                        vm.heap.set_prop(ev_oid, k, Value::Bool(true));
                    }
                }
                Value::Undefined
            }
            id @ 433..=443 => super::dom_browser_apis::handle_browser_api(
                id,
                this_val,
                args,
                &self.host_state,
                &mut vm.heap,
            ),
            _ => super::dom_node_ops::call_dom(
                id,
                this_val,
                args,
                self.node_proto,
                &self.doc,
                &self.host_state,
                &mut vm.heap,
            ),
        };
        // WHATWG DOM §4.8.4: a mutation may redistribute slotted nodes, and
        // every changed slot gets a slotchange event.
        if super::slotchange::may_change_distribution(id) {
            super::slotchange::queue_slotchange_events(
                vm,
                &self.doc,
                &self.host_state,
                self.node_proto,
            );
        }
        result
    }

    fn run_timers(&mut self, vm: &mut Vm) {
        let (pending, rafs) = {
            let mut st = self
                .host_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            (
                std::mem::take(&mut st.timers),
                std::mem::take(&mut st.raf_timers),
            )
        };
        let now = self
            .host_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .now_ms;
        for (id, due, interval, func) in pending {
            if due <= now {
                vm.queue_callback(func, Value::Undefined, Vec::new());
                if interval > 0 {
                    let mut st = self
                        .host_state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    st.timers
                        .push((id, now.saturating_add(interval), interval, func));
                }
            } else {
                let mut st = self
                    .host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                st.timers.push((id, due, interval, func));
            }
        }
        for (_, func) in rafs {
            vm.queue_callback(func, Value::Undefined, vec![Value::from_f64(16.0)]);
        }
    }
}

/// Exposes DOM interface constructors on `globalThis`. Their prototypes are
/// shared with the node prototype so `instanceof` and reflected methods work.
fn install_dom_interfaces(heap: &mut Heap, global_obj: ObjId, node_proto: ObjId) {
    for name in [
        "Node",
        "Element",
        "HTMLElement",
        "HTMLSlotElement",
        "Text",
        "Event",
        "CustomElementRegistry",
        "ShadowRoot",
        "DocumentFragment",
        "CharacterData",
    ] {
        let mut chunk = super::bytecode::Chunk::default();
        chunk.emit(super::bytecode::Op::LoadUndef(0));
        chunk.emit(super::bytecode::Op::Return(0));
        chunk.num_regs = 1;
        let body_id = heap.alloc_chunk(chunk);
        let name_id = heap.intern(name);
        let func_id = heap.alloc_function(super::heap::JsFunction {
            name: Some(name_id),
            params: Vec::new(),
            body: super::heap::FuncBody::Compiled(body_id),
            captured_env: None,
            prototype: Some(node_proto),
            bound_this: None,
            bound_args: Vec::new(),
            super_ctor: None,
            props: None,
        });
        heap.set_prop(global_obj, name_id, Value::Func(func_id));
    }
}

fn install_node_prototype(heap: &mut Heap, global_obj: ObjId) -> ObjId {
    let proto = heap.alloc_object(None);
    let proto_key = heap.intern("__MegiNodeProto");
    heap.set_prop(global_obj, proto_key, Value::Obj(proto));
    for (k, gid, sid) in [
        ("value", Some(471_u16), Some(472)),
        ("textContent", Some(312_u16), Some(313_u16)),
        ("innerHTML", Some(314), Some(315)),
        ("outerHTML", Some(316), None),
        ("id", Some(317), Some(318)),
        ("className", Some(319), Some(320)),
        ("classList", Some(446), None),
        ("shadowRoot", Some(452), None),
        ("slot", Some(453), Some(454)),
        ("assignedSlot", Some(455), None),
        ("src", Some(334), Some(335)),
        ("type", Some(336), Some(337)),
        ("tagName", Some(321), None),
        ("nodeName", Some(321), None),
        ("nodeType", Some(376), None),
        ("children", Some(322), None),
        ("parentNode", Some(323), None),
        ("firstChild", Some(324), None),
        ("nextSibling", Some(325), None),
        ("previousSibling", Some(377), None),
        ("lastChild", Some(378), None),
        ("parentElement", Some(379), None),
        ("childNodes", Some(459), None),
        ("nextElementSibling", Some(460), None),
        ("previousElementSibling", Some(461), None),
    ] {
        install_accessor(heap, proto, k, gid, sid);
    }
    for (k, id) in [
        ("getAttribute", 326_u16),
        ("setAttribute", 327),
        ("removeAttribute", 328),
        ("hasAttribute", 329),
        ("appendChild", 330),
        ("removeChild", 331),
        ("addEventListener", 332),
        ("dispatchEvent", 333),
        ("insertBefore", 338),
        ("replaceChild", 339),
        ("cloneNode", 340),
        ("contains", 341),
        ("hasChildNodes", 342),
        ("remove", 343),
        ("getRootNode", 344),
        ("matches", 345),
        ("closest", 346),
        ("querySelector", 347),
        ("querySelectorAll", 348),
        ("getElementsByTagName", 349),
        ("getElementsByClassName", 464),
        ("attachShadow", 451),
        ("assignedNodes", 456),
        ("assignedElements", 457),
        ("assign", 458),
    ] {
        let key = heap.intern(k);
        heap.set_prop(proto, key, Value::NativeFunc(id));
    }
    proto
}
