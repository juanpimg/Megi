//! Boa-free Web-standard DOM runtime built on [`super::Vm`] and [`megi_core::Document`].
//!
//! Unlike the legacy callback-style `DomHost` in `host.rs`, `DomRuntime` installs real
//! ECMAScript property accessors (`textContent`, `innerHTML`, `outerHTML`, `id`,
//! `className`, `tagName`, `children`, `parentNode`, `firstChild`, `nextSibling`,
//! `document.body`, `document.head`, `document.title`) backed by `Value::Accessor`.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;

use super::dom_events::{UiDispatch, UiEventFields, dispatch_ui_event_from_state};
use super::dom_host_state::{ListenerTarget, NativeHostState, install_accessor};
use super::heap::Heap;
use super::value::{ObjId, Value};
use super::{Vm, VmError};

/// Gap APIs prelude parts (URL, streams, fetch, Intl subsets), shared
/// verbatim with the former Boa realm install path. The late part (fetch,
/// Headers, Response, ...) is concatenated inside a host-defined installer
/// function in the early part so the VM's lazy function-body parsing skips
/// it until a page first touches one of those globals; the after part
/// installs the lazy accessor globals and carries the remaining sections.
const GAP_PRELUDE_EARLY: &str = include_str!("preludes/prelude_early.js");
const GAP_PRELUDE_LATE: &str = include_str!("preludes/prelude_late.js");
const GAP_PRELUDE_AFTER: &str = include_str!("preludes/prelude_after.js");
const MEDIA_PRELUDE: &str = include_str!("preludes/media_prelude.js");
const MSE_PRELUDE: &str = include_str!("preludes/mse_prelude.js");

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
        super::dom_builtins::install_array_extras(&mut vm.heap, vm.global_obj);
        let node_proto = install_node_prototype(&mut vm.heap, vm.global_obj);
        let interfaces =
            super::dom_interfaces::install_interfaces(&mut vm.heap, vm.global_obj, node_proto);
        let url_str = url.into();
        let (web_apis, doc_obj) = super::dom_web_apis::install_web_apis(
            &mut vm.heap,
            vm.global_obj,
            node_proto,
            &url_str,
        );
        vm.heap.set_proto(doc_obj, interfaces.document);
        for (name, id) in [
            ("createProcessingInstruction", 985_u16),
            ("importNode", 986),
            ("createElementNS", 990),
        ] {
            let key = vm.heap.intern(name);
            vm.heap.set_prop(doc_obj, key, Value::NativeFunc(id));
        }
        let dom_parser_key = vm.heap.intern("DOMParser");
        vm.heap
            .set_prop(vm.global_obj, dom_parser_key, Value::NativeFunc(993));
        super::dom_custom_elements::install_custom_elements(
            &mut vm.heap,
            vm.global_obj,
            interfaces.custom_element_registry,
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
        // Document.prototype carries the document's callable surface so
        // wrappers obtained via getRootNode()/parentNode (whose prototype
        // is the Document interface proto) expose the same methods and
        // accessors as the `document` object itself.
        {
            let entries: Vec<(super::value::StrId, Value)> =
                vm.heap.object(doc_obj).map_or_else(Vec::new, |obj| {
                    let shape = vm.heap.shape(obj.shape);
                    shape
                        .props
                        .iter()
                        .filter_map(|(&key, &slot)| {
                            obj.slots
                                .get(slot as usize)
                                .copied()
                                .map(|value| (key, value))
                        })
                        .collect()
                });
            for (key, value) in entries {
                if matches!(
                    value,
                    Value::Func(_) | Value::NativeFunc(_) | Value::Accessor(_)
                ) {
                    vm.heap.set_prop(interfaces.document, key, value);
                }
            }
        }
        super::dom_media_api::install_media_hooks(&mut vm.heap, vm.global_obj);
        let host_state = Arc::new(Mutex::new(state));
        vm.dom_state = Some((Arc::clone(&host_state), Arc::clone(&doc)));
        vm = vm.with_host(Box::new(super::dom_vm_host::WebDomHost::new(
            Arc::clone(&doc),
            node_proto,
            Arc::clone(&host_state),
            web_apis,
        )));
        // Gap-API prelude (URL, fetch/Response, streams, Intl subsets):
        // pure-JS surface the Boa realm installed at startup, now evaluated
        // into every VM realm (guarded per file so one bad section cannot
        // starve the defines that follow it).
        {
            // Snapshot native globals: the prelude's define() calls replace
            // some interface constructors (Node, FocusEvent, ...) with JS
            // stubs that would break instanceof/prototype behaviour the
            // native dispatch relies on. New globals from the prelude
            // (URL, ReadableStream, Response, ...) are kept.
            let native_globals: Vec<(String, Value)> = {
                let mut saved = Vec::new();
                if let Some(global) = vm.heap.object(vm.global_obj) {
                    let shape = vm.heap.shape(global.shape);
                    for (&key, &slot) in &shape.props {
                        if let Some(value) = global.slots.get(slot as usize).copied() {
                            saved.push((vm.heap.get_str(key), value));
                        }
                    }
                }
                saved
            };
            // The early part ends inside the prelude IIFE and the after part
            // closes it; the late part is concatenated between them inside
            // the installer's function body (lazy-parsed, runs on first use).
            let wrapped = format!(
                "try {{\n{GAP_PRELUDE_EARLY}{GAP_PRELUDE_LATE}{GAP_PRELUDE_AFTER}\n}} catch (e) {{}}"
            );
            let _ = vm.eval(&wrapped);
            for (name, value) in native_globals {
                // The prelude fetch wrapper (Request/Response normalization,
                // streams, abort) wins over the native 401 for the global;
                // the native bridge stays available as __megi_fetch_native.
                if name == "fetch" {
                    continue;
                }
                let key = vm.heap.intern(&name);
                let unchanged = vm
                    .heap
                    .get_prop(vm.global_obj, key)
                    .is_some_and(|(current, _)| current == value);
                if !unchanged {
                    vm.heap.set_prop(vm.global_obj, key, value);
                }
            }
            // Stash the restored native AbortController for the lazy
            // gap-API installer: when the late prelude body eventually runs
            // on first access, its define() would otherwise replace the
            // native with the prelude class (the eager install restored the
            // native here instead).
            let abort_key = vm.heap.intern("AbortController");
            if let Some((value, _)) = vm.heap.get_prop(vm.global_obj, abort_key) {
                let hidden_key = vm.heap.intern("__megi_native_AbortController");
                vm.heap.set_prop(vm.global_obj, hidden_key, value);
            }
        }
        // The native FormData (multipart boundary shared with the fetch
        // bridge) wins over the prelude class: the bridge serializes it.
        let form_data_key = vm.heap.intern("FormData");
        vm.heap
            .set_prop(vm.global_obj, form_data_key, Value::NativeFunc(626));
        // Same stash for FormData, for the lazy installer's restore.
        let hidden_form_data_key = vm.heap.intern("__megi_native_FormData");
        vm.heap
            .set_prop(vm.global_obj, hidden_form_data_key, Value::NativeFunc(626));
        // The prelude fetch wrapper is the global `fetch` (see the snapshot
        // restore skip above): it normalizes Request/headers/bodies and
        // aborts, then delegates transport to the native bridge (664),
        // which validates headers and runs the provider synchronously.
        // The prelude base64 helpers throw via a DOMException global the VM
        // does not install; the native Latin-1 atob/btoa are correct here.
        for (name, mid) in [("atob", 350_u16), ("btoa", 351)] {
            let key = vm.heap.intern(name);
            vm.heap.set_prop(vm.global_obj, key, Value::NativeFunc(mid));
        }
        // Minimal DOMException for the media/MSE preludes' error paths
        // (the VM installs no native DOMException global).
        let _ = vm.eval(
            "try { if (typeof DOMException === 'undefined') { \
             globalThis.DOMException = function (message, name) { \
               this.message = message ? String(message) : ''; \
               this.name = name ? String(name) : 'Error'; }; } } catch (e) {}",
        );
        // Media element + MSE surfaces (media_prelude defines the element
        // prototypes over the __megi_media_* hooks; mse_prelude patches
        // duration/readyState/play for MediaSource-attached elements).
        for prelude in [MEDIA_PRELUDE, MSE_PRELUDE] {
            let wrapped = format!("try {{\n{prelude}\n}} catch (e) {{}}");
            let _ = vm.eval(&wrapped);
        }
        // Wire the native <video>/<audio> tag prototypes into the prelude
        // interface chains so wrappers satisfy instanceof checks and see
        // HTMLMediaElement methods (wrapper -> tag proto -> HTMLVideo-
        // Element.prototype -> HTMLMediaElement.prototype -> HTMLElement).
        for (tag, ctor_name) in [("video", "HTMLVideoElement"), ("audio", "HTMLAudioElement")] {
            let ctor_key = vm.heap.intern(ctor_name);
            let ctor_proto = match vm.heap.get_prop(vm.global_obj, ctor_key) {
                Some((Value::Func(fid), _)) => vm
                    .heap
                    .function(fid)
                    .and_then(|function| function.prototype),
                Some((Value::Obj(object), _)) => vm
                    .heap
                    .find_prop_name(object, "prototype")
                    .and_then(|value| match value {
                        Value::Obj(id) => Some(id),
                        _ => None,
                    }),
                _ => None,
            };
            if let (Some(proto), Some(tag_proto)) = (
                ctor_proto,
                super::dom_interfaces::tag_prototype(&mut vm.heap, node_proto, tag),
            ) {
                vm.heap.set_proto(tag_proto, proto);
            }
        }
        // Prelude installation parses above must not pollute the embedder-
        // visible script-cache accounting (parses/hits/len start at the
        // first user script).
        vm.stats.script_parses = 0;
        vm.stats.script_cache_hits = 0;
        vm.clear_script_cache();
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
        // Deferred (AbortSignal) fetches settle at this checkpoint too.
        if super::dom_fetch::drain_pending_fetches(&mut self.vm, &self.host_state) > 0 {
            self.vm.run_microtasks();
        }
        // Playing media clocks advance to the virtual now here.
        if super::dom_media_api::advance_and_queue(&mut self.vm, &self.doc, &self.host_state) > 0 {
            self.vm.run_microtasks();
        }
    }

    /// Runs queued microtasks without advancing macrotask timers.
    ///
    /// MutationObserver delivery is part of the microtask checkpoint
    /// (DOM §4.4.1): poll registrations after draining, queue their
    /// callbacks, and repeat until a full round produces no records
    /// (bounded so a self-triggering callback cannot spin forever).
    pub fn run_microtasks(&mut self) {
        for _ in 0..100 {
            self.vm.run_microtasks();
            let fetched = super::dom_fetch::drain_pending_fetches(&mut self.vm, &self.host_state);
            let observed =
                super::dom_observers::poll_and_queue(&mut self.vm, &self.doc, &self.host_state);
            let reacted =
                super::dom_upgrade::drain_reactions(&mut self.vm, &self.doc, &self.host_state);
            let intersected = super::dom_intersection_poll::poll_and_queue_intersection(
                &mut self.vm,
                &self.doc,
                &self.host_state,
            );
            let dialogued =
                super::dom_events::drain_dialog_events(&mut self.vm, &self.doc, &self.host_state);
            let media =
                super::dom_media_api::advance_and_queue(&mut self.vm, &self.doc, &self.host_state);
            if fetched == 0
                && observed == 0
                && reacted == 0
                && intersected == 0
                && dialogued == 0
                && media == 0
            {
                break;
            }
        }
    }

    /// Returns captured `console.log` lines (WTF-16 units).
    #[must_use]
    pub fn console_output(&self) -> &[Vec<u16>] {
        self.vm.console_output()
    }

    /// Drains captured `console.log` lines (WTF-16 units).
    pub fn drain_console(&mut self) -> Vec<Vec<u16>> {
        self.vm.drain_console()
    }

    /// Borrows the live document guard (ADR-002: Boa-free runtime).
    #[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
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

fn install_node_prototype(heap: &mut Heap, global_obj: ObjId) -> ObjId {
    let proto = heap.alloc_object(None);
    let proto_key = heap.intern("__MegiNodeProto");
    heap.set_prop(global_obj, proto_key, Value::Obj(proto));
    for (k, gid, sid) in [
        ("value", Some(471_u16), Some(472)),
        ("textContent", Some(312_u16), Some(313_u16)),
        ("isConnected", Some(633_u16), None),
        ("returnValue", Some(731_u16), None),
        ("contentDocument", Some(646_u16), None),
        ("contentWindow", Some(647_u16), None),
        ("innerHTML", Some(314), Some(315)),
        ("outerHTML", Some(316), None),
        ("id", Some(317), Some(318)),
        ("className", Some(319), Some(320)),
        ("classList", Some(446), None),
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
        ("removeEventListener", 334),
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
        ("assign", 458),
        ("show", 728),
        ("showModal", 729),
        ("close", 730),
        ("insertAdjacentHTML", 602),
        ("prepend", 603),
        ("append", 604),
        ("before", 605),
        ("after", 606),
    ] {
        let key = heap.intern(k);
        heap.set_prop(proto, key, Value::NativeFunc(id));
    }
    proto
}
