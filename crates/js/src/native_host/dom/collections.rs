//! Live `NodeList`/`HTMLCollection` callbacks (WHATWG DOM §6).
//!
//! Collections are pre-created objects with an index getter per position and a
//! `length` getter; the host resolves them against the arena on every read, so
//! they stay live across DOM mutations without the host allocating anything.

use megi_core::{Document, NodeId};
use megi_js_native::{Interpreter, JsError, Value};

use super::{CHILD_NODES, CHILDREN, handle, node_of};
use crate::native_host::RealmState;

/// Indexed getters installed on every collection object (`0..MAX`).
pub(super) const COLLECTION_INDEX_BASE: u32 = 300;
/// One `length` getter id shared by every collection.
pub(super) const COLLECTION_LENGTH: u32 = 136;
/// Number of indexed getters per collection (documented live-collection cap).
pub(super) const MAX_COLLECTION_ITEMS: usize = 256;

/// Kind of live collection behind a [`CollectionSlot`] (WHATWG DOM §6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CollectionKind {
    ChildNodes,
    Children,
}

/// One pre-created `NodeList`/`HTMLCollection` object and its current view.
pub(crate) struct CollectionSlot {
    pub(crate) object: u32,
    pub(crate) source: Option<NodeId>,
    pub(crate) kind: CollectionKind,
}

/// Installs `length` and the indexed getters of a live collection object.
pub(crate) fn install_accessors(interpreter: &mut Interpreter, object: u32) -> Result<(), JsError> {
    interpreter.define_getter(object, "length", COLLECTION_LENGTH)?;
    for index in 0..MAX_COLLECTION_ITEMS {
        interpreter.define_getter(
            object,
            &index.to_string(),
            COLLECTION_INDEX_BASE + index as u32,
        )?;
    }
    Ok(())
}

/// Direct children visible through `kind` (WHATWG DOM §6.2).
fn items(document: &Document, source: NodeId, kind: CollectionKind) -> Vec<NodeId> {
    document
        .children(source)
        .filter(|child| match kind {
            CollectionKind::ChildNodes => true,
            CollectionKind::Children => document
                .try_node(*child)
                .is_some_and(|node| node.as_element().is_some()),
        })
        .collect()
}

fn slot(state: &RealmState, object: u32) -> Option<&CollectionSlot> {
    state.collections.iter().find(|slot| slot.object == object)
}

/// Returns (assigning one on first access) the live collection for `kind`.
fn collection_for(state: &mut RealmState, this: &Value, kind: CollectionKind) -> Option<Value> {
    let node = node_of(state, this)?;
    if let Some((_, _, object)) = state
        .collection_cache
        .iter()
        .find(|(source, cached, _)| *source == node && *cached == kind)
    {
        return Some(Value::Object(*object));
    }
    let position = state
        .collections
        .iter()
        .position(|slot| slot.source.is_none())?;
    let slot = &mut state.collections[position];
    slot.source = Some(node);
    slot.kind = kind;
    let object = slot.object;
    state.collection_cache.push((node, kind, object));
    Some(Value::Object(object))
}

fn length(state: &RealmState, this: &Value) -> Option<Value> {
    let slot = slot(state, handle(this)?)?;
    let source = slot.source?;
    Some(Value::Number(
        items(&state.document, source, slot.kind).len() as f64,
    ))
}

fn index(state: &mut RealmState, index: u32, this: &Value) -> Option<Value> {
    let slot = slot(state, handle(this)?)?;
    let source = slot.source?;
    let kind = slot.kind;
    let node = *items(&state.document, source, kind).get(index as usize)?;
    state.wrap_node(node).map(Value::Object)
}

/// Dispatches the collection callbacks; `None` means "not a collection id".
pub(super) fn call(
    state: &mut RealmState,
    id: u32,
    this: &Value,
    _args: &[Value],
) -> Option<Value> {
    if (COLLECTION_INDEX_BASE..COLLECTION_INDEX_BASE + MAX_COLLECTION_ITEMS as u32).contains(&id) {
        return index(state, id - COLLECTION_INDEX_BASE, this);
    }
    match id {
        COLLECTION_LENGTH => length(state, this),
        CHILD_NODES => collection_for(state, this, CollectionKind::ChildNodes),
        CHILDREN => collection_for(state, this, CollectionKind::Children),
        _ => None,
    }
}
