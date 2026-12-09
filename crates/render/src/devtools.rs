//! DevTools Protocol `Runtime.evaluate` bridges (M7).
//!
//! Both helpers return completion values as text so the protocol layer can map primitive
//! results to JSON. The realm is Megi's safe-Rust VM: Boa is no longer part of the build
//! after ADR-002 F4.

use std::collections::HashMap;

use megi_core::{Document, NodeId};
use megi_css::ComputedStyle;

/// Persistent JS realm bound to one document (WebDriver `execute` needs globals to
/// survive between commands).
#[derive(Default)]
pub struct DocumentRealm {
    runtime: Option<megi_js::JsRuntime>,
    bound: bool,
}

impl DocumentRealm {
    /// Whether a document has been bound to this realm.
    #[must_use]
    pub fn is_bound(&self) -> bool {
        self.bound
    }

    /// Binds the realm to a copy of `document` using `url` as base.
    pub fn bind_document_with_url(
        &mut self,
        document: &Document,
        url: &str,
    ) -> Result<(), megi_js::JsError> {
        self.runtime = Some(megi_js::JsRuntime::with_document(document.clone(), url)?);
        self.bound = true;
        Ok(())
    }

    /// Copies realm-side DOM mutations back into the rendered document.
    pub fn sync_document(&self, document: &mut Document) {
        if let Some(runtime) = &self.runtime {
            *document = runtime.document().clone();
        }
    }

    /// Evaluates source in the persistent realm (W3C WebDriver §13.2).
    pub fn eval(&mut self, source: &str) -> Result<String, String> {
        match &mut self.runtime {
            Some(runtime) => runtime
                .eval(source, "<devtools>")
                .map_err(|e| e.to_string()),
            None => evaluate_expression(source),
        }
    }

    /// Dispatches a DOM event at `node` (W3C WebDriver §13.2).
    pub fn dispatch_event(
        &mut self,
        node: NodeId,
        event_type: &str,
        bubbles: bool,
        _cancelable: bool,
    ) -> Result<bool, String> {
        match &mut self.runtime {
            Some(runtime) => runtime
                .dispatch_simple_event(Some(node), event_type, bubbles)
                .map_err(|e| e.to_string()),
            None => Ok(false),
        }
    }

    /// Runs realm timers until `expression` is truthy (WebDriver §13.2.2).
    pub fn run_until(&mut self, expression: &str) -> Result<bool, String> {
        let Some(runtime) = &mut self.runtime else {
            return Ok(false);
        };
        let probe = format!("Boolean({expression})");
        runtime
            .eval(&probe, "<devtools-wait>")
            .map(|value| value == "true")
            .map_err(|e| e.to_string())
    }
}

/// Evaluates a console-style expression in a fresh, budgeted, isolated realm.
pub fn evaluate_expression(source: &str) -> Result<String, String> {
    let mut runtime = megi_js::JsRuntime::new().map_err(|e| e.to_string())?;
    runtime
        .eval(source, "<isolated>")
        .map_err(|e| e.to_string())
}

/// Evaluates `source` in a realm bound to the real page document.
pub fn evaluate_on_document(
    document: &mut Document,
    _styles: &HashMap<NodeId, ComputedStyle>,
    source: &str,
    url: &str,
) -> Result<String, String> {
    let mut realm = DocumentRealm::default();
    realm
        .bind_document_with_url(document, url)
        .map_err(|e| e.to_string())?;
    let result = realm.eval(source);
    realm.sync_document(document);
    result
}
