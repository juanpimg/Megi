//! Native-engine DOM host: a small, owned bridge from `megi-js-native` to the
//! document arena. It avoids `Rc`/`RefCell` and lives entirely behind the
//! `native-js` feature.
//!
//! [`DocumentRealm`] is the persistent realm WebDriver `execute` commands and
//! DevTools expressions run in. Beyond the DOM accessors it installs an
//! `EventTarget` subset (WHATWG DOM §2.9) and the HTML timer API (WHATWG HTML
//! §8.1.7) on a virtual clock, so a script's `setTimeout` callback and an
//! element `click`'s listeners run before the next command returns.

mod bootstrap;
mod host;
mod timers;

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;
use megi_js_native::{Budget, Interpreter, Value};

use crate::JsError;
use crate::native::map_error;

pub(crate) use host::DomHost;
use timers::TimerState;

/// Native host callback ids (>= 100 is reserved for embedders).
const GET_BY_ID: u32 = 100;
const BODY: u32 = 101;
const QUERY_SELECTOR: u32 = 102;
const PARENT_NODE: u32 = 103;
const TITLE_GET: u32 = 104;
const TITLE_SET: u32 = 105;
const SCHEDULE_TIMER: u32 = 106;
const CLEAR_TIMER: u32 = 107;
const NEXT_TIMER: u32 = 108;

/// Virtual-time horizon one script command may advance, in milliseconds.
///
/// Timers due within `clock + horizon` run after the command; longer timers stay
/// queued for later commands instead of firing a whole-test timeout early.
const TIMER_HORIZON_MS: u64 = 1_000;
/// Upper bound on timer callbacks run per command (anti-DoS for interval chains).
const MAX_TIMER_STEPS: usize = 1_000;

/// Mutable state shared by [`DocumentRealm`] and its [`DomHost`] callbacks.
pub(crate) struct RealmState {
    document: Document,
    /// Arena node per wrapper object, indexed like `objects`.
    wrappers: Vec<megi_core::NodeId>,
    /// Interpreter object handle per wrapper, indexed like `wrappers`.
    objects: Vec<u32>,
    /// The `document` object exposed to scripts.
    document_object: u32,
    timers: TimerState,
}

impl RealmState {
    /// Wrapper index of `handle`, if the object belongs to the DOM bridge.
    fn object_index(&self, handle: u32) -> Option<usize> {
        self.objects
            .iter()
            .position(|candidate| *candidate == handle)
    }

    /// Wrapper handle of `node`, if the node was wrapped when the realm was bound.
    fn object_of(&self, node: megi_core::NodeId) -> Option<u32> {
        self.wrappers
            .iter()
            .position(|candidate| *candidate == node)
            .map(|index| self.objects[index])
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
    state: Arc<Mutex<RealmState>>,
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
            state: Arc::new(Mutex::new(RealmState {
                document: Document::new(),
                wrappers: Vec::new(),
                objects: Vec::new(),
                document_object: 0,
                timers: TimerState::default(),
            })),
        }
    }

    /// Whether [`Self::bind_document`] already installed a DOM bridge.
    pub fn is_bound(&self) -> bool {
        self.bound
    }

    /// Binds the realm to `document`: installs fresh element wrappers, the
    /// `document`/`window.document` globals (WHATWG HTML §7.2), `EventTarget`
    /// methods (WHATWG DOM §2.9) and the timer API (WHATWG HTML §8.1.7).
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
        for node in document.descendants_inclusive(root) {
            if document
                .try_node(node)
                .is_some_and(|value| value.as_element().is_some())
            {
                wrappers.push(node);
            }
        }
        let mut objects = Vec::new();
        for node in &wrappers {
            let object = self.interpreter.create_object();
            objects.push(object);
            let element = document
                .try_node(*node)
                .and_then(|value| value.as_element())
                .expect("wrapped nodes are elements");
            for (key, value) in [
                (
                    "id",
                    element.get_attribute("id").unwrap_or_default().to_string(),
                ),
                (
                    "className",
                    element
                        .get_attribute("class")
                        .unwrap_or_default()
                        .to_string(),
                ),
                ("tagName", element.tag_name()),
                (
                    "value",
                    element
                        .get_attribute("value")
                        .unwrap_or_default()
                        .to_string(),
                ),
                ("textContent", document.text_content(*node)),
            ] {
                self.interpreter
                    .set_property(object, key, Value::String(value))
                    .map_err(map_error)?;
            }
        }
        let document_object = self.interpreter.create_object();
        let nodes_array = self
            .interpreter
            .create_array(objects.iter().map(|id| Value::Object(*id)).collect());
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.document = document.clone();
            state.wrappers = wrappers.clone();
            state.objects = objects.clone();
            state.document_object = document_object;
        }
        self.interpreter.set_host(Box::new(DomHost {
            state: Arc::clone(&self.state),
        }));
        for (name, id) in [
            ("__getElementById", GET_BY_ID),
            ("__body", BODY),
            ("__querySelector", QUERY_SELECTOR),
            ("__megi_scheduleTimer", SCHEDULE_TIMER),
            ("__megi_clearTimer", CLEAR_TIMER),
            ("__megi_nextTimer", NEXT_TIMER),
        ] {
            self.interpreter.define_native(name, id);
        }
        self.interpreter
            .define_global_value("__megi_document_object", Value::Object(document_object));
        self.interpreter
            .define_global_value("__megi_nodes", Value::Object(nodes_array));
        self.interpreter
            .define_getter(document_object, "title", TITLE_GET)
            .map_err(map_error)?;
        self.interpreter
            .define_setter(document_object, "title", TITLE_SET)
            .map_err(map_error)?;
        for object in &objects {
            self.interpreter
                .define_getter(*object, "parentNode", PARENT_NODE)
                .map_err(map_error)?;
        }
        self.interpreter
            .eval(bootstrap::BOOTSTRAP, "<native-dom>")
            .map_err(|error| JsError::Runtime(format!("native DOM bootstrap: {error:?}")))?;
        self.bind_inline_handlers(document, &wrappers);
        self.bound = true;
        Ok(true)
    }

    /// Compiles `on<event>` content attributes into functions on their wrappers.
    ///
    /// A malformed handler is skipped: one bad attribute must not break the realm.
    fn bind_inline_handlers(&mut self, document: &Document, wrappers: &[megi_core::NodeId]) {
        for (index, node) in wrappers.iter().enumerate() {
            let Some(element) = document
                .try_node(*node)
                .and_then(|value| value.as_element())
            else {
                continue;
            };
            for name in element.attribute_names() {
                let Some(event) = name.strip_prefix("on") else {
                    continue;
                };
                if event.is_empty()
                    || !event
                        .chars()
                        .all(|character| character.is_ascii_alphanumeric() || character == '_')
                {
                    continue;
                }
                let Some(code) = element.get_attribute(&name) else {
                    continue;
                };
                let script =
                    format!("__megi_nodes[{index}].{name} = function (event) {{\n{code}\n}};");
                // WHATWG HTML §8.1.8.1: handler content attributes are compiled as
                // function bodies; a syntax error leaves that handler unset.
                let _ = self.interpreter.eval(&script, "<inline-handler>");
            }
        }
    }

    /// Evaluates `source` in this realm and stringifies the completion value.
    ///
    /// The budget (and step counter) resets first, promise microtasks queued by the
    /// script are drained, and then due timers run (see [`Self::pump_timers`]).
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
        self.pump_timers()?;
        Ok(value.to_js_string())
    }

    /// Copies the realm's live document (scripts may have mutated it) into `document`.
    pub fn sync_document(&self, document: &mut Document) {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        *document = state.document.clone();
    }

    /// Dispatches `event_type` at `node` through the realm's `EventTarget` tree.
    ///
    /// Returns `Ok(false)` when a listener called `preventDefault()` (WHATWG DOM
    /// §2.9), so the caller can skip the default action. Nodes without a wrapper
    /// (the realm is unbound, or the node is new) have no listeners: `Ok(true)`.
    ///
    /// # Errors
    ///
    /// Returns [`JsError`] when the event type is not a plain identifier or the
    /// interpreter fails while running the listeners.
    pub fn dispatch_event(
        &mut self,
        node: megi_core::NodeId,
        event_type: &str,
        bubbles: bool,
        cancelable: bool,
    ) -> Result<bool, JsError> {
        if !self.bound {
            return Ok(true);
        }
        if event_type.is_empty()
            || !event_type
                .chars()
                .all(|character| character.is_ascii_alphanumeric())
        {
            return Err(JsError::Internal(format!(
                "unsupported event type {event_type:?}"
            )));
        }
        let index = {
            let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state
                .wrappers
                .iter()
                .position(|candidate| *candidate == node)
        };
        let Some(index) = index else {
            return Ok(true);
        };
        let target = format!("__megi_nodes[{index}]");
        let raw = self.eval(&format!(
            "__megi_dispatch({target}, __megi_mouseEvent({target}, \"{event_type}\", {bubbles}, {cancelable}))"
        ))?;
        Ok(raw != "false")
    }

    /// Runs queued timers, draining microtasks between them, until `expression` is
    /// truthy; returns whether it became truthy.
    ///
    /// `execute/async` waits for its callback (W3C WebDriver §13.2.2), so unlike a
    /// synchronous command this may advance the virtual clock past the normal horizon.
    /// The loop is bounded by [`MAX_TIMER_STEPS`] callbacks.
    ///
    /// # Errors
    ///
    /// Returns [`JsError`] when the expression or a timer callback exhausts the
    /// interpreter budget.
    pub fn run_until(&mut self, expression: &str) -> Result<bool, JsError> {
        if !self.bound {
            return Ok(false);
        }
        for _ in 0..MAX_TIMER_STEPS {
            let value = self
                .interpreter
                .eval(expression, "<wait>")
                .map_err(map_error)?;
            if value.is_truthy() {
                return Ok(true);
            }
            if !self.run_next_timer()? {
                return Ok(false);
            }
        }
        Ok(false)
    }

    /// Runs the earliest pending timer regardless of the virtual horizon.
    fn run_next_timer(&mut self) -> Result<bool, JsError> {
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.timers.begin_round(u64::MAX);
        }
        let value = self
            .interpreter
            .eval("__megi_runNextTimer()", "<timers>")
            .map_err(map_error)?;
        Ok(value == Value::Bool(true))
    }

    /// Runs queued timers due within [`TIMER_HORIZON_MS`] of the virtual clock.
    ///
    /// Clock policy: the realm owns a monotonic **virtual** clock (milliseconds,
    /// starting at 0) that jumps to each timer's due time when it runs; no wall-clock
    /// waiting happens. One command may advance it by at most the horizon and run at
    /// most [`MAX_TIMER_STEPS`] callbacks, so `setTimeout(0)` runs between commands
    /// while a long test-harness timeout stays pending. Interval callbacks are
    /// rescheduled at `due + max(delay, 1)` and can be cleared from inside.
    fn pump_timers(&mut self) -> Result<(), JsError> {
        if !self.bound {
            return Ok(());
        }
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.timers.begin_round(TIMER_HORIZON_MS);
        }
        for _ in 0..MAX_TIMER_STEPS {
            let value = self
                .interpreter
                .eval("__megi_runNextTimer()", "<timers>")
                .map_err(map_error)?;
            if value != Value::Bool(true) {
                break;
            }
        }
        Ok(())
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
    let result = realm.eval(source);
    realm.sync_document(document);
    result
}
