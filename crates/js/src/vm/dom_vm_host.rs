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
                let funcs = st
                    .listeners
                    .get(&(target, ty.clone()))
                    .cloned()
                    .unwrap_or_default();
                drop(st);
                for func in funcs {
                    vm.queue_callback(func, this_val, vec![event_val]);
                }
                // IDL handler attribute (el.onclick = fn) on the wrapper.
                if let Value::Obj(oid) = this_val
                    && let Some(Value::Func(handler)) =
                        super::dom_host_state::prop_by_name(oid, &format!("on{ty}"), &vm.heap)
                {
                    vm.queue_callback(handler, this_val, vec![event_val]);
                }
                Value::Bool(true)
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
            id @ (380..=400 | 421..=426) => super::dom_providers::handle_provider_api(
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
            id @ (401..=419 | 427..=430 | 540..=544 | 581..=601 | 621..=632 | 645 | 663..=669) => {
                super::dom_net_canvas::handle_net_canvas_api(
                    id,
                    this_val,
                    args,
                    &self.host_state,
                    &self.doc,
                    vm,
                )
            }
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
            439 => {
                // navigator.serviceWorker.register(): defer evaluation of
                // the worker script to the microtask checkpoint (the
                // drain runs the install event and settles this promise).
                let raw_url = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                let (resolved_url, scope) = {
                    #[cfg(any(feature = "js", feature = "native-vm"))]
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
                    #[cfg(not(any(feature = "js", feature = "native-vm")))]
                    {
                        (raw_url.clone(), "/".to_owned())
                    }
                };
                #[cfg(any(feature = "js", feature = "native-vm"))]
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
                #[cfg(not(any(feature = "js", feature = "native-vm")))]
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
            id @ (960..=974 | 979..=984 | 987..=989) => {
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

    fn gc_roots(&self, roots: &mut Vec<Value>) {
        let st = self
            .host_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        roots.push(Value::Obj(st.doc_obj));
        roots.push(Value::Obj(st.global_obj));
        roots.push(Value::Obj(st.node_proto));
        if let Some(proto) = st.class_list_proto {
            roots.push(Value::Obj(proto));
        }
        for funcs in st.listeners.values() {
            roots.extend(funcs.iter().map(|func| Value::Func(*func)));
        }
        for &(_, _, _, func) in &st.timers {
            roots.push(Value::Func(func));
        }
        for &(_, func) in &st.raf_timers {
            roots.push(Value::Func(func));
        }
        for (observer, func) in &st.mutation_callbacks {
            roots.push(Value::Obj(*observer));
            roots.push(Value::Func(*func));
        }
        #[cfg(any(feature = "js", feature = "native-vm"))]
        for observer in st.intersection_configs.keys() {
            roots.push(Value::Obj(*observer));
        }
        for &(_, promise) in &st.when_defined {
            roots.push(Value::Obj(promise));
        }
        for &(list, _) in &st.class_lists {
            roots.push(Value::Obj(list));
        }
        for reaction in &st.custom_reactions {
            roots.extend(reaction.args.iter().copied());
        }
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
