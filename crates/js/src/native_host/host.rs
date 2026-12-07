//! Native host callbacks backing the [`super::DocumentRealm`] DOM bridge.

use std::sync::{Arc, Mutex};

use megi_core::{Document, Namespace};
use megi_js_native::{Host, Value};

use super::{
    BODY, CLEAR_TIMER, GET_BY_ID, NEXT_TIMER, PARENT_NODE, QUERY_SELECTOR, RealmState,
    SCHEDULE_TIMER, TITLE_GET, TITLE_SET, dom,
};

/// Embedder callbacks for one bound [`super::DocumentRealm`].
pub(crate) struct DomHost {
    pub(super) state: Arc<Mutex<RealmState>>,
}

fn js_string(value: &Value) -> String {
    value.to_js_string()
}

/// WHATWG DOM §4.4: `document.title` reads the first `<title>` element's text.
fn document_title(document: &Document) -> String {
    document
        .get_elements_by_tag_name("title")
        .first()
        .map_or_else(String::new, |title| document.text_content(*title))
}

/// WHATWG HTML §2.6.2: `document.title` writes the first `<title>`, creating one
/// under `<head>` when the document has none.
fn set_document_title(document: &mut Document, text: &str) {
    if let Some(title) = document.get_elements_by_tag_name("title").first().copied() {
        let _ = document.set_text_content(title, text);
    } else if let Some(head) = document.head() {
        let title = document.create_element(Namespace::Html, "title", Vec::new());
        let _ = document.append_child(head, title);
        let _ = document.set_text_content(title, text);
    }
}

impl Host for DomHost {
    fn call(&self, id: u32, this: &Value, args: &[Value]) -> Option<Value> {
        let mut state = self.state.lock().ok()?;
        let arg = |index: usize| args.get(index);
        match id {
            GET_BY_ID => {
                let needle = js_string(arg(0)?);
                let node = state.document.get_element_by_id(&needle)?;
                state.object_of(node).map(Value::Object)
            }
            BODY => {
                let node = state.document.body()?;
                state.object_of(node).map(Value::Object)
            }
            QUERY_SELECTOR => {
                let needle = js_string(arg(0)?);
                let node = megi_css::query::query_selector(&state.document, &needle)?;
                state.object_of(node).map(Value::Object)
            }
            PARENT_NODE => {
                let Value::Object(handle) = this else {
                    return Some(Value::Null);
                };
                let node = state
                    .object_index(*handle)
                    .map(|index| state.wrappers[index])?;
                let parent = state.document.try_node(node)?.parent?;
                if parent == state.document.root() {
                    return Some(Value::Object(state.document_object));
                }
                state.wrap_node(parent).map(Value::Object)
            }
            TITLE_GET => Some(Value::String(document_title(&state.document))),
            TITLE_SET => {
                // Setters receive `(property_name, assigned_value)`.
                let text = js_string(arg(1)?);
                set_document_title(&mut state.document, &text);
                Some(Value::Undefined)
            }
            SCHEDULE_TIMER => {
                let callback = arg(0)?.clone();
                if !matches!(
                    callback,
                    Value::Function(..) | Value::Native(_) | Value::Bound(..)
                ) {
                    // WHATWG HTML §8.1.7.3: a non-callable handler never fires; keep the
                    // numeric id contract without storing anything.
                    return Some(Value::Number(0.0));
                }
                let raw = arg(1).map(|value| value.to_number()).unwrap_or(0.0);
                let delay = if raw.is_finite() {
                    raw.max(0.0) as u64
                } else {
                    0
                };
                let repeat = matches!(arg(2), Some(Value::Bool(true)));
                let timer = state.timers.schedule(callback, delay, repeat);
                Some(Value::Number(timer as f64))
            }
            CLEAR_TIMER => {
                let id = arg(0).map(|value| value.to_number()).unwrap_or(0.0);
                if id.is_finite() && id > 0.0 {
                    state.timers.clear(id as u64);
                }
                Some(Value::Undefined)
            }
            NEXT_TIMER => Some(state.timers.next().unwrap_or(Value::Undefined)),
            _ => dom::call(&mut state, id, this, args),
        }
    }
}
