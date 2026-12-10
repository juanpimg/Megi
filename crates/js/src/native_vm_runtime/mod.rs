//! Drop-in `boa_engine`-free [`JsRuntime`] implementation enabled by
//! `--no-default-features --features native-vm`.

mod frames;
mod module_scan;
pub mod modules;
mod providers;
mod service_worker;
pub mod types;
mod workers;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use megi_core::{Document, NodeId};

use crate::ModuleOutcome;
use crate::ScriptSourceCache;
use crate::error::JsError;
use crate::host::ConsoleEntry;
use crate::import_map::ImportMap;
use crate::providers::{FrameLoader, ModuleLoader, ModuleResolver, WorkerLoader};
use crate::vm::{DomRuntime, ListenerTarget, NativeHostState, UiEventFields, VmError};

pub use types::*;

/// Boa-free JavaScript runtime backed directly by Megi's safe-Rust VM.
pub struct JsRuntime {
    inner: DomRuntime,
    budget: Budget,
    source_cache: Arc<ScriptSourceCache>,
    import_map: Option<ImportMap>,
    module_resolver: Option<ModuleResolver>,
    module_loader: Option<ModuleLoader>,
    sw_caches: service_worker::SwCaches,
    virtual_now_ms: u64,
    last_error: Option<String>,
    last_event_error: Option<String>,
    media_metadata: HashMap<NodeId, MediaMetadata>,
    mse_media: MseMediaStore,
    media_decode: Option<MediaDecodeProvider>,
    frame_loader: Option<FrameLoader>,
    worker_loader: Option<WorkerLoader>,
    workers: HashMap<u32, workers::WorkerInstance>,
    sandbox_flags: crate::host::SandboxFlags,
    opaque_origin: bool,
    frame_depth: usize,
}

impl JsRuntime {
    /// Creates a runtime over an empty document (`about:blank`).
    pub fn new() -> Result<Self, JsError> {
        // WHATWG HTML §13.2.4: like the Boa runtime, `about:blank` has the
        // html/head/body shell so `document.body` is never null.
        let mut document = Document::new();
        let html = document.create_element(megi_core::Namespace::Html, "html", Vec::new());
        let head = document.create_element(megi_core::Namespace::Html, "head", Vec::new());
        let body = document.create_element(megi_core::Namespace::Html, "body", Vec::new());
        document.append_child(document.root(), html);
        document.append_child(html, head);
        document.append_child(html, body);
        Self::with_document(document, "about:blank".to_owned())
    }

    /// Creates a runtime bound to an existing `Document` and base URL.
    pub fn with_document(doc: Document, url: impl Into<String>) -> Result<Self, JsError> {
        Self::with_document_and_source_cache(doc, url, Arc::new(ScriptSourceCache::new()))
    }

    /// Creates a runtime with an empty document and shared script source cache.
    pub fn with_script_source_cache(source_cache: Arc<ScriptSourceCache>) -> Result<Self, JsError> {
        Self::with_document_and_source_cache(Document::new(), "about:blank", source_cache)
    }

    /// Creates a runtime bound to `doc`, `url`, and a shared script source cache.
    pub fn with_document_and_source_cache(
        doc: Document,
        url: impl Into<String>,
        source_cache: Arc<ScriptSourceCache>,
    ) -> Result<Self, JsError> {
        Ok(Self {
            inner: DomRuntime::new(doc, url),
            budget: Budget::default(),
            source_cache,
            import_map: None,
            module_resolver: None,
            module_loader: None,
            virtual_now_ms: 0,
            last_error: None,
            last_event_error: None,
            media_metadata: HashMap::new(),
            mse_media: MseMediaStore::default(),
            media_decode: None,
            frame_loader: None,
            worker_loader: None,
            sw_caches: service_worker::new_sw_caches(),
            workers: HashMap::new(),
            sandbox_flags: crate::host::SandboxFlags::default(),
            opaque_origin: false,
            frame_depth: 0,
        })
    }

    #[must_use]
    pub fn script_source_cache(&self) -> Arc<ScriptSourceCache> {
        Arc::clone(&self.source_cache)
    }

    pub fn clear_script_cache(&mut self) {
        self.source_cache.clear();
    }

    /// ADR-002 cutover: this runtime is always the native engine; the Boa-only
    /// selectors are no-ops kept so embedders compile unchanged.
    pub fn set_native_engine(&mut self, _enabled: bool) {}
    pub fn set_allow_native_engine(&mut self, _allow: bool) {}

    #[must_use]
    pub fn native_engine(&self) -> bool {
        true
    }

    #[must_use]
    pub fn native_evaluations(&self) -> u64 {
        0
    }

    #[must_use]
    pub fn native_fallbacks(&self) -> u64 {
        0
    }

    #[must_use]
    pub fn script_parses(&self) -> u64 {
        0
    }

    #[must_use]
    pub fn script_cache_hits(&self) -> u64 {
        0
    }

    /// Borrows the live DOM document shared with the VM.
    pub fn document(&self) -> std::sync::MutexGuard<'_, Document> {
        self.inner.document_guard()
    }

    /// Mutably borrows the live DOM document shared with the VM.
    pub fn document_mut(&mut self) -> std::sync::MutexGuard<'_, Document> {
        self.inner.document_guard()
    }

    fn host_lock(&self) -> Arc<Mutex<NativeHostState>> {
        self.inner.host_state()
    }

    /// Applies the configured budget to the VM and starts a fresh step quota.
    ///
    /// The step counter is per top-level task (one script eval, one timer
    /// batch): a timer callback must never inherit the tiny loop grant left
    /// over from the inline script that scheduled it (#1215).
    fn sync_budget(&mut self) {
        self.inner.vm.budget.max_steps = self.budget.loop_iterations.saturating_mul(16);
        self.inner.vm.budget.max_call_depth = self.budget.recursion_limit.max(64);
        self.inner.vm.stats.steps = 0;
    }

    /// Evaluates a classic script against the persistent realm and DOM document.
    pub fn eval(&mut self, script: &str, _source_name: &str) -> Result<String, JsError> {
        self.sync_budget();
        match self.inner.eval(script) {
            Ok(out) => Ok(out),
            Err(err) => {
                let mapped = if matches!(err, crate::vm::VmError::Thrown(_)) {
                    JsError::Runtime(self.inner.describe_error(&err))
                } else {
                    map_vm_error(err)
                };
                self.last_error = Some(mapped.to_string());
                Err(mapped)
            }
        }
    }

    /// Evaluates `script` against a borrowed `Document` using `budget`.
    pub fn eval_on_document(
        document: &mut Document,
        script: &str,
        source_name: &str,
        budget: &Budget,
    ) -> Result<(), JsError> {
        let owned = std::mem::replace(document, Document::new());
        let mut rt = Self::with_document(owned, "about:blank")?;
        rt.set_budget(*budget);
        let res = rt.eval(script, source_name).map(|_| ());
        *document = rt.take_document();
        res
    }

    /// Evaluates an ES module graph in topological order.
    pub fn eval_module(
        &mut self,
        source: &str,
        source_name: &str,
        base_url: &str,
        budget: &Budget,
    ) -> Result<ModuleOutcome, JsError> {
        self.set_budget(*budget);
        self.inner.vm.budget.max_steps = self.budget.loop_iterations.saturating_mul(16);
        // Synchronous evaluator: cycles are rejected by design (snapshot
        // bindings), top-level await belongs to the async entry points.
        let (outcome, _) = modules::eval_module_graph(
            &mut self.inner,
            source,
            source_name,
            base_url,
            self.import_map.as_ref(),
            self.module_resolver.as_ref(),
            self.module_loader.as_ref(),
            false,
            false,
            ModuleAsyncBudget::default(),
        )?;
        Ok(outcome)
    }

    pub fn eval_module_async(
        &mut self,
        source: &str,
        source_name: &str,
        base_url: &str,
        budget: &Budget,
    ) -> Result<ModuleOutcome, JsError> {
        self.set_budget(*budget);
        self.inner.vm.budget.max_steps = self.budget.loop_iterations.saturating_mul(16);
        let (outcome, _) = modules::eval_module_graph(
            &mut self.inner,
            source,
            source_name,
            base_url,
            self.import_map.as_ref(),
            self.module_resolver.as_ref(),
            self.module_loader.as_ref(),
            true,
            true,
            ModuleAsyncBudget::default(),
        )?;
        Ok(outcome)
    }

    pub fn eval_module_async_with_budget(
        &mut self,
        source: &str,
        source_name: &str,
        base_url: &str,
        budget: &Budget,
        timer_budget: ModuleAsyncBudget,
    ) -> Result<ModuleAsyncOutcome, JsError> {
        self.set_budget(*budget);
        self.inner.vm.budget.max_steps = self.budget.loop_iterations.saturating_mul(16);
        let (outcome, timer_tasks) = modules::eval_module_graph(
            &mut self.inner,
            source,
            source_name,
            base_url,
            self.import_map.as_ref(),
            self.module_resolver.as_ref(),
            self.module_loader.as_ref(),
            true,
            true,
            timer_budget,
        )?;
        Ok(ModuleAsyncOutcome {
            outcome,
            timer_tasks,
            virtual_time_ms: 0,
            limited: false,
        })
    }

    pub fn install_document(&mut self, document: Document) -> Document {
        self.inner.replace_document(document)
    }

    pub fn take_document(&mut self) -> Document {
        self.inner.replace_document(Document::new())
    }

    pub fn dispatch_simple_event(
        &mut self,
        node: Option<NodeId>,
        event_type: &str,
        bubbles: bool,
    ) -> Result<bool, JsError> {
        let target = node.map_or(ListenerTarget::Window, ListenerTarget::Node);
        self.inner
            .dispatch_event_from_host(target, event_type, bubbles)
            .map_err(|e| {
                let mapped = map_vm_error(e);
                self.last_event_error = Some(mapped.to_string());
                mapped
            })
    }

    pub fn dispatch_event(
        &mut self,
        target: JsEventTarget,
        event_type: &str,
        bubbles: bool,
    ) -> Result<bool, JsError> {
        let lt = match target {
            JsEventTarget::Window => ListenerTarget::Window,
            JsEventTarget::Document => ListenerTarget::Document,
            JsEventTarget::Node(n) => ListenerTarget::Node(n),
        };
        self.inner
            .dispatch_event_from_host(lt, event_type, bubbles)
            .map_err(|e| {
                let mapped = map_vm_error(e);
                self.last_event_error = Some(mapped.to_string());
                mapped
            })
    }

    pub fn dispatch_ui_event(
        &mut self,
        target: JsEventTarget,
        event_type: &str,
        bubbles: bool,
        cancelable: bool,
        kind: &JsUiEventKind,
    ) -> Result<bool, JsError> {
        let lt = match target {
            JsEventTarget::Window => ListenerTarget::Window,
            JsEventTarget::Document => ListenerTarget::Document,
            JsEventTarget::Node(n) => ListenerTarget::Node(n),
        };
        let fields = map_ui_event_kind(kind);
        self.inner
            .dispatch_ui_event_from_host(lt, event_type, bubbles, cancelable, &fields)
            .map_err(|e| {
                let mapped = map_vm_error(e);
                self.last_event_error = Some(mapped.to_string());
                mapped
            })
    }

    #[must_use]
    pub fn has_any_event_listener(&self, event_types: &[&str]) -> bool {
        let h = self.host_lock();
        let st = h.lock().unwrap_or_else(PoisonError::into_inner);
        st.listeners
            .iter()
            .any(|((_, ty), funcs)| !funcs.is_empty() && event_types.contains(&ty.as_str()))
    }

    pub fn run_microtasks(&mut self) -> Result<(), JsError> {
        self.sync_budget();
        for _ in 0..100 {
            self.inner.run_microtasks();
            // Dynamic imports settle at the microtask checkpoint: jobs
            // queued by reactions above produce more microtasks to drain.
            let drained = modules::drain_dynamic_imports(
                &mut self.inner,
                self.import_map.as_ref(),
                self.module_resolver.as_ref(),
                self.module_loader.as_ref(),
            );
            let sw_drained = service_worker::drain_registrations(
                &mut self.inner,
                self.worker_loader.as_ref(),
                &self.sw_caches,
            );
            if drained == 0 && sw_drained == 0 {
                break;
            }
        }
        self.inner.drain_ws_errors().map_err(map_vm_error)?;
        Ok(())
    }

    pub fn run_timers(&mut self) {
        self.sync_budget();
        self.inner.run_timers();
    }

    pub fn run_tasks(&mut self, max_steps: usize) -> Result<usize, JsError> {
        self.sync_budget();
        let fired_before = self
            .host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .timer_callbacks_fired;
        {
            let host = self.host_lock();
            let mut st = host.lock().unwrap_or_else(PoisonError::into_inner);
            st.timer_task_limit = max_steps;
        }
        self.inner.run_timers();
        {
            let host = self.host_lock();
            let mut st = host.lock().unwrap_or_else(PoisonError::into_inner);
            st.timer_task_limit = usize::MAX;
        }
        let fired = self
            .host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .timer_callbacks_fired
            .saturating_sub(fired_before);
        self.inner.drain_ws_errors().map_err(map_vm_error)?;
        if let Some(message) = self.inner.vm.take_last_error_message() {
            self.inner
                .dispatch_uncaught_error(&message)
                .map_err(map_vm_error)?;
            return Err(JsError::Runtime(message));
        }
        // Dedicated workers live in their own VMs; pump their messages too
        // (WHATWG HTML §10.2.2). Worker deliveries are not timer callbacks
        // and must not consume the caller's timer-task budget (#1221), so
        // only the fired timer/rAF count is reported.
        let _ = self.run_worker_tasks(max_steps)?;
        Ok(fired)
    }

    pub fn advance(&mut self, delta: Duration) -> Result<u64, JsError> {
        self.virtual_now_ms = self.virtual_now_ms.saturating_add(delta.as_millis() as u64);
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .now_ms = self.virtual_now_ms;
        self.sync_budget();
        self.inner.run_timers();
        Ok(self.virtual_now_ms)
    }

    pub fn run_until(&mut self, deadline_ms: u64) -> Result<usize, JsError> {
        self.run_until_with_budget(deadline_ms, 10_000)
    }

    pub fn run_until_with_budget(
        &mut self,
        deadline_ms: u64,
        max_timers: usize,
    ) -> Result<usize, JsError> {
        self.virtual_now_ms = self.virtual_now_ms.max(deadline_ms);
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .now_ms = self.virtual_now_ms;
        self.run_tasks(max_timers)
    }

    #[must_use]
    pub fn pending_timers(&self) -> usize {
        let guard = self.host_lock();
        let state = guard.lock().unwrap_or_else(PoisonError::into_inner);
        state.timers.len() + state.raf_timers.len()
    }

    #[must_use]
    pub fn pending_animation_frames(&self) -> usize {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .raf_timers
            .len()
    }

    #[must_use]
    pub fn next_timer_due_ms(&self) -> Option<u64> {
        let guard = self.host_lock();
        let state = guard.lock().unwrap_or_else(PoisonError::into_inner);
        state
            .timers
            .iter()
            .map(|(_, due, _, _)| *due)
            .chain(
                state
                    .raf_timers
                    .iter()
                    .map(|_| self.virtual_now_ms.saturating_add(16)),
            )
            .min()
    }

    #[must_use]
    pub fn now_ms(&self) -> u64 {
        self.virtual_now_ms
    }

    #[must_use]
    pub fn console_output(&self) -> &[String] {
        self.inner.console_output()
    }

    pub fn take_console(&mut self) -> Vec<ConsoleEntry> {
        self.inner
            .drain_console()
            .into_iter()
            .map(|message| {
                let (level, message) = if let Some(text) = message.strip_prefix("[warn] ") {
                    ("warn", text.to_owned())
                } else if let Some(text) = message.strip_prefix("[error] ") {
                    ("error", text.to_owned())
                } else {
                    ("log", message)
                };
                ConsoleEntry {
                    level: level.to_owned(),
                    message,
                }
            })
            .collect()
    }
}

fn map_ui_event_kind(kind: &JsUiEventKind) -> UiEventFields {
    match kind {
        JsUiEventKind::Simple => UiEventFields::Simple,
        JsUiEventKind::Keyboard {
            key,
            code,
            ctrl_key,
            shift_key,
            alt_key,
            meta_key,
            repeat,
        } => UiEventFields::Keyboard {
            key: key.clone(),
            code: code.clone(),
            ctrl_key: *ctrl_key,
            shift_key: *shift_key,
            alt_key: *alt_key,
            meta_key: *meta_key,
            repeat: *repeat,
        },
        JsUiEventKind::Input { data, input_type } => UiEventFields::Input {
            data: data.clone(),
            input_type: input_type.clone(),
        },
        JsUiEventKind::Focus => UiEventFields::Focus,
        JsUiEventKind::Composition { data } => UiEventFields::Composition { data: data.clone() },
        JsUiEventKind::Animation {
            animation_name,
            elapsed_time,
            pseudo_element,
        } => UiEventFields::Animation {
            animation_name: animation_name.clone(),
            elapsed_time: *elapsed_time,
            pseudo_element: pseudo_element.clone(),
        },
        JsUiEventKind::Transition {
            property_name,
            elapsed_time,
            pseudo_element,
        } => UiEventFields::Transition {
            property_name: property_name.clone(),
            elapsed_time: *elapsed_time,
            pseudo_element: pseudo_element.clone(),
        },
    }
}

fn map_vm_error(err: VmError) -> JsError {
    match err {
        VmError::Syntax { message, .. } => JsError::Syntax(message),
        VmError::BudgetExceeded(msg) => JsError::Budget(msg.to_owned()),
        VmError::Reference(msg) | VmError::Type(msg) => JsError::Runtime(msg),
        VmError::Thrown(value) => JsError::Runtime(format!("{value:?}")),
    }
}
