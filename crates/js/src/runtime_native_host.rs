// ARCH-EXCEPTION(#1189): the native observer bridge is kept as one cohesive state machine;
// plan: split observer and DOM halves into submodules in the engine-native follow-up #1189.

//! Native-engine host for the number/DOM subset used by `engine-native`.
//!
//! Host callbacks are `Send + Sync`; the mutable realm state lives behind a
//! mutex. `JsRuntime::eval` copies the document in before evaluation and
//! mirrors writes back to the Boa-side host afterwards.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use megi_core::{Attribute, Document, Namespace, NodeId, NodeKind};
use megi_js_native::{Host, Value};

const DOCUMENT_WRITE: u32 = 300;
const DOCUMENT_WRITELN: u32 = 301;
const INNER_HTML_SET: u32 = 302;
const INNER_HTML_GET: u32 = 303;
const OBSERVER_REGISTER: u32 = 400;
const OBSERVER_OBSERVE: u32 = 401;
const OBSERVER_DISCONNECT: u32 = 402;
const OBSERVER_TAKE: u32 = 403;
const CREATE_ELEMENT: u32 = 410;
const CREATE_TEXT_NODE: u32 = 411;
const APPEND_CHILD: u32 = 412;
const SET_ATTRIBUTE: u32 = 413;
const GET_ATTRIBUTE_NODE: u32 = 414;
const REMOVE_ATTRIBUTE_NODE: u32 = 415;
const NODE_TYPE_GET: u32 = 971;
const TAG_NAME_GET: u32 = 972;
const ID_GET: u32 = 973;
const CLASS_NAME_GET: u32 = 974;
const TEXT_CONTENT_GET: u32 = 975;
const CHILD_NODES_GET: u32 = 976;
const CHILDREN_GET: u32 = 977;
const NEXT_SIBLING_GET: u32 = 978;
const PREVIOUS_SIBLING_GET: u32 = 979;
const PARENT_ELEMENT_GET: u32 = 999;
const FIRST_ELEMENT_CHILD_GET: u32 = 1256;
const LAST_ELEMENT_CHILD_GET: u32 = 1257;
const NEXT_ELEMENT_SIBLING_GET: u32 = 1258;
const PREVIOUS_ELEMENT_SIBLING_GET: u32 = 1259;
const CHILD_ELEMENT_COUNT_GET: u32 = 1260;
const GET_ROOT_NODE: u32 = 1261;
const IS_SAME_NODE: u32 = 1262;
const CONTAINS: u32 = 1263;
const HAS_CHILD_NODES: u32 = 1264;
const ID_SET: u32 = 1265;
const LAST_CHILD_GET: u32 = 1266;
const CLASS_LIST_OP: u32 = 1268;
const STYLE_GET_PROPERTY: u32 = 1269;
const COMPARE_DOCUMENT_POSITION: u32 = 1267;
const MATCHES: u32 = 996;
const CLONE_NODE: u32 = 997;
const CREATE_DOCUMENT_FRAGMENT: u32 = 998;
const INSERT_ADJACENT_HTML: u32 = 416;
const INSERT_ADJACENT_TEXT: u32 = 417;
const NODE_NORMALIZE: u32 = 418;
const DOCUMENT_NORMALIZE: u32 = 419;
const OUTER_HTML_SET: u32 = 421;
const GET_ATTRIBUTE: u32 = 622;
const QUERY_SELECTOR_ALL: u32 = 623;
const LIST_LENGTH_GET: u32 = 630;
const LIST_ITEM_GET_BASE: u32 = 1000;
const LIST_ITEM_GET_END: u32 = LIST_ITEM_GET_BASE + 255;
const WINDOW_PRINT: u32 = 640;
const LOCATION_HREF_SET: u32 = 650;
const HISTORY_PUSH_STATE: u32 = 651;
const LOCATION_ASSIGN: u32 = 652;
const LOCATION_REPLACE: u32 = 653;
const LOCATION_RELOAD: u32 = 654;
const HISTORY_REPLACE_STATE: u32 = 655;
const STORAGE_SET_ITEM: u32 = 990;
const STORAGE_GET_ITEM: u32 = 991;
const STORAGE_REMOVE_ITEM: u32 = 992;
const STORAGE_CLEAR: u32 = 993;
const STORAGE_KEY: u32 = 994;
const STORAGE_LENGTH: u32 = 995;
const SET_TIMEOUT: u32 = 660;
const SET_INTERVAL: u32 = 661;
const CLEAR_TIMEOUT: u32 = 662;
const CLEAR_INTERVAL: u32 = 663;
const REQUEST_ANIMATION_FRAME: u32 = 664;
const CANCEL_ANIMATION_FRAME: u32 = 665;
const QUEUE_MICROTASK: u32 = 667;
const ADD_EVENT_LISTENER: u32 = 670;
const TAKE_EVENT_LISTENER: u32 = 673;
const NODE_BY_ID: u32 = 674;
const ACTIVE_ELEMENT_GET: u32 = 676;
const STYLE_SET: u32 = 680;
const CLASS_NAME_SET: u32 = 681;
const CLASS_LIST_GET: u32 = 691;
const STRING_LIST_LENGTH: u32 = 692;
const STRING_LIST_ITEM_BASE: u32 = 693;
const STRING_LIST_ITEM_END: u32 = STRING_LIST_ITEM_BASE + 255;
const STYLE_GET: u32 = 949;
const COMPUTED_STYLE_GET: u32 = 950;
const CURRENT_SCRIPT: u32 = 970;
const SHOW_MODAL: u32 = 2000;
const SHOW_DIALOG: u32 = 2001;
const CLOSE_DIALOG: u32 = 2002;
const GET_ELEMENTS_BY_CLASS_NAME: u32 = 2003;
const ADD_DOCUMENT_LISTENER: u32 = 903;
const REMOVE_DOCUMENT_LISTENER: u32 = 904;

/// Where an event listener was registered in the native realm (#1189).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NativeListenerTarget {
    Window,
    Document,
    Node(u32),
}
const GET_BOUNDING_CLIENT_RECT: u32 = 951;
const GET_CLIENT_RECTS: u32 = 966;
const RECT_LIST_ITEM_BASE: u32 = 980;
const MATCH_MEDIA: u32 = 967;
const MEDIA_QUERY_MEDIA: u32 = 968;
const MEDIA_QUERY_MATCHES: u32 = 969;
const INNER_WIDTH: u32 = 120;
const INNER_HEIGHT: u32 = 121;
const DEVICE_PIXEL_RATIO: u32 = 122;
const PAGE_X_OFFSET: u32 = 123;
const PAGE_Y_OFFSET: u32 = 124;
const SCROLL_TO: u32 = 125;
const SCROLL_BY: u32 = 126;
const READY_STATE: u32 = 127;
const MEDIA_ADD_LISTENER: u32 = 128;
const MEDIA_REMOVE_LISTENER: u32 = 129;
const GET_PROPERTY_VALUE: u32 = 130;
const CONSOLE_ASSERT: u32 = 131;
const CONSOLE_DEBUG: u32 = 132;
const CONSOLE_TABLE: u32 = 133;
const CONSOLE_LOG: u32 = 134;
const CONSOLE_INFO: u32 = 135;
const CONSOLE_WARN: u32 = 136;
const CONSOLE_ERROR: u32 = 137;
const RECT_X: u32 = 952;
const RECT_Y: u32 = 953;
const RECT_WIDTH: u32 = 954;
const RECT_HEIGHT: u32 = 955;
const RECT_LEFT: u32 = 956;
const RECT_TOP: u32 = 957;
const RECT_RIGHT: u32 = 958;
const RECT_BOTTOM: u32 = 959;
const TEXT_CONTENT_SET: u32 = 960;
const OFFSET_WIDTH: u32 = 961;
const OFFSET_HEIGHT: u32 = 962;
const CLIENT_WIDTH: u32 = 963;
const CLIENT_HEIGHT: u32 = 964;
const GET_ELEMENT_BY_ID: u32 = 700;
const FIRST_CHILD_GET: u32 = 620;
pub(crate) const RECORD_TYPE: u32 = 600;
const RECORD_TYPE_END: u32 = RECORD_TYPE + 5;
pub(crate) const RECORD_ARRAY_LENGTH: u32 = 606;
pub(crate) const RECORD_ARRAY_BASE: u32 = 607;
const RECORD_ARRAY_BASE_END: u32 = RECORD_ARRAY_BASE + 7;

#[derive(Clone, Copy, Debug)]
struct ObserverTarget {
    node: NodeId,
    child_list: bool,
    attributes: bool,
    old_value: bool,
    subtree: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct NativeRecord {
    kind: &'static str,
    target: NodeId,
    attribute_name: Option<String>,
    old_value: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct NativeObserver {
    targets: Vec<ObserverTarget>,
    records: Vec<NativeRecord>,
    disconnected: bool,
    callback: Option<Value>,
    object: Option<u32>,
}

#[derive(Default)]
pub(crate) struct NativeRuntimeState {
    /// JS wrapper of the document node (installed by the realm setup).
    pub document_object: Option<u32>,
    /// JS wrapper of `document.documentElement`.
    pub document_element_object: Option<u32>,
    /// JS wrapper of `document.body`.
    pub body_object: Option<u32>,
    pub document: Option<Document>,
    pub current_script: Option<megi_core::NodeId>,
    pub write_bytes: usize,
    pub max_write_bytes: usize,
    pub max_write_nodes: usize,
    pub write_warned: bool,
    pub print_requests: u32,
    pub location_assignments: Vec<String>,
    /// Pending `location.replace(...)` calls, forwarded after evaluation.
    pub location_replacements: Vec<String>,
    /// Pending `location.reload()` calls, forwarded after evaluation.
    pub location_reloads: usize,
    pub history_pushes: Vec<(String, Option<String>)>,
    /// Pending `history.replaceState(...)` calls, forwarded after evaluation.
    pub history_replacements: Vec<(String, Option<String>)>,
    /// Web Storage snapshots, kept in insertion order for deterministic `key()`.
    pub local_storage: Vec<(String, String)>,
    pub session_storage: Vec<(String, String)>,
    /// Storage object handle -> true for sessionStorage, false for localStorage.
    pub storage_objects: Vec<(u32, bool)>,
    /// Pending timers: (id, delay_ms, repeating, animation family).
    pub timers: Vec<(u64, u64, bool, bool)>,
    /// Callback values for native timers, keyed by the same id as `timers`.
    pub timer_callbacks: Vec<(u64, Value)>,
    /// `requestAnimationFrame` callbacks, kept apart from timeouts (WHATWG HTML §8.1.7).
    pub animation_callbacks: Vec<(u64, Value)>,
    /// Timer cancellations requested while a script or callback runs: (id, animation family).
    pub cancelled_timers: Vec<(u64, bool)>,
    pub next_timer_id: u64,
    pub listeners: Vec<(String, NativeListenerTarget, Value)>,
    pub active_element: Option<NodeId>,
    pub warnings: Vec<String>,
    /// JS object handle -> arena node id.
    pub node_objects: Vec<(u32, NodeId)>,
    /// DOM id -> JS object handle, populated from the parsed document.
    pub id_objects: Vec<(String, u32)>,
    /// Pre-created JS objects handed out by `createElement`/`createTextNode`.
    pub spare_objects: Vec<u32>,
    /// Pre-created DOMTokenList objects exposed by `element.classList`.
    pub string_objects: Vec<u32>,
    /// Shared prototype carrying node wrapper methods and accessors.
    pub node_prototype: Option<u32>,
    /// Shared prototype for CSSStyleDeclaration objects.
    pub style_prototype: Option<u32>,
    /// Shared prototype for DOMTokenList objects.
    pub string_list_prototype: Option<u32>,
    pub observers: Vec<NativeObserver>,
    /// Observer object handle -> registration index.
    pub observer_objects: Vec<(u32, usize)>,
    /// Callbacks queued by DOM mutations, drained by the native interpreter
    /// after each evaluation (WHATWG DOM §4.3.4.2).
    pub pending_callbacks: Vec<(Value, Vec<Value>)>,
    /// Record queue slot -> snapshot delivered through `takeRecords()`.
    pub record_snapshots: Vec<Vec<NativeRecord>>,
    /// Record object handle -> (snapshot slot, record index).
    pub record_owners: Vec<(u32, usize, usize)>,
    pub record_arrays: Vec<u32>,
    pub record_objects: Vec<u32>,
    /// NodeList object handle -> matched nodes, used by indexed getters.
    pub list_objects: Vec<(u32, Vec<NodeId>)>,
    /// DOMTokenList object handle -> tokens, used by classList getters.
    pub string_lists: Vec<(u32, Vec<String>)>,
    /// Node object handle -> style object handle used by CSS property setters.
    pub style_objects: Vec<(u32, u32)>,
    /// DOMTokenList handle -> owning element (WHATWG DOM §7.1).
    pub class_list_owners: Vec<(u32, NodeId)>,
    pub next_snapshot: usize,
    /// Once a realm needs Boa (workers, uncaught errors), stay in that realm.
    pub force_boa: bool,
    /// Set once the native realm has executed a script; guards host sync-back.
    pub native_active: bool,
    /// Scripts executed by the native realm (migration observability, #1189).
    pub native_evaluations: u64,
    /// Scripts the native parser could not handle and Boa took over (#1189).
    pub native_fallbacks: u64,
    /// Layout geometry provider shared with the Boa host.
    pub layout_provider: Option<crate::providers::LayoutProvider>,
    /// Rect returned by the last getBoundingClientRect call.
    pub current_rect: Option<crate::host::LayoutRect>,
    /// Pre-created object exposing getters for `current_rect`.
    pub rect_object: Option<u32>,
    pub client_rects_lists: Vec<u32>,
    pub client_rects_cursor: usize,
    pub media_queries: HashMap<u32, String>,
    /// Pool of MediaQueryList wrappers handed out by `matchMedia`.
    pub media_query_objects: Vec<u32>,
    /// Shared prototype for MediaQueryList wrappers.
    pub media_prototype: Option<u32>,
    /// Style object handle -> declarations exposed by `getPropertyValue`.
    pub style_declarations: Vec<(u32, Vec<(String, String)>)>,
    /// Pool of CSSStyleDeclaration wrappers returned by `getComputedStyle`.
    pub computed_style_objects: Vec<u32>,
    /// Viewport mirrored from the Boa host for the duration of an evaluation.
    pub viewport_width: f64,
    pub viewport_height: f64,
    pub device_pixel_ratio: f64,
    /// Scroll offsets shared with `window.scrollTo`/`scrollBy` (CSSOM View §4).
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub ready_state: String,
    /// Media query evaluator mirrored from the Boa host.
    pub media_provider: Option<crate::providers::MediaProvider>,
    /// Computed-style provider mirrored from the Boa host.
    pub computed_style_provider: Option<crate::providers::ComputedStyleProvider>,
    /// Console entries captured by host-level console methods.
    pub console_entries: Vec<(String, String)>,
    pub media_query_object: Option<u32>,
    /// Document URL used to scope cookies and storage.
    pub url: String,
    pub opaque_origin: bool,
    /// Virtual clock at evaluation time, for cookie expiry.
    pub now_ms: u64,
    /// Fallback cookie jar synced with the Boa host around every evaluation.
    pub cookies_fallback: Vec<crate::host::FallbackCookie>,
    pub cookie_provider: Option<crate::host::CookieProvider>,
}

pub(crate) struct RuntimeNativeHost {
    state: Arc<Mutex<NativeRuntimeState>>,
}

impl RuntimeNativeHost {
    pub(crate) fn new(state: Arc<Mutex<NativeRuntimeState>>) -> Self {
        Self { state }
    }
}

fn js_string(value: &Value) -> String {
    value.to_js_string()
}

fn node_of(state: &NativeRuntimeState, value: &Value) -> Option<NodeId> {
    let Value::Object(handle) = value else {
        return None;
    };
    state
        .node_objects
        .iter()
        .find(|(id, _)| id == handle)
        .map(|(_, node)| *node)
}

fn storage_entries<'a>(
    state: &'a mut NativeRuntimeState,
    value: &Value,
) -> Option<&'a mut Vec<(String, String)>> {
    let Value::Object(handle) = value else {
        return None;
    };
    let session = state
        .storage_objects
        .iter()
        .find(|(object, _)| object == handle)?
        .1;
    Some(if session {
        &mut state.session_storage
    } else {
        &mut state.local_storage
    })
}

impl NativeRuntimeState {
    /// Rebuilds the node handle tables after the embedder replaced the
    /// document (for example via `JsRuntime::document_mut`).
    ///
    /// Wrapper objects stay allocated; only their `NodeId` bindings change, so
    /// a stale wrapper becomes a detached wrapper instead of a foreign handle
    /// that trips the arena's generation check.
    pub(crate) fn rebind_document(&mut self, document: Document) {
        self.document = Some(document);
        let Some(document) = self.document.as_ref() else {
            return;
        };
        let root = document.root();
        self.node_objects.clear();
        self.list_objects.clear();
        self.style_objects.clear();
        self.observers.clear();
        self.observer_objects.clear();
        self.active_element = None;
        self.record_snapshots = vec![Vec::new(); self.record_snapshots.len().max(8)];
        if let Some(handle) = self.document_object {
            self.node_objects.push((handle, root));
        }
        if let Some(handle) = self.document_element_object
            && let Some(element) = document.document_element()
        {
            self.node_objects.push((handle, element));
        }
        if let Some(handle) = self.body_object
            && let Some(body) = document.body()
        {
            self.node_objects.push((handle, body));
        }
        let old_ids = std::mem::take(&mut self.id_objects);
        let mut spares: Vec<u32> = old_ids.iter().map(|(_, handle)| *handle).collect();
        spares.append(&mut self.spare_objects);
        for element in document.descendants(root) {
            let Some(id) = document
                .try_node(element)
                .and_then(|value| value.as_element())
                .and_then(|element| element.get_attribute("id"))
                .map(str::to_owned)
            else {
                continue;
            };
            if self.id_objects.iter().any(|(existing, _)| *existing == id) {
                continue;
            }
            let handle = match old_ids.iter().find(|(existing, _)| *existing == id) {
                Some((_, handle)) => *handle,
                None => {
                    let Some(handle) = spares.pop() else {
                        break;
                    };
                    handle
                }
            };
            self.id_objects.push((id, handle));
            self.node_objects.push((handle, element));
        }
        self.spare_objects = spares;
    }
}

fn object_of(state: &mut NativeRuntimeState, node: NodeId) -> Option<u32> {
    if let Some((id, _)) = state.node_objects.iter().find(|(_, n)| *n == node) {
        return Some(*id);
    }
    let id = state.spare_objects.pop()?;
    state.node_objects.push((id, node));
    Some(id)
}

fn children_of(state: &NativeRuntimeState, node: NodeId) -> Vec<NodeId> {
    state
        .document
        .as_ref()
        .map(|document| document.children(node).collect())
        .unwrap_or_default()
}

fn charge(state: &mut NativeRuntimeState, id: u32, text: &str) -> bool {
    let total = state.write_bytes.saturating_add(text.len());
    if total > state.max_write_bytes
        || state
            .document
            .as_ref()
            .is_some_and(|document| document.len() >= state.max_write_nodes)
    {
        if !state.write_warned {
            state.write_warned = true;
            let operation = if id == INNER_HTML_SET || id == OUTER_HTML_SET {
                "innerHTML assignment"
            } else {
                "document.write"
            };
            state.warnings.push(format!(
                "{operation} ignored: cumulative write budget of {} bytes or {} nodes exceeded",
                state.max_write_bytes, state.max_write_nodes
            ));
        }
        return false;
    }
    state.write_bytes = total;
    true
}

fn parse_options(state: &NativeRuntimeState) -> megi_html::ParseOptions {
    megi_html::ParseOptions {
        max_nodes: state.max_write_nodes,
        ..megi_html::ParseOptions::default()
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

impl NativeRuntimeState {
    fn dispatch(&mut self, record: NativeRecord) {
        let document = self.document.clone();
        for observer in self.observers.iter_mut() {
            if observer.disconnected {
                continue;
            }
            let matches = observer.targets.iter().any(|target| {
                let relevant = target.node == record.target
                    || (target.subtree
                        && document.as_ref().is_some_and(|doc| {
                            doc.ancestors(record.target).any(|id| id == target.node)
                        }));
                relevant
                    && match record.kind {
                        "childList" => target.child_list,
                        "attributes" => target.attributes,
                        _ => false,
                    }
            });
            if matches {
                let mut stored = record.clone();
                if !observer
                    .targets
                    .iter()
                    .any(|target| target.node == record.target && target.old_value)
                {
                    stored.old_value = None;
                }
                observer.records.push(stored);
            }
        }
        // WHATWG DOM §4.3.4.2: queue the observer callback with its record list.
        let mut due = Vec::new();
        for index in 0..self.observers.len() {
            let Some((callback, object, records)) = (|| {
                let observer = self.observers.get_mut(index)?;
                if observer.disconnected || observer.records.is_empty() {
                    return None;
                }
                let callback = observer.callback.clone()?;
                let object = observer.object?;
                Some((callback, object, observer.records.clone()))
            })() else {
                continue;
            };
            let array = self.record_array(records);
            due.push((callback, object, array));
        }
        for (callback, object, array) in due {
            self.pending_callbacks
                .push((callback, vec![Value::Object(object), Value::Object(array)]));
        }
    }

    fn child_list(&mut self, target: NodeId, before: Vec<NodeId>) {
        if children_of(self, target) != before {
            self.dispatch(NativeRecord {
                kind: "childList",
                target,
                attribute_name: None,
                old_value: None,
            });
        }
    }

    fn attributes(&mut self, target: NodeId, name: &str, old: Option<String>) {
        self.dispatch(NativeRecord {
            kind: "attributes",
            target,
            attribute_name: Some(name.to_ascii_lowercase()),
            old_value: old,
        });
    }

    fn record_array(&mut self, records: Vec<NativeRecord>) -> u32 {
        let slot = self.next_snapshot % self.record_snapshots.len().max(1);
        self.next_snapshot = self.next_snapshot.wrapping_add(1);
        if let Some(snapshot) = self.record_snapshots.get_mut(slot) {
            *snapshot = records;
        }
        self.record_arrays.get(slot).copied().unwrap_or(0)
    }
}

fn set_html(state: &mut NativeRuntimeState, node: NodeId, text: &str, id: u32) {
    if !charge(state, id, text) {
        return;
    }
    let changed = if id == OUTER_HTML_SET {
        state
            .document
            .as_ref()
            .and_then(|d| d.try_node(node))
            .and_then(|n| n.parent)
            .unwrap_or(node)
    } else {
        node
    };
    let before = children_of(state, changed);
    let options = parse_options(state);
    let result = state.document.as_mut().and_then(|document| {
        if id == OUTER_HTML_SET {
            megi_html::set_outer_html_with_options(document, node, text, &options).ok()
        } else {
            megi_html::set_inner_html_with_options(document, node, text, &options).ok()
        }
    });
    if let Some(violations) = result
        && !violations.is_empty()
    {
        state.warnings.push(violation_message(&violations));
    }
    state.child_list(changed, before);
}

fn insert_adjacent(
    state: &mut NativeRuntimeState,
    node: NodeId,
    position: &str,
    html: Option<&str>,
    text_node: Option<NodeId>,
) {
    let info = state.document.as_ref().and_then(|document| {
        let target = document.try_node(node)?;
        Some((target.parent, target.first_child, target.next_sibling))
    });
    let Some((parent, first_child, next_sibling)) = info else {
        return;
    };
    let container = if matches!(position, "beforebegin" | "afterend") {
        parent.unwrap_or(node)
    } else {
        node
    };
    let before = children_of(state, container);
    let reference = match position {
        "afterbegin" => first_child,
        "afterend" => next_sibling,
        _ => None,
    };
    let additions: Vec<NodeId> = if let Some(html) = html {
        let Some(temp) = state
            .document
            .as_mut()
            .map(|document| document.create_element(Namespace::Html, "div", vec![]))
        else {
            return;
        };
        let options = parse_options(state);
        state.document.as_mut().and_then(|document| {
            megi_html::set_inner_html_with_options(document, temp, html, &options).ok()
        });
        children_of(state, temp)
    } else {
        text_node.into_iter().collect()
    };
    if let Some(document) = state.document.as_mut() {
        for child in additions {
            if let Some(reference) = reference {
                document.insert_before(reference, child);
            } else {
                document.append_child(container, child);
            }
        }
    }
    state.child_list(container, before);
}

fn set_attribute(state: &mut NativeRuntimeState, node: NodeId, name: &str, value: &str) {
    let old = state
        .document
        .as_ref()
        .and_then(|document| document.try_node(node))
        .and_then(|node| node.as_element()?.get_attribute(name))
        .map(str::to_owned);
    if let Some(element) = state
        .document
        .as_mut()
        .and_then(|document| document.try_node_mut(node))
        .and_then(|node| node.as_element_mut())
    {
        element.set_attribute(Attribute::new(name, value), true);
    }
    state.attributes(node, name, old);
}

fn remove_attribute(state: &mut NativeRuntimeState, node: NodeId, name: &str) {
    let old = state
        .document
        .as_ref()
        .and_then(|document| document.try_node(node))
        .and_then(|node| node.as_element()?.get_attribute(name))
        .map(str::to_owned);
    if let Some(element) = state
        .document
        .as_mut()
        .and_then(|document| document.try_node_mut(node))
        .and_then(|node| node.as_element_mut())
    {
        element.remove_attribute(name);
    }
    state.attributes(node, name, old);
}

fn index_of(state: &NativeRuntimeState, value: Option<&Value>) -> Option<usize> {
    match value? {
        Value::Object(handle) => state
            .observer_objects
            .iter()
            .find(|(id, _)| id == handle)
            .map(|(_, index)| *index),
        Value::Number(index) => Some(*index as usize),
        _ => None,
    }
}

fn handle(value: &Value) -> Option<u32> {
    if let Value::Object(id) = value {
        Some(*id)
    } else {
        None
    }
}

impl Host for RuntimeNativeHost {
    fn call(&self, id: u32, this: &Value, args: &[Value]) -> Option<Value> {
        let mut state = self.state.lock().ok()?;
        let arg = |index: usize| args.get(index);
        match id {
            OFFSET_WIDTH | OFFSET_HEIGHT | CLIENT_WIDTH | CLIENT_HEIGHT => {
                let node = node_of(&state, this)?;
                let doc = state.document.clone()?;
                let provider = state.layout_provider.clone()?;
                let rect = provider(&doc, node).unwrap_or(crate::host::LayoutRect {
                    border_box: (0.0, 0.0, 0.0, 0.0),
                    content_box: (0.0, 0.0, 0.0, 0.0),
                });
                let (bounds, dim) = match id {
                    OFFSET_WIDTH => (rect.border_box, 2),
                    OFFSET_HEIGHT => (rect.border_box, 3),
                    CLIENT_WIDTH => (rect.content_box, 2),
                    CLIENT_HEIGHT => (rect.content_box, 3),
                    _ => return None,
                };
                Some(Value::Number(f64::from(match dim {
                    2 => bounds.2,
                    _ => bounds.3,
                })))
            }
            TEXT_CONTENT_SET => {
                let node = node_of(&state, this)?;
                let text = js_string(arg(1)?);
                let doc = state.document.as_mut()?;
                let _ = doc.set_text_content(node, &text);
                Some(Value::Undefined)
            }
            GET_CLIENT_RECTS => {
                let node = node_of(&state, this)?;
                let doc = state.document.clone()?;
                let provider = state.layout_provider.clone()?;
                // An element without a layout box has an empty rect list
                // (CSSOM View §4.2 `getClientRects`).
                let rect = provider(&doc, node);
                if let Some(rect) = rect {
                    state.current_rect = Some(rect);
                }
                // Each call returns a distinct DOMRectList: reusing one object
                // would let a later call overwrite the earlier list (#1189).
                if state.client_rects_lists.is_empty() {
                    return None;
                }
                let list = state.client_rects_lists[state.client_rects_cursor];
                state.client_rects_cursor =
                    (state.client_rects_cursor + 1) % state.client_rects_lists.len();
                let entries = if rect.is_some() {
                    vec![node]
                } else {
                    Vec::new()
                };
                if let Some(entry) = state.list_objects.iter_mut().find(|(id, _)| *id == list) {
                    entry.1 = entries;
                } else {
                    state.list_objects.push((list, entries));
                }
                Some(Value::Object(list))
            }
            MATCH_MEDIA => {
                let query = js_string(arg(0)?);
                // Each call returns its own MediaQueryList, like the web: the
                // object remembers the query it was created with.
                let object = state.media_query_objects.pop()?;
                state.media_queries.insert(object, query);
                Some(Value::Object(object))
            }
            MEDIA_QUERY_MEDIA => {
                let handle = handle(this)?;
                state.media_queries.get(&handle).cloned().map(Value::String)
            }
            MEDIA_QUERY_MATCHES => {
                let handle = handle(this)?;
                let query = state.media_queries.get(&handle)?;
                Some(Value::Bool(
                    state
                        .media_provider
                        .as_ref()
                        .map(|provider| provider(query))
                        .unwrap_or(false),
                ))
            }
            MEDIA_ADD_LISTENER | MEDIA_REMOVE_LISTENER => {
                // The viewport is fixed during a render, so a change event can
                // never fire inside one evaluation; accepting the listener keeps
                // feature detection (`mql.addListener`) working.
                let _ = arg(0)?;
                Some(Value::Undefined)
            }
            INNER_WIDTH => Some(Value::Number(state.viewport_width)),
            INNER_HEIGHT => Some(Value::Number(state.viewport_height)),
            DEVICE_PIXEL_RATIO => Some(Value::Number(state.device_pixel_ratio)),
            PAGE_X_OFFSET => Some(Value::Number(state.scroll_x)),
            PAGE_Y_OFFSET => Some(Value::Number(state.scroll_y)),
            SCROLL_TO | SCROLL_BY => {
                // CSSOM View §4.1: absolute (`scrollTo`) or relative (`scrollBy`)
                // scrolling in CSS pixels; negative offsets clamp to zero.
                let mut left = arg(0).map(|value| value.to_number()).unwrap_or(0.0);
                let mut top = arg(1).map(|value| value.to_number()).unwrap_or(0.0);
                if id == SCROLL_BY {
                    left += state.scroll_x;
                    top += state.scroll_y;
                }
                state.scroll_x = left.max(0.0);
                state.scroll_y = top.max(0.0);
                Some(Value::Undefined)
            }
            READY_STATE => Some(Value::String(state.ready_state.clone())),
            GET_PROPERTY_VALUE => {
                // CSSOM §6.6.2: `getPropertyValue(name)` returns the declaration
                // value for `name`, or the empty string when it is not set.
                let handle = handle(this)?;
                let name = js_string(arg(0)?);
                let value = state
                    .style_declarations
                    .iter()
                    .find(|(id, _)| *id == handle)
                    .and_then(|(_, declarations)| {
                        declarations
                            .iter()
                            .find(|(property, _)| property == &name)
                            .map(|(_, value)| value.clone())
                    })
                    .unwrap_or_default();
                Some(Value::String(value))
            }
            RECT_LIST_ITEM_BASE..=987 => {
                let index = (id - RECT_LIST_ITEM_BASE) as usize;
                let handle = handle(this)?;
                state
                    .list_objects
                    .iter()
                    .find(|(id, _)| *id == handle)
                    .and_then(|(_, nodes)| nodes.get(index))
                    .and(state.rect_object)
                    .map(Value::Object)
            }
            GET_BOUNDING_CLIENT_RECT => {
                let node = node_of(&state, this)?;
                let doc = state.document.clone()?;
                let provider = state.layout_provider.clone()?;
                state.current_rect =
                    Some(provider(&doc, node).unwrap_or(crate::host::LayoutRect {
                        border_box: (0.0, 0.0, 0.0, 0.0),
                        content_box: (0.0, 0.0, 0.0, 0.0),
                    }));
                state.rect_object.map(Value::Object)
            }
            RECT_X | RECT_Y | RECT_WIDTH | RECT_HEIGHT | RECT_LEFT | RECT_TOP | RECT_RIGHT
            | RECT_BOTTOM => {
                let rect = state.current_rect?;
                let (x, y, width, height) = rect.border_box;
                let value = match id {
                    RECT_X | RECT_LEFT => x,
                    RECT_Y | RECT_TOP => y,
                    RECT_WIDTH => width,
                    RECT_HEIGHT => height,
                    RECT_RIGHT => x + width,
                    RECT_BOTTOM => y + height,
                    _ => return None,
                };
                Some(Value::Number(f64::from(value)))
            }
            WINDOW_PRINT => {
                state.print_requests = state.print_requests.saturating_add(1);
                Some(Value::Undefined)
            }
            LOCATION_HREF_SET => {
                state.location_assignments.push(js_string(arg(1)?));
                Some(Value::Undefined)
            }
            LOCATION_ASSIGN => {
                state.location_assignments.push(js_string(arg(0)?));
                Some(Value::Undefined)
            }
            LOCATION_REPLACE => {
                state.location_replacements.push(js_string(arg(0)?));
                Some(Value::Undefined)
            }
            LOCATION_RELOAD => {
                state.location_reloads = state.location_reloads.saturating_add(1);
                Some(Value::Undefined)
            }
            HISTORY_PUSH_STATE | HISTORY_REPLACE_STATE => {
                let state_json = match arg(0)? {
                    Value::Object(_) | Value::Function(_, _) | Value::Native(_) => "{}".to_owned(),
                    Value::Null => "null".to_owned(),
                    value => value.to_js_string(),
                };
                let url = match arg(2)? {
                    Value::Null | Value::Undefined => None,
                    value => Some(js_string(value)),
                };
                if id == HISTORY_PUSH_STATE {
                    state.history_pushes.push((state_json, url));
                } else {
                    state.history_replacements.push((state_json, url));
                }
                Some(Value::Undefined)
            }
            STORAGE_SET_ITEM => {
                let Some(entries) = storage_entries(&mut state, this) else {
                    return Some(Value::Undefined);
                };
                let key = js_string(arg(0)?);
                let value = js_string(arg(1)?);
                if let Some(slot) = entries.iter_mut().find(|(name, _)| name == &key) {
                    slot.1 = value;
                } else {
                    entries.push((key, value));
                }
                Some(Value::Undefined)
            }
            STORAGE_GET_ITEM => {
                let Some(entries) = storage_entries(&mut state, this) else {
                    return Some(Value::Null);
                };
                let key = js_string(arg(0)?);
                Some(
                    entries
                        .iter()
                        .find(|(name, _)| name == &key)
                        .map(|(_, value)| Value::String(value.clone()))
                        .unwrap_or(Value::Null),
                )
            }
            STORAGE_REMOVE_ITEM => {
                let Some(entries) = storage_entries(&mut state, this) else {
                    return Some(Value::Undefined);
                };
                let key = js_string(arg(0)?);
                if let Some(index) = entries.iter().position(|(name, _)| name == &key) {
                    entries.remove(index);
                }
                Some(Value::Undefined)
            }
            STORAGE_CLEAR => {
                if let Some(entries) = storage_entries(&mut state, this) {
                    entries.clear();
                }
                Some(Value::Undefined)
            }
            STORAGE_KEY => {
                let Some(entries) = storage_entries(&mut state, this) else {
                    return Some(Value::Null);
                };
                let index = arg(0)?.to_number() as usize;
                Some(
                    entries
                        .get(index)
                        .map(|(key, _)| Value::String(key.clone()))
                        .unwrap_or(Value::Null),
                )
            }
            STORAGE_LENGTH => {
                let length = storage_entries(&mut state, this).map_or(0, |entries| entries.len());
                Some(Value::Number(length as f64))
            }
            QUEUE_MICROTASK => {
                // WHATWG HTML §8.4: queue the callback as a microtask; the
                // interpreter runs it after the current script completes.
                let callback = arg(0)?.clone();
                if matches!(callback, Value::Function(..) | Value::Native(_)) {
                    state.pending_callbacks.push((callback, Vec::new()));
                }
                Some(Value::Undefined)
            }
            SET_TIMEOUT | SET_INTERVAL => {
                let repeat = id == SET_INTERVAL;
                let raw = arg(1)?.to_number();
                let delay = if raw.is_finite() { raw.max(0.0) } else { 0.0 } as u64;
                let timer_id = state.next_timer_id;
                state.next_timer_id = state.next_timer_id.saturating_add(1);
                let callback = arg(0)?.clone();
                if !matches!(callback, Value::Undefined | Value::Null) {
                    state.timer_callbacks.push((timer_id, callback));
                }
                state.timers.push((timer_id, delay, repeat, false));
                Some(Value::Number(timer_id as f64))
            }
            REQUEST_ANIMATION_FRAME => {
                // WHATWG HTML §8.1.7.4: animation frame callbacks run on the
                // next frame (16 ms here) and receive the frame timestamp.
                let timer_id = state.next_timer_id;
                state.next_timer_id = state.next_timer_id.saturating_add(1);
                let callback = arg(0)?.clone();
                if !matches!(callback, Value::Undefined | Value::Null) {
                    state.animation_callbacks.push((timer_id, callback));
                }
                state.timers.push((timer_id, 16, false, true));
                Some(Value::Number(timer_id as f64))
            }
            // WHATWG HTML §8.1.6/§8.1.7.3: the timeout and animation-frame
            // handle families are independent.
            CANCEL_ANIMATION_FRAME | CLEAR_TIMEOUT | CLEAR_INTERVAL => {
                let animation = id == CANCEL_ANIMATION_FRAME;
                let raw = arg(0).map(Value::to_number).unwrap_or(0.0);
                if raw.is_finite() && raw >= 0.0 {
                    let timer_id = raw as u64;
                    // The timer may live in this evaluation or in a previous
                    // one already copied to the host queue.
                    state.cancelled_timers.push((timer_id, animation));
                    state
                        .timers
                        .retain(|(timer, _, _, family)| *timer != timer_id || *family != animation);
                    if animation {
                        state
                            .animation_callbacks
                            .retain(|(pending, _)| *pending != timer_id);
                    } else {
                        state
                            .timer_callbacks
                            .retain(|(pending, _)| *pending != timer_id);
                    }
                }
                Some(Value::Undefined)
            }
            CONSOLE_ASSERT | CONSOLE_DEBUG | CONSOLE_TABLE | CONSOLE_LOG | CONSOLE_INFO
            | CONSOLE_WARN | CONSOLE_ERROR => {
                // WHATWG Console §2.2/§2.3: `assert` only reports a failing
                // condition; the other methods are capture levels of their own.
                let level = match id {
                    CONSOLE_ASSERT => "assert",
                    CONSOLE_DEBUG => "debug",
                    CONSOLE_TABLE => "table",
                    CONSOLE_LOG => "log",
                    CONSOLE_INFO => "info",
                    CONSOLE_WARN => "warn",
                    _ => "error",
                };
                let failed = id != CONSOLE_ASSERT || !arg(0).map(Value::is_truthy).unwrap_or(false);
                if failed {
                    let skip = usize::from(id == CONSOLE_ASSERT);
                    let mut message = args
                        .iter()
                        .skip(skip)
                        .map(Value::to_js_string)
                        .collect::<Vec<_>>()
                        .join(" ");
                    if id == CONSOLE_ASSERT {
                        message = format!("Assertion failed {message}");
                    }
                    state.console_entries.push((level.to_owned(), message));
                }
                Some(Value::Undefined)
            }
            ADD_EVENT_LISTENER => {
                let event_type = js_string(arg(0)?);
                let callback = arg(1)?.clone();
                if !matches!(callback, Value::Undefined | Value::Null) {
                    let target = if id == ADD_DOCUMENT_LISTENER {
                        NativeListenerTarget::Document
                    } else {
                        match this {
                            Value::Object(handle)
                                if state.node_objects.iter().any(|(id, _)| id == handle) =>
                            {
                                NativeListenerTarget::Node(*handle)
                            }
                            _ => NativeListenerTarget::Window,
                        }
                    };
                    state.listeners.push((event_type, target, callback));
                }
                Some(Value::Undefined)
            }
            REMOVE_DOCUMENT_LISTENER => {
                let event_type = js_string(arg(0)?);
                state.listeners.retain(|(name, target, _)| {
                    !(*name == event_type && *target == NativeListenerTarget::Document)
                });
                Some(Value::Undefined)
            }
            STYLE_SET => {
                let Value::Object(style_handle) = this else {
                    return Some(Value::Undefined);
                };
                let node = state
                    .style_objects
                    .iter()
                    .find(|(_, handle)| *handle == *style_handle)
                    .and_then(|(handle, _)| {
                        state
                            .node_objects
                            .iter()
                            .find(|(id, _)| id == handle)
                            .map(|(_, node)| *node)
                    });
                if let Some(node) = node {
                    let property = js_string(arg(0)?);
                    let value = js_string(arg(1)?);
                    let mut css_name = String::new();
                    for (index, character) in property.chars().enumerate() {
                        if character.is_uppercase() && index > 0 {
                            css_name.push('-');
                        }
                        css_name.extend(character.to_lowercase());
                    }
                    set_attribute(&mut state, node, "style", &format!("{css_name}:{value}"));
                }
                Some(Value::Undefined)
            }
            TAKE_EVENT_LISTENER => {
                let event_type = js_string(arg(0)?);
                let kind = js_string(arg(1)?);
                let position = state.listeners.iter().position(|(name, target, _)| {
                    *name == event_type
                        && match kind.as_str() {
                            "document" => *target == NativeListenerTarget::Document,
                            "node" => matches!(target, NativeListenerTarget::Node(_)),
                            _ => *target == NativeListenerTarget::Window,
                        }
                });
                let callback = position
                    .map(|index| state.listeners.remove(index).2)
                    .unwrap_or(Value::Undefined);
                Some(callback)
            }
            NODE_BY_ID => {
                let id = if let Some(Value::Number(number)) = arg(0) {
                    *number as u32
                } else {
                    js_string(arg(0)?).parse::<u32>().ok()?
                };
                let node = state
                    .node_objects
                    .iter()
                    .find(|(name, _)| *name == id)
                    .map(|(_, node)| *node)?;
                object_of(&mut state, node).map(Value::Object)
            }
            ACTIVE_ELEMENT_GET => {
                let node = state.active_element?;
                object_of(&mut state, node).map(Value::Object)
            }
            GET_ATTRIBUTE => {
                let node = node_of(&state, this)?;
                let name = js_string(arg(0)?);
                let value = state
                    .document
                    .as_ref()?
                    .node(node)
                    .as_element()?
                    .get_attribute(&name)?
                    .to_owned();
                Some(Value::String(value))
            }
            GET_ELEMENTS_BY_CLASS_NAME => {
                let document = state.document.as_ref()?;
                let root = node_of(&state, this).unwrap_or_else(|| document.root());
                // WHATWG DOM §4.3.2: whitespace-separated class tokens are ANDed.
                let selector = js_string(arg(0)?)
                    .split_ascii_whitespace()
                    .filter(|token| !token.is_empty())
                    .map(|token| format!(".{token}"))
                    .collect::<Vec<_>>()
                    .join("");
                let matches = if selector.is_empty() {
                    Vec::new()
                } else {
                    megi_css::query::query_selector_all_from(document, root, &selector)
                };
                let handle = state.spare_objects.pop()?;
                state.list_objects.push((handle, matches));
                Some(Value::Object(handle))
            }
            QUERY_SELECTOR_ALL => {
                let document = state.document.as_ref()?;
                let root = node_of(&state, this).unwrap_or_else(|| document.root());
                let matches =
                    megi_css::query::query_selector_all_from(document, root, &js_string(arg(0)?));
                let handle = state.spare_objects.pop()?;
                state.list_objects.push((handle, matches));
                Some(Value::Object(handle))
            }
            GET_ELEMENT_BY_ID => {
                let id = js_string(arg(0)?);
                // Look up the live document instead of the construction-time id map:
                // callers can replace the document through `document_mut()` (#1189).
                let node = state.document.as_ref()?.get_element_by_id(&id)?;
                let handle = object_of(&mut state, node)?;
                Some(Value::Object(handle))
            }
            COMPUTED_STYLE_GET => {
                let node = handle(arg(0)?).and_then(|object| {
                    state
                        .node_objects
                        .iter()
                        .find(|(handle, _)| *handle == object)
                        .map(|(_, node)| *node)
                })?;
                let object = state.computed_style_objects.pop()?;
                // CSSOM §6.6.1: the resolved style comes from the injected
                // provider, not from the inline `style` attribute.
                let declarations = state
                    .document
                    .as_ref()
                    .zip(state.computed_style_provider.as_ref())
                    .map(|(document, provider)| provider(document, node))
                    .unwrap_or_default();
                let names = declarations
                    .iter()
                    .map(|(name, _)| name.clone())
                    .collect::<Vec<_>>();
                if let Some(entry) = state
                    .style_declarations
                    .iter_mut()
                    .find(|(id, _)| *id == object)
                {
                    entry.1 = declarations;
                } else {
                    state.style_declarations.push((object, declarations));
                }
                if let Some(entry) = state.string_lists.iter_mut().find(|(id, _)| *id == object) {
                    entry.1 = names;
                } else {
                    state.string_lists.push((object, names));
                }
                Some(Value::Object(object))
            }
            STYLE_GET => {
                let node = node_of(&state, this)?;
                let owner = state
                    .node_objects
                    .iter()
                    .find(|(_, candidate)| *candidate == node)
                    .map(|(handle, _)| *handle);
                let object = owner.and_then(|owner| {
                    state
                        .style_objects
                        .iter()
                        .find(|(handle, _)| *handle == owner)
                        .map(|(_, style)| *style)
                });
                if let Some(style) = object {
                    let declarations = state
                        .document
                        .as_ref()
                        .and_then(|doc| doc.node(node).as_element())
                        .and_then(|element| element.get_attribute("style"))
                        .unwrap_or_default()
                        .split(';')
                        .filter_map(|declaration| declaration.split_once(':'))
                        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
                        .filter(|(name, _)| !name.is_empty())
                        .collect::<Vec<_>>();
                    if let Some(entry) = state
                        .style_declarations
                        .iter_mut()
                        .find(|(id, _)| *id == style)
                    {
                        entry.1 = declarations;
                    } else {
                        state.style_declarations.push((style, declarations));
                    }
                }
                object.map(Value::Object)
            }
            CLASS_NAME_SET => {
                let node = node_of(&state, this)?;
                // Native setters receive (property_name, assigned_value).
                let value = js_string(arg(1)?);
                let state = &mut *state;
                state
                    .document
                    .as_mut()?
                    .node_mut(node)
                    .as_element_mut()?
                    .set_attribute(Attribute::new("class", value), true);
                Some(Value::Undefined)
            }
            CLASS_LIST_GET => {
                let node = node_of(&state, this)?;
                let tokens = state
                    .document
                    .as_ref()?
                    .node(node)
                    .as_element()?
                    .get_attribute("class")
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                let handle = state.string_objects.pop()?;
                if let Some(entry) = state.string_lists.iter_mut().find(|(id, _)| *id == handle) {
                    entry.1 = tokens;
                } else {
                    state.string_lists.push((handle, tokens));
                }
                if !state.class_list_owners.iter().any(|(id, _)| *id == handle) {
                    state.class_list_owners.push((handle, node));
                } else if let Some(entry) = state
                    .class_list_owners
                    .iter_mut()
                    .find(|(id, _)| *id == handle)
                {
                    entry.1 = node;
                }
                Some(Value::Object(handle))
            }
            STRING_LIST_LENGTH => {
                let handle = handle(this)?;
                state
                    .string_lists
                    .iter()
                    .find(|(id, _)| *id == handle)
                    .map(|(_, tokens)| Value::Number(tokens.len() as f64))
            }
            STRING_LIST_ITEM_BASE..=STRING_LIST_ITEM_END => {
                let handle = handle(this)?;
                let index = (id - STRING_LIST_ITEM_BASE) as usize;
                state
                    .string_lists
                    .iter()
                    .find(|(id, _)| *id == handle)
                    .and_then(|(_, tokens)| tokens.get(index))
                    .map(|token| Value::String(token.clone()))
            }
            LIST_LENGTH_GET => {
                let handle = handle(this)?;
                state
                    .string_lists
                    .iter()
                    .find(|(id, _)| *id == handle)
                    .map(|(_, tokens)| Value::Number(tokens.len() as f64))
                    .or_else(|| {
                        state
                            .list_objects
                            .iter()
                            .find(|(id, _)| *id == handle)
                            .map(|(_, nodes)| Value::Number(nodes.len() as f64))
                    })
            }
            LIST_ITEM_GET_BASE..=LIST_ITEM_GET_END => {
                let handle = handle(this)?;
                let index = (id - LIST_ITEM_GET_BASE) as usize;
                let nodes = state
                    .list_objects
                    .iter()
                    .find(|(id, _)| *id == handle)
                    .map(|(_, nodes)| nodes.clone())?;
                let node = nodes.get(index).copied()?;
                object_of(&mut state, node).map(Value::Object)
            }
            DOCUMENT_WRITE | DOCUMENT_WRITELN => {
                let mut text = String::new();
                for value in args {
                    text.push_str(&value.to_js_string());
                }
                if id == DOCUMENT_WRITELN {
                    text.push('\n');
                }
                if !charge(&mut state, id, &text) {
                    return Some(Value::Undefined);
                }
                let body = state.document.as_ref().and_then(Document::body);
                let before = body.map(|node| children_of(&state, node));
                let options = parse_options(&state);
                if let Some(document) = state.document.as_mut() {
                    let violations =
                        megi_html::document_write_with_options(document, &text, false, &options);
                    if !violations.is_empty() {
                        state.warnings.push(violation_message(&violations));
                    }
                }
                if let Some((body, before)) = body.zip(before) {
                    state.child_list(body, before);
                }
                Some(Value::Undefined)
            }
            INNER_HTML_GET => state.document.as_ref().and_then(|document| {
                let body = document.body()?;
                Some(Value::String(document.text_content(body)))
            }),
            INNER_HTML_SET | OUTER_HTML_SET => {
                let node = node_of(&state, this)?;
                let text = js_string(arg(1)?);
                set_html(&mut state, node, &text, id);
                Some(Value::Undefined)
            }
            OBSERVER_REGISTER => {
                let observer = handle(arg(0)?)?;
                let observer_object = handle(arg(1)?)?;
                let callback = arg(2)?.clone();
                let index = state.observers.len();
                state.observers.push(NativeObserver {
                    targets: Vec::new(),
                    records: Vec::new(),
                    disconnected: false,
                    callback: Some(callback),
                    object: Some(observer_object),
                });
                state.observer_objects.push((observer, index));
                Some(Value::Number(index as f64))
            }
            OBSERVER_OBSERVE => {
                let index = index_of(&state, arg(0))?;
                let node = node_of(&state, arg(1)?)?;
                let boolean = |position: usize| {
                    matches!(arg(position), Some(Value::Bool(true)))
                        || matches!(arg(position), Some(Value::Number(n)) if *n != 0.0)
                };
                let target = ObserverTarget {
                    node,
                    child_list: boolean(2),
                    attributes: boolean(3) || boolean(4),
                    old_value: boolean(4),
                    subtree: boolean(5),
                };
                if let Some(observer) = state.observers.get_mut(index) {
                    observer.disconnected = false;
                    observer.targets.push(target);
                }
                Some(Value::Undefined)
            }
            OBSERVER_DISCONNECT => {
                if let Some(index) = index_of(&state, args.first().or(Some(this)))
                    && let Some(observer) = state.observers.get_mut(index)
                {
                    observer.disconnected = true;
                    observer.records.clear();
                }
                Some(Value::Undefined)
            }
            OBSERVER_TAKE => {
                let index = index_of(&state, args.first().or(Some(this)))?;
                let records = state
                    .observers
                    .get_mut(index)
                    .map(|observer| std::mem::take(&mut observer.records))?;
                Some(Value::Object(state.record_array(records)))
            }
            CREATE_ELEMENT | CREATE_TEXT_NODE => {
                let node = if id == CREATE_ELEMENT {
                    let name = js_string(arg(0)?).to_ascii_lowercase();
                    state
                        .document
                        .as_mut()?
                        .create_element(Namespace::Html, &name, vec![])
                } else {
                    let text = js_string(arg(0)?);
                    state.document.as_mut()?.create_text_node(&text)
                };
                object_of(&mut state, node).map(Value::Object)
            }
            APPEND_CHILD => {
                let parent = node_of(&state, this)?;
                let child = node_of(&state, arg(0)?)?;
                let before = children_of(&state, parent);
                if let Some(document) = state.document.as_mut() {
                    // WHATWG DOM §4.2.3: inserting a DocumentFragment moves its
                    // children instead of the fragment itself.
                    let children: Vec<NodeId> =
                        if matches!(document.node(child).kind, NodeKind::DocumentFragment) {
                            document.children(child).collect()
                        } else {
                            vec![child]
                        };
                    for node in children {
                        document.append_child(parent, node);
                    }
                }
                state.child_list(parent, before);
                Some(arg(0)?.clone())
            }
            // HTMLDialogElement.show()/showModal()/close() (#1546): the native
            // realm mutates the same document the renderer reads afterwards.
            SHOW_MODAL | SHOW_DIALOG => {
                let node = node_of(&state, this)?;
                set_attribute(&mut state, node, "open", "");
                if id == SHOW_MODAL {
                    set_attribute(&mut state, node, "data-megi-modal", "");
                }
                Some(Value::Undefined)
            }
            CLOSE_DIALOG => {
                let node = node_of(&state, this)?;
                if let Some(element) = state
                    .document
                    .as_mut()
                    .and_then(|document| document.try_node_mut(node))
                    .and_then(|node| node.as_element_mut())
                {
                    element.attributes.retain(|attribute| {
                        attribute.local_name != "open" && attribute.local_name != "data-megi-modal"
                    });
                }
                Some(Value::Undefined)
            }
            SET_ATTRIBUTE => {
                let node = node_of(&state, this)?;
                let name = js_string(arg(0)?).to_ascii_lowercase();
                let value = js_string(arg(1)?);
                set_attribute(&mut state, node, &name, &value);
                Some(Value::Undefined)
            }
            GET_ATTRIBUTE_NODE => {
                let node = node_of(&state, this)?;
                let name = js_string(arg(0)?).to_ascii_lowercase();
                let found = state
                    .document
                    .as_ref()
                    .and_then(|document| document.try_node(node))
                    .and_then(|node| node.as_element()?.get_attribute(&name))
                    .is_some();
                Some(if found {
                    Value::String(name)
                } else {
                    Value::Null
                })
            }
            REMOVE_ATTRIBUTE_NODE => {
                let node = node_of(&state, arg(0).unwrap_or(this))?;
                let name = js_string(arg(1)?).to_ascii_lowercase();
                remove_attribute(&mut state, node, &name);
                Some(Value::Undefined)
            }
            // CSSOM §6.6.1: CSSStyleDeclaration.getPropertyValue reads the
            // inline style attribute of the owning element.
            STYLE_GET_PROPERTY => {
                let style_handle = handle(this)?;
                let node = state
                    .style_objects
                    .iter()
                    .find(|(_, style)| *style == style_handle)
                    .and_then(|(node_handle, _)| {
                        state
                            .node_objects
                            .iter()
                            .find(|(id, _)| id == node_handle)
                            .map(|(_, node)| *node)
                    })?;
                let property = js_string(arg(0)?);
                let mut css_name = String::new();
                for (index, character) in property.chars().enumerate() {
                    if character.is_uppercase() && index > 0 {
                        css_name.push('-');
                    }
                    css_name.extend(character.to_lowercase());
                }
                let style = state
                    .document
                    .as_ref()?
                    .node(node)
                    .as_element()?
                    .get_attribute("style")
                    .unwrap_or_default()
                    .to_owned();
                let value = style
                    .split(';')
                    .filter_map(|declaration| declaration.split_once(':'))
                    .find(|(name, _)| name.trim() == css_name)
                    .map(|(_, value)| value.trim().to_owned())
                    .unwrap_or_default();
                Some(Value::String(value))
            }
            // WHATWG DOM §7.1: DOMTokenList add/remove/toggle/contains mutate
            // the element's class attribute and the cached token list.
            CLASS_LIST_OP => {
                let handle = handle(this)?;
                let node = state
                    .class_list_owners
                    .iter()
                    .find(|(id, _)| *id == handle)
                    .map(|(_, node)| *node)?;
                let operation = js_string(arg(0)?);
                let token = js_string(arg(1)?);
                let force = arg(2).map(Value::is_truthy);
                let current = state
                    .document
                    .as_ref()?
                    .node(node)
                    .as_element()?
                    .get_attribute("class")
                    .unwrap_or_default()
                    .to_owned();
                let mut tokens = current
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                let present = tokens.contains(&token);
                let result = match operation.as_str() {
                    "contains" => Value::Bool(present),
                    "remove" => {
                        tokens.retain(|existing| *existing != token);
                        Value::Undefined
                    }
                    "toggle" => {
                        let add = force.unwrap_or(!present);
                        if add && !present {
                            tokens.push(token);
                        } else if !add {
                            tokens.retain(|existing| *existing != token);
                        }
                        Value::Bool(add)
                    }
                    _ => {
                        if !present {
                            tokens.push(token);
                        }
                        Value::Undefined
                    }
                };
                let class = tokens.join(" ");
                set_attribute(&mut state, node, "class", &class);
                if let Some(entry) = state.string_lists.iter_mut().find(|(id, _)| *id == handle) {
                    entry.1 = tokens;
                }
                Some(result)
            }
            // WHATWG DOM §4.4: compareDocumentPosition returns the
            // DOCUMENT_POSITION_* bitmask for two nodes of the same tree.
            COMPARE_DOCUMENT_POSITION => {
                let node = node_of(&state, this)?;
                let other = node_of(&state, arg(0)?)?;
                Some(Value::Number(
                    state
                        .document
                        .as_ref()?
                        .compare_document_position(node, other) as f64,
                ))
            }
            // WHATWG DOM §4.9.4: matches(selector) tests the node against a
            // selector list (same engine as querySelector).
            MATCHES => {
                let node = node_of(&state, this)?;
                let selector = js_string(arg(0)?);
                Some(Value::Bool(megi_css::query::matches(
                    state.document.as_ref()?,
                    node,
                    &selector,
                )))
            }
            // WHATWG DOM §4.4: cloneNode(deep) copies the node (and subtree).
            CLONE_NODE => {
                let node = node_of(&state, this)?;
                let deep = arg(0).is_some_and(Value::is_truthy);
                let clone = state.document.as_mut()?.clone_node(node, deep)?;
                object_of(&mut state, clone).map(Value::Object)
            }
            // WHATWG DOM §6.4: DocumentFragment is a light-weight container.
            CREATE_DOCUMENT_FRAGMENT => {
                let node = state
                    .document
                    .as_mut()?
                    .create_node(NodeKind::DocumentFragment);
                object_of(&mut state, node).map(Value::Object)
            }
            INSERT_ADJACENT_HTML | INSERT_ADJACENT_TEXT => {
                let node = node_of(&state, this)?;
                let position = js_string(arg(0)?).to_ascii_lowercase();
                let (html, text_node) = if id == INSERT_ADJACENT_HTML {
                    (Some(js_string(arg(1)?)), None)
                } else {
                    let text = js_string(arg(1)?);
                    (
                        None,
                        state.document.as_mut().map(|d| d.create_text_node(&text)),
                    )
                };
                insert_adjacent(&mut state, node, &position, html.as_deref(), text_node);
                Some(Value::Undefined)
            }
            NODE_NORMALIZE | DOCUMENT_NORMALIZE => {
                let node = if id == DOCUMENT_NORMALIZE {
                    state.document.as_ref().and_then(Document::body)?
                } else {
                    node_of(&state, this)?
                };
                let before = children_of(&state, node);
                if let Some(document) = state.document.as_mut() {
                    document.normalize(node);
                }
                state.child_list(node, before);
                Some(Value::Undefined)
            }
            // WHATWG DOM §4.4: Node accessors shared by every wrapper.
            NODE_TYPE_GET => {
                let node = node_of(&state, this)?;
                let kind = &state.document.as_ref()?.node(node).kind;
                Some(Value::Number(match kind {
                    NodeKind::Element(_) => 1.0,
                    NodeKind::Text(_) => 3.0,
                    NodeKind::Comment(_) => 8.0,
                    NodeKind::Document => 9.0,
                    NodeKind::DocumentFragment => 11.0,
                    NodeKind::Doctype { .. } => 10.0,
                    NodeKind::ProcessingInstruction { .. } => 7.0,
                }))
            }
            TAG_NAME_GET => {
                let node = node_of(&state, this)?;
                state
                    .document
                    .as_ref()?
                    .node(node)
                    .as_element()
                    .map(|element| Value::String(element.tag_name()))
            }
            ID_GET => {
                let node = node_of(&state, this)?;
                Some(Value::String(
                    state
                        .document
                        .as_ref()?
                        .node(node)
                        .as_element()
                        .and_then(|element| element.get_attribute("id"))
                        .unwrap_or_default()
                        .to_owned(),
                ))
            }
            CLASS_NAME_GET => {
                let node = node_of(&state, this)?;
                Some(Value::String(
                    state
                        .document
                        .as_ref()?
                        .node(node)
                        .as_element()
                        .and_then(|element| element.get_attribute("class"))
                        .unwrap_or_default()
                        .to_owned(),
                ))
            }
            TEXT_CONTENT_GET => {
                let node = node_of(&state, this)?;
                let text = state.document.as_ref()?.text_content(node);
                Some(Value::String(text))
            }
            // WHATWG DOM §4.2.2: childNodes is a (snapshot) NodeList; the list
            // getters read the node ids stored in `list_objects`.
            CHILD_NODES_GET | CHILDREN_GET => {
                let node = node_of(&state, this)?;
                let document = state.document.as_ref()?;
                let nodes: Vec<NodeId> = if id == CHILDREN_GET {
                    document
                        .children(node)
                        .filter(|child| matches!(document.node(*child).kind, NodeKind::Element(_)))
                        .collect()
                } else {
                    document.children(node).collect()
                };
                let handle = state.spare_objects.pop()?;
                state.list_objects.push((handle, nodes));
                Some(Value::Object(handle))
            }
            NEXT_SIBLING_GET | PREVIOUS_SIBLING_GET => {
                let node = node_of(&state, this)?;
                let sibling = state.document.as_ref()?.try_node(node).and_then(|value| {
                    if id == NEXT_SIBLING_GET {
                        value.next_sibling
                    } else {
                        value.prev_sibling
                    }
                })?;
                object_of(&mut state, sibling).map(Value::Object)
            }
            LAST_CHILD_GET => {
                let node = node_of(&state, this)?;
                let child = state.document.as_ref()?.try_node(node)?.last_child?;
                object_of(&mut state, child).map(Value::Object)
            }
            // WHATWG DOM §4.2.2: element traversal mixes.
            PARENT_ELEMENT_GET => {
                let node = node_of(&state, this)?;
                let Some(parent) = state.document.as_ref()?.try_node(node)?.parent else {
                    return Some(Value::Null);
                };
                if matches!(
                    state.document.as_ref()?.node(parent).kind,
                    NodeKind::Element(_)
                ) {
                    object_of(&mut state, parent).map(Value::Object)
                } else {
                    Some(Value::Null)
                }
            }
            FIRST_ELEMENT_CHILD_GET
            | LAST_ELEMENT_CHILD_GET
            | NEXT_ELEMENT_SIBLING_GET
            | PREVIOUS_ELEMENT_SIBLING_GET => {
                let node = node_of(&state, this)?;
                let document = state.document.as_ref()?;
                let found = if id == FIRST_ELEMENT_CHILD_GET || id == LAST_ELEMENT_CHILD_GET {
                    let children: Vec<NodeId> = document.children(node).collect();
                    if id == FIRST_ELEMENT_CHILD_GET {
                        children.into_iter().find(|child| {
                            matches!(document.node(*child).kind, NodeKind::Element(_))
                        })
                    } else {
                        children.into_iter().rev().find(|child| {
                            matches!(document.node(*child).kind, NodeKind::Element(_))
                        })
                    }
                } else {
                    let mut sibling = if id == NEXT_ELEMENT_SIBLING_GET {
                        document.try_node(node)?.next_sibling
                    } else {
                        document.try_node(node)?.prev_sibling
                    };
                    while let Some(candidate) = sibling {
                        if matches!(document.node(candidate).kind, NodeKind::Element(_)) {
                            break;
                        }
                        let value = document.try_node(candidate)?;
                        sibling = if id == NEXT_ELEMENT_SIBLING_GET {
                            value.next_sibling
                        } else {
                            value.prev_sibling
                        };
                    }
                    sibling
                };
                match found {
                    Some(node) => object_of(&mut state, node).map(Value::Object),
                    None => Some(Value::Null),
                }
            }
            CHILD_ELEMENT_COUNT_GET => {
                let node = node_of(&state, this)?;
                let document = state.document.as_ref()?;
                let count = document
                    .children(node)
                    .filter(|child| matches!(document.node(*child).kind, NodeKind::Element(_)))
                    .count();
                Some(Value::Number(count as f64))
            }
            // WHATWG DOM §4.4: getRootNode(options), isSameNode(other),
            // contains(other), hasChildNodes().
            GET_ROOT_NODE => {
                let node = node_of(&state, this)?;
                let document = state.document.as_ref()?;
                let mut root = node;
                while let Some(parent) = document.try_node(root)?.parent {
                    root = parent;
                }
                if root == document.root() {
                    state.document_object.map(Value::Object)
                } else {
                    object_of(&mut state, root).map(Value::Object)
                }
            }
            IS_SAME_NODE => {
                let node = node_of(&state, this)?;
                Some(Value::Bool(node_of(&state, arg(0)?) == Some(node)))
            }
            CONTAINS => {
                let node = node_of(&state, this)?;
                let other = node_of(&state, arg(0)?)?;
                let document = state.document.as_ref()?;
                let mut current = Some(other);
                while let Some(candidate) = current {
                    if candidate == node {
                        return Some(Value::Bool(true));
                    }
                    current = document.try_node(candidate)?.parent;
                }
                Some(Value::Bool(false))
            }
            HAS_CHILD_NODES => {
                let node = node_of(&state, this)?;
                Some(Value::Bool(
                    state
                        .document
                        .as_ref()?
                        .try_node(node)?
                        .first_child
                        .is_some(),
                ))
            }
            ID_SET => {
                let node = node_of(&state, this)?;
                // Setters receive `(property_name, assigned_value)`.
                let value = js_string(arg(1)?);
                set_attribute(&mut state, node, "id", &value);
                Some(Value::Undefined)
            }
            FIRST_CHILD_GET => {
                let node = node_of(&state, this)?;
                let child = state.document.as_ref()?.try_node(node)?.first_child?;
                object_of(&mut state, child).map(Value::Object)
            }
            // WHATWG DOM §4.4: parent of a node. The parent of the document
            // element is the document itself, which the event path appends.
            988 => {
                let node = node_of(&state, this)?;
                let Some(parent) = state.document.as_ref()?.try_node(node)?.parent else {
                    return Some(Value::Null);
                };
                if parent == state.document.as_ref()?.root() {
                    return state.document_object.map(Value::Object);
                }
                object_of(&mut state, parent).map(Value::Object)
            }
            RECORD_TYPE..=RECORD_TYPE_END => {
                let object = handle(this)?;
                let (_, slot, index) = state
                    .record_owners
                    .iter()
                    .find(|(owner, _, _)| *owner == object)
                    .copied()?;
                let record = state.record_snapshots.get(slot)?.get(index)?.clone();
                let target = object_of(&mut state, record.target).map(Value::Object);
                Some(match id - RECORD_TYPE {
                    0 => Value::String(record.kind.into()),
                    1 => target.unwrap_or(Value::Null),
                    2 => record
                        .attribute_name
                        .map(Value::String)
                        .unwrap_or(Value::Null),
                    3 => record.old_value.map(Value::String).unwrap_or(Value::Null),
                    _ => Value::Null,
                })
            }
            RECORD_ARRAY_LENGTH => {
                let object = handle(this)?;
                let slot = state
                    .record_arrays
                    .iter()
                    .position(|array| *array == object)?;
                Some(Value::Number(
                    state.record_snapshots.get(slot).map_or(0, Vec::len) as f64,
                ))
            }
            RECORD_ARRAY_BASE..=RECORD_ARRAY_BASE_END => {
                let object = handle(this)?;
                let slot = state
                    .record_arrays
                    .iter()
                    .position(|array| *array == object)?;
                let index = (id - RECORD_ARRAY_BASE) as usize;
                let object = state.record_objects.get(slot * 8 + index).copied()?;
                if !state
                    .record_owners
                    .iter()
                    .any(|(owner, _, _)| *owner == object)
                {
                    state.record_owners.push((object, slot, index));
                }
                Some(Value::Object(object))
            }
            CURRENT_SCRIPT => {
                let id = state.current_script?;
                let handle = if let Some((handle, _)) =
                    state.node_objects.iter().find(|(_, node)| *node == id)
                {
                    *handle
                } else {
                    let handle = state.spare_objects.pop()?;
                    state.node_objects.push((handle, id));
                    handle
                };
                Some(Value::Object(handle))
            }
            _ => None,
        }
    }

    fn take_callbacks(&self) -> Vec<(Value, Vec<Value>)> {
        self.state
            .lock()
            .map(|mut state| std::mem::take(&mut state.pending_callbacks))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod native_state_tests {
    use super::*;

    #[test]
    fn rebind_document_moves_handles_to_the_new_arena() {
        let first = megi_html::parse_document("<html><body><p id='old'></p></body></html>", false);
        let second = megi_html::parse_document("<html><body><p id='new'></p></body></html>", false);
        let mut state = NativeRuntimeState {
            document_object: Some(1),
            body_object: Some(2),
            document_element_object: Some(3),
            ..NativeRuntimeState::default()
        };
        let old_node = first.get_element_by_id("old").expect("old element");
        state.id_objects.push(("old".into(), 4));
        state.node_objects.push((4, old_node));
        state.rebind_document(second.clone());
        assert!(!state.id_objects.iter().any(|(id, _)| id == "old"));
        let handle = state
            .id_objects
            .iter()
            .find(|(id, _)| id == "new")
            .map(|(_, handle)| *handle)
            .expect("new id handle");
        let node = state
            .node_objects
            .iter()
            .find(|(candidate, _)| *candidate == handle)
            .map(|(_, node)| *node)
            .expect("new node");
        assert_eq!(Some(node), second.get_element_by_id("new"));
    }
}
