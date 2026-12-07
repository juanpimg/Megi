//! DOM-bridge installation for [`super::DocumentRealm`].
//!
//! Wraps every element/text/comment below the document element in an owned JS
//! object (WHATWG DOM §4.4), pre-creates the pools the host callbacks draw from
//! (wrapper objects, live collections, style declarations), installs the
//! `document`/`window` globals (WHATWG HTML §7.2) and evaluates the JS prelude.
//! The realm's document is the authoritative copy: scripts mutate it through
//! the host and [`super::DocumentRealm::sync_document`] writes it back.

use std::sync::PoisonError;

use megi_core::{Document, NodeKind};
use megi_js_native::{Interpreter, JsError, Value};

use super::dom::{self, CollectionKind, CollectionSlot, StyleSlot};
use super::{
    BODY, CLEAR_TIMER, DocumentRealm, GET_BY_ID, NEXT_TIMER, PARENT_NODE, QUERY_SELECTOR,
    SCHEDULE_TIMER, TITLE_GET, TITLE_SET, bootstrap,
};

/// Pre-created wrapper objects available to `createElement`/`createTextNode`.
const WRAPPER_POOL: usize = 256;
/// Pre-created live collections (`childNodes`/`children` of accessed nodes).
const COLLECTION_POOL: usize = 64;
/// Pre-created inline-style declaration objects.
const STYLE_POOL: usize = 64;

fn install_accessors(interpreter: &mut Interpreter, object: u32) -> Result<(), JsError> {
    dom::install_node_accessors(interpreter, object)
}

/// Binds `realm` to `document`, with `url` exposed as `window.location.href`.
pub(super) fn install(
    realm: &mut DocumentRealm,
    document: &Document,
    url: &str,
) -> Result<bool, JsError> {
    let Some(root) = document.document_element() else {
        return Ok(false);
    };
    let mut wrappers = Vec::new();
    for node in document.descendants_inclusive(root) {
        let Some(value) = document.try_node(node) else {
            continue;
        };
        // Documents and doctypes are reached through `document`, every other
        // node kind gets a JS wrapper so childNodes/appendChild stay complete.
        if matches!(
            value.kind,
            NodeKind::Element(_) | NodeKind::Text(_) | NodeKind::Comment(_)
        ) {
            wrappers.push(node);
        }
    }
    let mut objects = Vec::with_capacity(wrappers.len());
    for _ in 0..wrappers.len() {
        objects.push(realm.interpreter.create_object());
    }
    let document_object = realm.interpreter.create_object();

    let mut spare_objects = Vec::with_capacity(WRAPPER_POOL);
    for _ in 0..WRAPPER_POOL {
        let object = realm.interpreter.create_object();
        install_accessors(&mut realm.interpreter, object)?;
        spare_objects.push(object);
    }
    let mut collections = Vec::with_capacity(COLLECTION_POOL);
    for _ in 0..COLLECTION_POOL {
        let object = realm.interpreter.create_object();
        dom::install_collection_accessors(&mut realm.interpreter, object)?;
        collections.push(CollectionSlot {
            object,
            source: None,
            kind: CollectionKind::ChildNodes,
        });
    }
    let collections_array = realm.interpreter.create_array(
        collections
            .iter()
            .map(|slot| Value::Object(slot.object))
            .collect(),
    );
    let mut styles = Vec::with_capacity(STYLE_POOL);
    for _ in 0..STYLE_POOL {
        let object = realm.interpreter.create_object();
        dom::install_style_accessors(&mut realm.interpreter, object)?;
        styles.push(StyleSlot {
            object,
            element: None,
        });
    }
    let styles_array = realm.interpreter.create_array(
        styles
            .iter()
            .map(|slot| Value::Object(slot.object))
            .collect(),
    );
    for object in &objects {
        install_accessors(&mut realm.interpreter, *object)?;
    }
    let nodes_array = realm.interpreter.create_array(
        objects
            .iter()
            .map(|object| Value::Object(*object))
            .collect(),
    );
    let location = realm.interpreter.create_object();
    realm
        .interpreter
        .set_property(location, "href", Value::String(url.to_owned()))?;

    {
        let mut state = realm.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.document = document.clone();
        state.wrappers = wrappers.clone();
        state.objects = objects.clone();
        state.document_object = document_object;
        state.spare_objects = spare_objects;
        state.nodes_array = nodes_array;
        state.nodes_array_len = state.objects.len();
        state.collections = collections;
        state.collection_cache.clear();
        state.styles = styles;
        state.style_cache.clear();
        state.url = url.to_owned();
    }
    realm.interpreter.set_host(Box::new(super::DomHost {
        state: std::sync::Arc::clone(&realm.state),
    }));
    for (name, id) in [
        ("__getElementById", GET_BY_ID),
        ("__body", BODY),
        ("__querySelector", QUERY_SELECTOR),
        ("__megi_createElement", dom::CREATE_ELEMENT),
        ("__megi_createTextNode", dom::CREATE_TEXT),
        ("__megi_appendChild", dom::APPEND_CHILD),
        ("__megi_insertBefore", dom::INSERT_BEFORE),
        ("__megi_removeChild", dom::REMOVE_CHILD),
        ("__megi_setAttribute", dom::SET_ATTRIBUTE),
        ("__megi_getAttribute", dom::GET_ATTRIBUTE),
        ("__megi_removeAttribute", dom::REMOVE_ATTRIBUTE),
        ("__megi_matches", dom::MATCHES),
        ("__megi_styleSet", dom::STYLE_SET_PROPERTY),
        ("__megi_styleGet", dom::STYLE_GET_PROPERTY),
        ("__megi_scheduleTimer", SCHEDULE_TIMER),
        ("__megi_clearTimer", CLEAR_TIMER),
        ("__megi_nextTimer", NEXT_TIMER),
    ] {
        realm.interpreter.define_native(name, id);
    }
    realm
        .interpreter
        .define_global_value("__megi_document_object", Value::Object(document_object));
    realm
        .interpreter
        .define_global_value("__megi_nodes", Value::Object(nodes_array));
    realm
        .interpreter
        .define_global_value("__megi_collections", Value::Object(collections_array));
    realm
        .interpreter
        .define_global_value("__megi_style_objects", Value::Object(styles_array));
    realm
        .interpreter
        .define_global_value("location", Value::Object(location));
    realm
        .interpreter
        .define_global_value("__megi_location", Value::Object(location));
    for (name, id) in [
        ("title", TITLE_GET),
        ("body", BODY),
        ("head", dom::HEAD),
        ("documentElement", dom::DOCUMENT_ELEMENT),
    ] {
        realm.interpreter.define_getter(document_object, name, id)?;
    }
    realm
        .interpreter
        .define_setter(document_object, "title", TITLE_SET)?;
    for object in &objects {
        realm
            .interpreter
            .define_getter(*object, "parentNode", PARENT_NODE)?;
    }
    realm
        .interpreter
        .eval(bootstrap::BOOTSTRAP, "<native-dom>")
        .map_err(|error| JsError::Runtime(format!("native DOM bootstrap: {error:?}")))?;
    bind_inline_handlers(realm, document, &wrappers);
    realm.bound = true;
    Ok(true)
}

/// Compiles `on<event>` content attributes into functions on their wrappers.
///
/// A malformed handler is skipped: one bad attribute must not break the realm.
fn bind_inline_handlers(
    realm: &mut DocumentRealm,
    document: &Document,
    wrappers: &[megi_core::NodeId],
) {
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
            let script = format!("__megi_nodes[{index}].{name} = function (event) {{\n{code}\n}};");
            // WHATWG HTML §8.1.8.1: handler content attributes are compiled as
            // function bodies; a syntax error leaves that handler unset.
            let _ = realm.interpreter.eval(&script, "<inline-handler>");
        }
    }
}

/// Registers wrappers for nodes created by native mutators (`innerHTML`, ...).
///
/// The host cannot allocate JS objects, so nodes produced inside one script
/// command are wrapped after it returns: `firstChild` on freshly parsed content
/// is only visible from the next command (documented limitation).
pub(super) fn resync(realm: &mut DocumentRealm) -> Result<(), JsError> {
    let missing = {
        let state = realm.state.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(root) = state.document.document_element() else {
            return Ok(());
        };
        let mut missing = Vec::new();
        for node in state.document.descendants_inclusive(root) {
            let Some(value) = state.document.try_node(node) else {
                continue;
            };
            if matches!(
                value.kind,
                NodeKind::Element(_) | NodeKind::Text(_) | NodeKind::Comment(_)
            ) && !state.wrappers.contains(&node)
            {
                missing.push(node);
            }
        }
        missing
    };
    for node in missing {
        let object = realm.interpreter.create_object();
        install_accessors(&mut realm.interpreter, object)?;
        let mut state = realm.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.wrappers.push(node);
        state.objects.push(object);
    }
    // Lazily wrapped nodes (firstChild after textContent, ...) were registered by
    // host callbacks but could not be published into `__megi_nodes`: do it here
    // and initialize their methods once.
    let (start, end, nodes_array) = {
        let state = realm.state.lock().unwrap_or_else(PoisonError::into_inner);
        (
            state.nodes_array_len,
            state.wrappers.len(),
            state.nodes_array,
        )
    };
    if end > start {
        let objects: Vec<u32> = {
            let state = realm.state.lock().unwrap_or_else(PoisonError::into_inner);
            (start..end).map(|index| state.objects[index]).collect()
        };
        for (offset, object) in objects.into_iter().enumerate() {
            realm.interpreter.set_property(
                nodes_array,
                &(start + offset).to_string(),
                Value::Object(object),
            )?;
        }
        realm
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .nodes_array_len = end;
        realm
            .interpreter
            .eval(
                &format!(
                    "for (var i = {start}; i < __megi_nodes.length; i++) {{ __megi_initNode(__megi_nodes[i]); }}"
                ),
                "<dom-resync>",
            )?;
    }
    Ok(())
}
