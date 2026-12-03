//! Native-engine runtime host for DOM writes.
//!
//! The engine's `Host` callbacks are `Send + Sync`, so all mutable state lives
//! behind a mutex. `JsRuntime` copies the document/budgets in before a native
//! evaluation and applies the result back to the realm host afterwards.

use std::sync::{Arc, Mutex};

use megi_core::Document;
use megi_js_native::{Host, Value};

const DOCUMENT_WRITE: u32 = 300;
const DOCUMENT_WRITELN: u32 = 301;
const INNER_HTML_SET: u32 = 302;
const INNER_HTML_GET: u32 = 303;
const OBSERVER_REGISTER: u32 = 400;

#[derive(Default)]
pub(crate) struct NativeRuntimeState {
    pub document: Option<Document>,
    pub body_object: Option<u32>,
    pub write_bytes: usize,
    pub max_write_bytes: usize,
    pub max_write_nodes: usize,
    pub write_warned: bool,
    pub warnings: Vec<String>,
    /// Observer registrations created through the native engine realm.
    pub native_observers: usize,
}

pub(crate) struct RuntimeNativeHost {
    state: Arc<Mutex<NativeRuntimeState>>,
}

impl RuntimeNativeHost {
    pub(crate) fn new(state: Arc<Mutex<NativeRuntimeState>>) -> Self {
        Self { state }
    }
}

fn violation_message(violations: &megi_html::LimitViolations) -> String {
    format!(
        "document.write: {} parse limit violation(s) ({} node(s), {} depth, {} text bytes)",
        violations.total(),
        violations.nodes_exceeded,
        violations.depth_exceeded,
        violations.text_bytes_dropped,
    )
}

impl Host for RuntimeNativeHost {
    fn call(&self, id: u32, _this: &Value, args: &[Value]) -> Option<Value> {
        let mut state = self.state.lock().ok()?;
        state.document.as_ref()?;
        let max_write_bytes = state.max_write_bytes;
        let max_write_nodes = state.max_write_nodes;
        let mut text = String::new();
        if id == OBSERVER_REGISTER {
            state.native_observers += 1;
            return Some(Value::Number(state.native_observers as f64));
        }
        match id {
            DOCUMENT_WRITE | DOCUMENT_WRITELN => {
                for arg in args {
                    text.push_str(&arg.to_js_string());
                }
                if id == DOCUMENT_WRITELN {
                    text.push('\n');
                }
            }
            INNER_HTML_GET => {
                let document = state.document.as_ref()?;
                let node = document.body()?;
                return Some(Value::String(document.text_content(node)));
            }
            INNER_HTML_SET => {
                text = args.get(1)?.to_js_string();
            }
            _ => return None,
        }
        let total = state.write_bytes.saturating_add(text.len());
        if total > max_write_bytes || state.document.as_ref()?.len() >= max_write_nodes {
            if !state.write_warned {
                state.write_warned = true;
                let operation = if id == INNER_HTML_SET {
                    "innerHTML assignment"
                } else {
                    "document.write"
                };
                state.warnings.push(format!(
                    "{operation} ignored: cumulative write budget of {max_write_bytes} bytes or {max_write_nodes} nodes exceeded"
                ));
            }
            return Some(Value::Undefined);
        }
        state.write_bytes = total;
        let options = megi_html::ParseOptions {
            max_nodes: max_write_nodes,
            ..megi_html::ParseOptions::default()
        };
        let result = if id == INNER_HTML_SET {
            let document = state.document.as_mut()?;
            let node = document.body()?;
            megi_html::set_inner_html_with_options(document, node, &text, &options)
        } else {
            let document = state.document.as_mut()?;
            Ok(megi_html::document_write_with_options(
                document, &text, false, &options,
            ))
        };
        if let Ok(violations) = result
            && !violations.is_empty()
        {
            state.warnings.push(violation_message(&violations));
        }
        Some(Value::Undefined)
    }
}
