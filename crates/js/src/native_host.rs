//! Native-engine DOM host: a small, owned bridge from `megi-js-native` to the
//! document arena. It avoids `Rc`/`RefCell` and lives entirely behind the
//! `native-js` feature.
//!
//! [`DocumentRealm`] is the persistent realm WebDriver `execute` commands and
//! DevTools expressions run in. Beyond the DOM accessors it installs an
//! `EventTarget` subset (WHATWG DOM §2.9) and the HTML timer API (WHATWG HTML
//! §8.1.7) on a virtual clock, so a script's `setTimeout` callback and an
//! element `click`'s listeners run before the next command returns.

mod bind;
mod bootstrap;
mod dom;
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
    /// Pre-created wrapper objects for nodes created from scripts.
    spare_objects: Vec<u32>,
    /// `__megi_nodes` array: the wrapper object at each `wrappers` index.
    nodes_array: u32,
    /// Number of `wrappers` already published into `nodes_array`.
    nodes_array_len: usize,
    /// Pre-created live `NodeList`/`HTMLCollection` objects (WHATWG DOM §6).
    collections: Vec<dom::CollectionSlot>,
    /// Assigned collection object per `(source node, kind)`.
    collection_cache: Vec<(megi_core::NodeId, dom::CollectionKind, u32)>,
    /// Pre-created inline `CSSStyleDeclaration` objects (CSSOM §2.2).
    styles: Vec<dom::StyleSlot>,
    /// Assigned style object per element node.
    style_cache: Vec<(megi_core::NodeId, u32)>,
    /// URL exposed as `window.location.href`.
    url: String,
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

    /// Arena node behind a wrapper object handle.
    fn node_of_object(&self, handle: u32) -> Option<megi_core::NodeId> {
        self.object_index(handle).map(|index| self.wrappers[index])
    }

    /// Wrapper handle of `node`, assigning a pre-created object on first access.
    ///
    /// Host callbacks cannot allocate JS objects, so nodes that appear after
    /// binding (textContent rewrites, innerHTML parsing, ...) draw from the
    /// spare pool here; [`super::bind::resync`] initializes their methods after
    /// the command returns.
    fn wrap_node(&mut self, node: megi_core::NodeId) -> Option<u32> {
        if let Some(object) = self.object_of(node) {
            return Some(object);
        }
        let object = self.spare_objects.pop()?;
        self.wrappers.push(node);
        self.objects.push(object);
        Some(object)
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
                spare_objects: Vec::new(),
                nodes_array: 0,
                nodes_array_len: 0,
                collections: Vec::new(),
                collection_cache: Vec::new(),
                styles: Vec::new(),
                style_cache: Vec::new(),
                url: String::new(),
            })),
        }
    }

    /// Whether [`Self::bind_document`] already installed a DOM bridge.
    pub fn is_bound(&self) -> bool {
        self.bound
    }

    /// Binds the realm to `document` with `about:blank` as `window.location.href`.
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
        self.bind_document_with_url(document, "about:blank")
    }

    /// Like [`Self::bind_document`], exposing `url` as `window.location.href`.
    ///
    /// WebDriver contexts know the current browsing-context URL, so their realm
    /// answers `window.location.href` with it (WHATWG HTML §7.2).
    pub fn bind_document_with_url(
        &mut self,
        document: &Document,
        url: &str,
    ) -> Result<bool, JsError> {
        bind::install(self, document, url).map_err(map_error)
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
        let value = match self.interpreter.eval(source, "megi://document-realm") {
            Ok(value) => value,
            Err(error) => {
                return Err(crate::native::map_native_error(
                    &mut self.interpreter,
                    error,
                    source,
                ));
            }
        };
        self.pump_timers()?;
        bind::resync(self).map_err(map_error)?;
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
