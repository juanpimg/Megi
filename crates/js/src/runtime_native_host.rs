// ARCH-EXCEPTION(#1189): the native observer bridge is kept as one cohesive state machine;
// plan: split observer and DOM halves into submodules in the engine-native follow-up #1189.

//! Native-engine host for the number/DOM subset used by `engine-native`.
//!
//! Host callbacks are `Send + Sync`; the mutable realm state lives behind a
//! mutex. `JsRuntime::eval` copies the document in before evaluation and
//! mirrors writes back to the Boa-side host afterwards.

use std::sync::{Arc, Mutex};

use megi_core::{Attribute, Document, Namespace, NodeId};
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
const INSERT_ADJACENT_HTML: u32 = 416;
const INSERT_ADJACENT_TEXT: u32 = 417;
const NODE_NORMALIZE: u32 = 418;
const DOCUMENT_NORMALIZE: u32 = 419;
const OUTER_HTML_SET: u32 = 421;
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
}

#[derive(Default)]
pub(crate) struct NativeRuntimeState {
    pub document: Option<Document>,
    pub write_bytes: usize,
    pub max_write_bytes: usize,
    pub max_write_nodes: usize,
    pub write_warned: bool,
    pub warnings: Vec<String>,
    /// JS object handle -> arena node id.
    pub node_objects: Vec<(u32, NodeId)>,
    /// Pre-created JS objects handed out by `createElement`/`createTextNode`.
    pub spare_objects: Vec<u32>,
    pub observers: Vec<NativeObserver>,
    /// Observer object handle -> registration index.
    pub observer_objects: Vec<(u32, usize)>,
    /// Record queue slot -> snapshot delivered through `takeRecords()`.
    pub record_snapshots: Vec<Vec<NativeRecord>>,
    /// Record object handle -> (snapshot slot, record index).
    pub record_owners: Vec<(u32, usize, usize)>,
    pub record_arrays: Vec<u32>,
    pub record_objects: Vec<u32>,
    pub next_snapshot: usize,
    /// Once a realm needs Boa (workers, uncaught errors), stay in that realm.
    pub force_boa: bool,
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
                let index = state.observers.len();
                state.observers.push(NativeObserver {
                    targets: Vec::new(),
                    records: Vec::new(),
                    disconnected: false,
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
                    document.append_child(parent, child);
                }
                state.child_list(parent, before);
                Some(arg(0)?.clone())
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
            FIRST_CHILD_GET => {
                let node = node_of(&state, this)?;
                let child = state.document.as_ref()?.try_node(node)?.first_child?;
                object_of(&mut state, child).map(Value::Object)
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
            _ => None,
        }
    }
}
