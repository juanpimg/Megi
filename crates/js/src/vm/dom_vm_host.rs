//! `VmHost` bridge from the native VM to the DOM runtime.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;

use super::dom_host_state::{NativeHostState, resolve_listener_target};
use super::dom_storage_sync::{sync_storage_after, sync_storage_before};
use super::dom_web_apis::WebApiState;
use super::value::{ObjId, Value};
use super::{Vm, VmHost};

pub(super) struct WebDomHost {
    doc: Arc<Mutex<Document>>,
    node_proto: ObjId,
    host_state: Arc<Mutex<NativeHostState>>,
    web_apis: super::dom_web_apis::WebApiState,
}

impl WebDomHost {
    pub(super) fn new(
        doc: Arc<Mutex<Document>>,
        node_proto: ObjId,
        host_state: Arc<Mutex<NativeHostState>>,
        web_apis: WebApiState,
    ) -> Self {
        Self {
            doc,
            node_proto,
            host_state,
            web_apis,
        }
    }
}

impl VmHost for WebDomHost {
    fn call(&mut self, id: u16, this_val: Value, args: &[Value], vm: &mut Vm) -> Value {
        let result = match id {
            65 | 66 | 67 | 98 | 450 => {
                return super::dom_timers::handle_timer_api(id, args, &self.host_state, vm);
            }
            332 => super::dom_event_fields::add_listener(vm, &self.host_state, this_val, args),
            334 => super::dom_event_fields::remove_listener(vm, &self.host_state, this_val, args),
            333 => {
                // dispatchEvent(event): phased dispatch with capture, at
                // target, and bubble listeners (DOM §2.9).
                if let Some(Value::Obj(ev_oid)) = args.first().copied()
                    && !super::dom_event_ctor::is_dispatchable_object(vm, ev_oid)
                {
                    super::dom_interfaces::throw_named(
                        vm,
                        "TypeError",
                        "Failed to execute 'dispatchEvent' on 'EventTarget': parameter 1 is not of type 'Event'.",
                    );
                    return Value::Undefined;
                }
                let data = {
                    let st = self
                        .host_state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    let target = resolve_listener_target(this_val, &st, &vm.heap);
                    match args.first().copied() {
                        Some(Value::Obj(ev_oid)) => {
                            let tkey = vm.heap.intern("type");
                            let ty = vm
                                .heap
                                .get_prop(ev_oid, tkey)
                                .map_or_else(String::new, |(v, _)| v.format(&vm.heap));
                            let bubbles =
                                super::dom_host_state::prop_by_name(ev_oid, "bubbles", &vm.heap)
                                    .is_some_and(|v| v.to_bool(&vm.heap));
                            Some((target, ev_oid, ty, bubbles))
                        }
                        // Legacy string form dispatchEvent("click"):
                        // synthesize a minimal non-bubbling event object.
                        other => {
                            let ty = other.map_or_else(String::new, |v| v.format(&vm.heap));
                            if ty.is_empty() {
                                return Value::Undefined;
                            }
                            let ev = vm.heap.alloc_object(None);
                            let tkey = vm.heap.intern("type");
                            let tval = vm.heap.intern(&ty);
                            vm.heap.set_prop(ev, tkey, Value::Str(tval));
                            Some((target, ev, ty, false))
                        }
                    }
                };
                let Some((target, ev_oid, ty, bubbles)) = data else {
                    return Value::Undefined;
                };
                match super::dom_events::dispatch_existing_event(
                    vm,
                    &self.doc,
                    &self.host_state,
                    target,
                    ev_oid,
                    &ty,
                    bubbles,
                ) {
                    Ok(not_prevented) => Value::Bool(not_prevented),
                    Err(error) => {
                        vm.last_error = Some(error);
                        Value::Undefined
                    }
                }
            }
            352..=361 => {
                // Sandboxed opaque-origin documents cannot access storage.
                if self
                    .host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .opaque_origin
                {
                    super::dom_interfaces::throw_named(
                        vm,
                        "SecurityError",
                        "Failed to read the 'localStorage' property from 'Window': Access is denied for this document.",
                    );
                    return Value::Undefined;
                }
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
            id @ (350..=375 | 501..=512 | 613 | 800..=861 | 1000..=1061) => {
                super::dom_web_apis::handle_web_api(
                    id,
                    this_val,
                    args,
                    &mut self.web_apis,
                    &self.doc,
                    &mut vm.heap,
                )
            }
            id @ (380..=400 | 421..=426 | 470) => super::dom_providers::handle_provider_api(
                id,
                this_val,
                args,
                &self.host_state,
                &self.doc,
                &mut vm.heap,
            ),
            id @ (560..=562) => super::dom_node_extras::handle_client_rect_api(
                id,
                this_val,
                args,
                &self.host_state,
                &self.doc,
                &mut vm.heap,
            ),
            id @ (401..=419
            | 427..=430
            | 540..=544
            | 581..=601
            | 621..=632
            | 645
            | 663..=669
            | 1081
            | 1088..=1090) => super::dom_net_canvas::handle_net_canvas_api(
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
            1076 => super::dom_event_ctor::init_event(vm, this_val, args),
            1082 => super::dom_abort::handle_abort_api(id, this_val, args, &self.host_state, vm),
            1075 => {
                // Prelude AbortSignal._abort hook: drop listeners tagged
                // with this prelude signal id (DOM 4.1 removal).
                let signal_id = args.first().map_or(0, |v| v.to_i32(&vm.heap)) as u32;
                let mut st = self
                    .host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                for list in st.listeners.values_mut() {
                    list.retain(|entry| entry.signal_id != Some(signal_id));
                }
                Value::Undefined
            }
            1077..=1080 => super::dom_validity::handle_validity(
                id,
                this_val,
                args,
                &self.host_state,
                &self.doc,
                vm,
            ),
            431 | 432 | 1070 => {
                if let Value::Obj(ev_oid) = this_val {
                    let passive =
                        super::dom_host_state::prop_by_name(ev_oid, "__megiPassive", &vm.heap)
                            .is_some_and(|v| v.to_bool(&vm.heap));
                    let allow = id != 431
                        || (!passive
                            && super::dom_host_state::prop_by_name(ev_oid, "cancelable", &vm.heap)
                                .is_none_or(|v| v.to_bool(&vm.heap)));
                    if allow {
                        let key_name = match id {
                            431 => "defaultPrevented",
                            432 => "__stopped",
                            _ => "__stoppedImmediate",
                        };
                        let k = vm.heap.intern(key_name);
                        vm.heap.set_prop(ev_oid, k, Value::Bool(true));
                        if id == 1070 {
                            let sk = vm.heap.intern("__stopped");
                            vm.heap.set_prop(ev_oid, sk, Value::Bool(true));
                        }
                    }
                }
                Value::Undefined
            }
            439 => {
                // navigator.serviceWorker.register(): defer evaluation of
                // the worker script to the microtask checkpoint (the
                // drain runs the install event and settles this promise).
                let raw_url = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                let (resolved_url, scope) = {
                    #[cfg(feature = "native-vm")]
                    {
                        let base = self
                            .host_state
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .url
                            .clone();
                        let resolved = crate::host::resolve_url_against(&base, &raw_url);
                        let scope = match args.get(1).copied() {
                            Some(Value::Obj(opts)) => {
                                super::dom_host_state::prop_by_name(opts, "scope", &vm.heap)
                                    .map(|v| {
                                        crate::host::resolve_url_against(&base, &v.format(&vm.heap))
                                    })
                                    .unwrap_or_else(|| {
                                        resolved.rsplit_once('/').map_or_else(
                                            || "/".to_owned(),
                                            |(dir, _)| format!("{dir}/"),
                                        )
                                    })
                            }
                            _ => resolved
                                .rsplit_once('/')
                                .map_or_else(|| "/".to_owned(), |(dir, _)| format!("{dir}/")),
                        };
                        (resolved, scope)
                    }
                    #[cfg(not(feature = "native-vm"))]
                    {
                        (raw_url.clone(), "/".to_owned())
                    }
                };
                #[cfg(feature = "native-vm")]
                {
                    let mut st = self
                        .host_state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    st.sw_registrations.push(resolved_url.clone());
                    let promise = vm.new_pending_promise();
                    st.sw_pending_registrations.push(
                        super::dom_host_state::SwPendingRegistration {
                            promise,
                            url: resolved_url,
                            scope,
                        },
                    );
                    Value::Obj(promise)
                }
                #[cfg(not(feature = "native-vm"))]
                {
                    let _ = (resolved_url, scope);
                    Value::Undefined
                }
            }
            id @ 433..=444 => super::dom_browser_apis::handle_browser_api(
                id,
                this_val,
                args,
                &self.host_state,
                &self.doc,
                &mut vm.heap,
            ),
            451 => super::dom_shadow::attach_shadow(this_val, args, self.node_proto, &self.doc, vm),
            id @ (646..=661) => super::dom_frame_bridge::handle_frame_bridge_api(
                id,
                this_val,
                args,
                &self.host_state,
                &self.doc,
                vm,
            ),
            id @ (634..=638) => super::dom_intersection_poll::handle_io_api(
                id,
                this_val,
                args,
                &self.host_state,
                &self.doc,
                vm,
            ),
            672 => Value::from_f64(
                self.host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .now_ms as f64,
            ),
            id @ (700..=721) => {
                super::dom_webgpu::handle_webgpu_api(id, this_val, args, &self.host_state, vm)
            }
            id @ (680..=695) => super::dom_media_api::handle_media_api(
                id,
                this_val,
                args,
                &self.host_state,
                &self.doc,
                vm,
            ),
            id @ (614..=616) => super::dom_observers::handle_observer_method(
                id,
                this_val,
                args,
                &self.host_state,
                &self.doc,
                vm,
            ),
            id @ (960..=974 | 979..=984 | 987..=989 | 1071 | 1073 | 1074) => {
                super::dom_interface_api::handle_interface_api(
                    id,
                    this_val,
                    args,
                    &self.host_state,
                    &self.doc,
                    vm,
                )
            }
            id @ 975..=978 => super::dom_custom_elements::handle_custom_element_api(
                id,
                args,
                &self.host_state,
                &self.doc,
                vm,
            ),
            991 => super::dom_builtins::handle_builtin(id, args, vm),
            992 => super::dom_canvas_ops::get_image_data(this_val, args, &self.host_state, vm),
            340 if super::dom_host_state::node_from(this_val, &vm.heap).is_some_and(|node| {
                self.doc
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .shadow_host(node)
                    .is_some()
            }) =>
            {
                // WHATWG DOM §4.4.6: cloning a ShadowRoot is a NotSupportedError.
                super::dom_interfaces::throw_named(
                    vm,
                    "NotSupportedError",
                    "Shadow roots cannot be cloned",
                )
            }
            _ => super::dom_node_ops::call_dom(
                id,
                this_val,
                args,
                self.node_proto,
                &self.doc,
                &self.host_state,
                vm,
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

    fn gc_roots(&self, roots: &mut Vec<Value>) {
        let st = self
            .host_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        super::dom_host_state::listener_gc_roots(&st, roots);
    }

    fn run_timers(&mut self, vm: &mut Vm) {
        let (pending, rafs, limit) = {
            let mut st = self
                .host_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            (
                std::mem::take(&mut st.timers),
                std::mem::take(&mut st.raf_timers),
                st.timer_task_limit,
            )
        };
        let now = self
            .host_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .now_ms;
        // Fire at most `limit` due callbacks in this batch; the rest stay
        // pending for the embedder's next spin (their side effects must not
        // run past the task budget just because they were counted loosely).
        let mut fired = 0_usize;
        for (id, due, interval, func) in pending {
            if due <= now && fired < limit {
                fired += 1;
                self.host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .timer_callbacks_fired += 1;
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
        for (id, func) in rafs {
            if fired < limit {
                fired += 1;
                self.host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .timer_callbacks_fired += 1;
                // rAF timestamps come from the virtual clock: successive
                // batches (after the embedder advances time) must observe
                // increasing values or progress-based tweens never finish.
                vm.queue_callback(func, Value::Undefined, vec![Value::from_f64(now as f64)]);
            } else {
                let mut st = self
                    .host_state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                st.raf_timers.push((id, func));
            }
        }
    }
}
