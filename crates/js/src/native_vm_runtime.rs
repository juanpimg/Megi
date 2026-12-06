//! Drop-in `boa_engine`-free [`JsRuntime`] implementation enabled by
//! `--no-default-features --features native-vm`.

use megi_core::Document;

use crate::error::JsError;
use crate::vm::{DomRuntime, VmError};

/// Boa-free JavaScript runtime backed directly by Megi's safe-Rust VM.
pub struct JsRuntime {
    inner: DomRuntime,
}

impl JsRuntime {
    /// Creates a runtime over an empty document (`about:blank`).
    pub fn new() -> Result<Self, JsError> {
        Ok(Self {
            inner: DomRuntime::new(Document::new(), "about:blank"),
        })
    }

    /// Creates a runtime bound to an existing `megi_core::Document` and base URL.
    pub fn with_document(doc: Document, url: impl Into<String>) -> Result<Self, JsError> {
        Ok(Self {
            inner: DomRuntime::new(doc, url),
        })
    }

    /// Evaluates a script against the persistent realm and DOM document.
    pub fn eval(&mut self, script: &str, _source_name: &str) -> Result<String, JsError> {
        self.inner.eval(script).map_err(map_vm_error)
    }

    /// One-shot DOM evaluation helper mirroring the `boa_engine` API.
    pub fn eval_on_document(
        doc: &mut Document,
        script: &str,
        url: &str,
    ) -> Result<String, JsError> {
        let owned = std::mem::replace(doc, Document::new());
        let mut rt = Self::with_document(owned, url)?;
        let res = rt.eval(script, url);
        *doc = rt.take_document();
        res
    }

    /// Drains queued `setTimeout` callbacks and `Promise` microtasks.
    pub fn run_timers(&mut self) {
        self.inner.run_timers();
    }

    /// Returns captured `console.log`/`warn`/`error` output.
    #[must_use]
    pub fn console_output(&self) -> &[String] {
        self.inner.console_output()
    }

    /// Extracts the mutated [`Document`].
    #[must_use]
    pub fn take_document(self) -> Document {
        self.inner.into_document()
    }

    /// Evaluates a synchronous module stub (unsupported without full module graph).
    pub fn eval_module(
        &mut self,
        source: &str,
        source_name: &str,
        _base_url: &str,
        _budget: &crate::runtime::Budget,
    ) -> Result<crate::ModuleOutcome, JsError> {
        let _ = self.eval(source, source_name)?;
        Ok(crate::ModuleOutcome {
            url: source_name.to_owned(),
            exports: Vec::new(),
        })
    }

    /// Host compatibility hook.
    pub fn set_module_resolver(&mut self, _resolver: crate::host::ModuleResolver) {}
    /// Host compatibility hook.
    pub fn set_module_loader(&mut self, _loader: crate::host::ModuleLoader) {}
    /// Host compatibility hook.
    pub fn set_allow_eval(&self, _allow: bool) {}
    /// Host compatibility hook.
    pub fn set_import_map_json(&mut self, _source: &str) -> Result<(), JsError> {
        Ok(())
    }

    /// Async module compatibility stub.
    pub fn eval_module_async(
        &mut self,
        source: &str,
        source_name: &str,
        base_url: &str,
        budget: &crate::runtime::Budget,
    ) -> Result<crate::ModuleOutcome, JsError> {
        self.eval_module(source, source_name, base_url, budget)
    }
}

fn map_vm_error(err: VmError) -> JsError {
    match err {
        VmError::Syntax { message, offset } => JsError::Syntax(format!("{message}@{offset}")),
        VmError::BudgetExceeded(kind) => JsError::Budget(kind.to_owned()),
        VmError::Reference(m) | VmError::Type(m) | VmError::Thrown(m) => JsError::Runtime(m),
    }
}
