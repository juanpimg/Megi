//! Native-engine DOM host: a small, owned bridge from `megi-js-native` to the
//! document arena. It avoids `Rc`/`RefCell` and lives entirely behind the
//! `native-js` feature.

use crate::JsError;
use crate::native::map_error;
use megi_core::{Document, NodeId};
use megi_js_native::{Budget, Host, Interpreter, Value};

const GET_BY_ID: u32 = 100;
const BODY: u32 = 101;
const QUERY_SELECTOR: u32 = 102;

struct DomHost {
    document: Document,
    wrappers: Vec<NodeId>,
    object_ids: Vec<u32>,
}

impl Host for DomHost {
    fn call(&self, id: u32, _this: &Value, args: &[Value]) -> Option<Value> {
        match id {
            GET_BY_ID => {
                let needle = args.first()?.to_js_string();
                let node = self.document.get_element_by_id(&needle)?;
                let index = self
                    .wrappers
                    .iter()
                    .position(|candidate| *candidate == node)?;
                Some(Value::Object(self.object_ids[index]))
            }
            BODY => {
                let node = self.document.body()?;
                let index = self
                    .wrappers
                    .iter()
                    .position(|candidate| *candidate == node)?;
                Some(Value::Object(self.object_ids[index]))
            }
            QUERY_SELECTOR => {
                let needle = args.first()?.to_js_string();
                let node = megi_css::query::query_selector(&self.document, &needle)?;
                let index = self
                    .wrappers
                    .iter()
                    .position(|candidate| *candidate == node)?;
                Some(Value::Object(self.object_ids[index]))
            }
            _ => None,
        }
    }
}

/// A persistent JS realm bound to one page document.
///
/// [`evaluate_on_document_native`] builds a fresh realm per call, so globals set by an
/// earlier script (`window.__testharness`, counters, ...) disappear. `DocumentRealm`
/// keeps the [`Interpreter`] alive: scripts evaluated through [`Self::eval`] share the
/// globals declared by earlier ones until the realm is dropped or rebound.
pub struct DocumentRealm {
    interpreter: Interpreter,
    budget: Budget,
    bound: bool,
}

impl Default for DocumentRealm {
    fn default() -> Self {
        Self::with_budget(Budget::default())
    }
}

impl DocumentRealm {
    /// Creates a realm whose [`Self::eval`] calls each get `budget`.
    pub fn with_budget(budget: Budget) -> Self {
        Self {
            interpreter: Interpreter::new(budget),
            budget,
            bound: false,
        }
    }

    /// Whether [`Self::bind_document`] already installed a DOM bridge.
    pub fn is_bound(&self) -> bool {
        self.bound
    }

    /// Binds the realm to `document`: installs fresh element wrappers and the
    /// `document`/`window.document` globals (WHATWG HTML §7.2).
    ///
    /// Existing globals survive a rebind; only the DOM bridge is replaced. Call it again
    /// when the arena behind `document` changed (navigation or shell form patches).
    /// Returns `false` when the document has no document element (nothing to bind).
    ///
    /// # Errors
    ///
    /// Returns [`JsError`] when the interpreter rejects a wrapper property or the
    /// bootstrap script.
    pub fn bind_document(&mut self, document: &Document) -> Result<bool, JsError> {
        let Some(root) = document.document_element() else {
            return Ok(false);
        };
        let mut wrappers = Vec::new();
        for node in document.descendants(root) {
            if document
                .try_node(node)
                .is_some_and(|value| value.as_element().is_some())
            {
                wrappers.push(node);
            }
        }
        let mut object_ids = Vec::new();
        for node in &wrappers {
            let object = self.interpreter.create_object();
            object_ids.push(object);
            let element = document
                .try_node(*node)
                .and_then(|value| value.as_element())
                .expect("wrapped nodes are elements");
            self.interpreter
                .set_property(
                    object,
                    "id",
                    Value::String(element.get_attribute("id").unwrap_or_default().to_string()),
                )
                .map_err(map_error)?;
            self.interpreter
                .set_property(
                    object,
                    "className",
                    Value::String(
                        element
                            .get_attribute("class")
                            .unwrap_or_default()
                            .to_string(),
                    ),
                )
                .map_err(map_error)?;
            self.interpreter
                .set_property(object, "tagName", Value::String(element.tag_name()))
                .map_err(map_error)?;
            self.interpreter
                .set_property(
                    object,
                    "value",
                    Value::String(
                        element
                            .get_attribute("value")
                            .unwrap_or_default()
                            .to_string(),
                    ),
                )
                .map_err(map_error)?;
            self.interpreter
                .set_property(
                    object,
                    "textContent",
                    Value::String(document.text_content(*node)),
                )
                .map_err(map_error)?;
        }
        let host = DomHost {
            document: document.clone(),
            wrappers,
            object_ids,
        };
        self.interpreter.set_host(Box::new(host));
        self.interpreter
            .define_native("__getElementById", GET_BY_ID);
        self.interpreter.define_native("__body", BODY);
        self.interpreter
            .define_native("__querySelector", QUERY_SELECTOR);
        let bootstrap = "var document = { getElementById: __getElementById, querySelector: __querySelector, body: __body() }; window.document = document; globalThis.document = document;";
        self.interpreter
            .eval(bootstrap, "<native-dom>")
            .map_err(|error| JsError::Runtime(format!("native DOM bootstrap: {error:?}")))?;
        self.bound = true;
        Ok(true)
    }

    /// Evaluates `source` in this realm and stringifies the completion value.
    ///
    /// The budget (and step counter) resets first, and promise microtasks queued by the
    /// script are drained before returning.
    ///
    /// # Errors
    ///
    /// Returns [`JsError`] for syntax errors, thrown values and exhausted budgets.
    pub fn eval(&mut self, source: &str) -> Result<String, JsError> {
        self.interpreter.reset_budget(self.budget);
        let value = self
            .interpreter
            .eval(source, "megi://document-realm")
            .map_err(map_error)?;
        Ok(value.to_js_string())
    }
}

/// Evaluate a DevTools-style expression with the native engine and a DOM bridge.
///
/// DOM wrappers expose `textContent`, `id`, `className`, `tagName` and `innerHTML`
/// through object properties; the document is written back after evaluation.
pub fn evaluate_on_document_native(
    document: &mut Document,
    source: &str,
    budget: Budget,
) -> Result<String, JsError> {
    let mut realm = DocumentRealm::with_budget(budget);
    if !realm.bind_document(document)? {
        return Ok(Value::Undefined.to_js_string());
    }
    realm.eval(source)
}
