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
            Some(runtime) => {
                // WebDriver commands are separate macrotasks: flush timers
                // scheduled by earlier commands before evaluating (§13.2).
                runtime
                    .advance(std::time::Duration::from_millis(16))
                    .map_err(|e| e.to_string())?;
                runtime
                    .eval(source, "<devtools>")
                    .map_err(|e| e.to_string())
            }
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
            Some(runtime) => {
                // HTML §8.1.3.9: event handler content attributes run before
                // registered listeners for the same event.
                let inline = {
                    let document = runtime.document();
                    document
                        .try_node(node)
                        .and_then(|n| n.as_element())
                        .and_then(|element| {
                            element
                                .get_attribute(&format!("on{event_type}"))
                                .map(str::to_owned)
                        })
                };
                if let Some(source) = inline {
                    runtime
                        .eval(&source, "<inline-handler>")
                        .map_err(|e| e.to_string())?;
                }
                runtime
                    .dispatch_simple_event(Some(node), event_type, bubbles)
                    .map_err(|e| e.to_string())
            }
            None => Ok(false),
        }
    }

    /// Runs realm timers until `expression` is truthy (WebDriver §13.2.2).
    pub fn run_until(&mut self, expression: &str) -> Result<bool, String> {
        let Some(runtime) = &mut self.runtime else {
            return Ok(false);
        };
        let probe = format!("Boolean({expression})");
        for _ in 0..1_000 {
            let done = runtime
                .eval(&probe, "<devtools-wait>")
                .map_err(|e| e.to_string())?;
            if done == "true" {
                return Ok(true);
            }
            // Advance the virtual clock by one frame so timers scheduled by
            // the script can fire before the next probe (WebDriver §13.2.2).
            runtime
                .advance(std::time::Duration::from_millis(16))
                .map_err(|e| e.to_string())?;
        }
        Ok(false)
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
