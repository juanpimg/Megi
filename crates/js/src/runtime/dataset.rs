//! WHATWG HTML §3.2.6.6 (`DOMStringMap`): the live view of an element's `data-*`
//! attributes that `element.dataset` returns.
//!
//! The map is a Proxy (ECMA-262 §10.5) over a target object that carries only the
//! element handle. Boa 0.22 keeps `InternalObjectMethods` crate-private, so an exotic
//! object cannot be built directly and a Proxy is the sanctioned way to run code on
//! `get`, `set`, `delete`, `in` and `Object.keys` (the same technique `element.style`
//! uses). Every access re-reads the attribute list, so the map is live in both
//! directions: `el.dataset.x = "1"` writes `data-x`, and `el.setAttribute("data-y", …)`
//! is immediately visible as `el.dataset.y`.

use boa_engine::{
    Context, JsResult, JsValue, js_string,
    object::{
        JsObject,
        builtins::{JsArray, JsProxy},
    },
    property::Attribute,
};

use super::*;

/// Handle field of the target object; the traps resolve it back to a node.
const NODE_FIELD: &str = "__megi_node";

/// Builds the live `DOMStringMap` for `node_id`.
pub(crate) fn dataset_object(handle: u32, context: &mut Context) -> JsResult<JsValue> {
    let mut init = boa_engine::object::ObjectInitializer::new(context);
    init.property(js_string!(NODE_FIELD), f64::from(handle), Attribute::all());
    let target = init.build();
    Ok(JsProxy::builder(target)
        .get(dataset_get)
        .set(dataset_set)
        .delete_property(dataset_delete)
        .has(dataset_has)
        .own_keys(dataset_own_keys)
        .get_own_property_descriptor(dataset_get_own_property)
        .build(context)
        .map_or_else(|_| JsValue::undefined(), JsValue::from))
}

// ---------------------------------------------------------------------------
// Name mapping (HTML §3.2.6.6, steps 1-3)
// ---------------------------------------------------------------------------

/// `data-foo-bar` → `fooBar`. Returns `None` for names that are not `data-*` or whose
/// tail is empty, which are exactly the attributes the map does not expose.
pub(crate) fn map_key_from_attribute(name: &str) -> Option<String> {
    let tail = name.strip_prefix("data-")?;
    if tail.is_empty() {
        return None;
    }
    let mut key = String::with_capacity(tail.len());
    let mut chars = tail.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '-' {
            // A trailing dash or a dash before a digit keeps the dash: only a dash that
            // introduces an ASCII lower alpha letter is folded into the camel case.
            match chars.peek() {
                Some(next) if next.is_ascii_lowercase() => {
                    let next = chars.next().expect("peeked lowercase ASCII letter");
                    key.push(next.to_ascii_uppercase());
                }
                _ => key.push('-'),
            }
            continue;
        }
        key.push(ch);
    }
    Some(key)
}

/// `fooBar` → `data-foo-bar`. `None` when the name is not a legal key: the spec rejects a
/// name that starts with `data-` or that carries a dash followed by an ASCII lower alpha
/// letter, because those could never round-trip through the mapping above.
pub(crate) fn attribute_from_map_key(key: &str) -> Option<String> {
    if key.starts_with("data-") {
        return None;
    }
    let mut name = String::from("data-");
    let mut chars = key.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '-' {
            match chars.peek() {
                Some(next) if next.is_ascii_lowercase() => return None,
                _ => {}
            }
            name.push('-');
            continue;
        }
        if ch.is_ascii_uppercase() {
            name.push('-');
            name.push(ch.to_ascii_lowercase());
            continue;
        }
        name.push(ch);
    }
    Some(name)
}

// ---------------------------------------------------------------------------
// Traps (ECMA-262 §10.5: get, set, deleteProperty, has, ownKeys, getOwnPropertyDescriptor)
// ---------------------------------------------------------------------------

fn dataset_get(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let target = trap_target(args)?;
    let Some(key) = trap_key(args.get(1).cloned(), context)? else {
        return Ok(JsValue::undefined());
    };
    let Some(name) = attribute_from_map_key(&key) else {
        return Ok(JsValue::undefined());
    };
    Ok(match attribute_value(&target, &name, context) {
        Some(value) => JsValue::from(js_string!(value)),
        None => JsValue::undefined(),
    })
}

fn dataset_set(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let target = trap_target(args)?;
    let Some(key) = trap_key(args.get(1).cloned(), context)? else {
        return Ok(JsValue::from(false));
    };
    let value = args.get(2).cloned().unwrap_or_else(JsValue::undefined);
    let text = value
        .to_string(context)
        .map(|text| text.to_std_string_escaped())
        .map_err(|error| js_error(error.to_string()))?;
    match attribute_from_map_key(&key) {
        // HTML §3.2.6.6 step 2 of the setter: a name that cannot be a `data-*` attribute
        // is accepted and ignored, not reported.
        None => Ok(JsValue::from(true)),
        Some(name) => {
            let Some(wrapper) = wrapper_for(&target, context)? else {
                return Ok(JsValue::from(true));
            };
            node_set_attribute(
                &wrapper,
                &[
                    JsValue::from(js_string!(name)),
                    JsValue::from(js_string!(text)),
                ],
                context,
            )?;
            Ok(JsValue::from(true))
        }
    }
}

fn dataset_delete(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let target = trap_target(args)?;
    let Some(key) = trap_key(args.get(1).cloned(), context)? else {
        return Ok(JsValue::from(true));
    };
    let Some(name) = attribute_from_map_key(&key) else {
        return Ok(JsValue::from(true));
    };
    if let Some(wrapper) = wrapper_for(&target, context)? {
        node_remove_attribute(&wrapper, &[JsValue::from(js_string!(name))], context)?;
    }
    Ok(JsValue::from(true))
}

fn dataset_has(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let target = trap_target(args)?;
    let Some(key) = trap_key(args.get(1).cloned(), context)? else {
        return Ok(JsValue::from(false));
    };
    let Some(name) = attribute_from_map_key(&key) else {
        return Ok(JsValue::from(false));
    };
    Ok(JsValue::from(
        attribute_value(&target, &name, context).is_some(),
    ))
}

fn dataset_own_keys(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let target = trap_target(args)?;
    let keys: Vec<JsValue> = map_keys(&target, context)
        .into_iter()
        .map(|key| JsValue::from(js_string!(key)))
        .collect();
    Ok(JsArray::from_iter(keys, context).into())
}

fn dataset_get_own_property(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let target = trap_target(args)?;
    let Some(key) = trap_key(args.get(1).cloned(), context)? else {
        return Ok(JsValue::undefined());
    };
    let Some(name) = attribute_from_map_key(&key) else {
        return Ok(JsValue::undefined());
    };
    let Some(value) = attribute_value(&target, &name, context) else {
        return Ok(JsValue::undefined());
    };
    let mut init = boa_engine::object::ObjectInitializer::new(context);
    init.property(js_string!("value"), js_string!(value), Attribute::all());
    init.property(js_string!("writable"), true, Attribute::all());
    init.property(js_string!("enumerable"), true, Attribute::all());
    init.property(js_string!("configurable"), true, Attribute::all());
    Ok(JsValue::from(init.build()))
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn trap_target(args: &[JsValue]) -> JsResult<JsObject> {
    args.first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| js_error("dataset receiver is not an object"))
}

/// `None` for symbol keys: symbols never name a `data-*` attribute.
fn trap_key(value: Option<JsValue>, context: &mut Context) -> JsResult<Option<String>> {
    let value = value.unwrap_or_else(JsValue::undefined);
    if value.as_symbol().is_some() {
        return Ok(None);
    }
    let name = value
        .to_string(context)
        .map(|text| text.to_std_string_escaped())
        .map_err(|error| js_error(error.to_string()))?;
    Ok(Some(name))
}

fn node_of(target: &JsObject, context: &mut Context) -> Option<u32> {
    target
        .get(js_string!(NODE_FIELD), context)
        .ok()
        .and_then(|value| value.as_number())
        .filter(|number| *number >= 0.0)
        .map(|number| number as u32)
}

fn wrapper_for(target: &JsObject, context: &mut Context) -> JsResult<Option<JsValue>> {
    let Some(handle) = node_of(target, context) else {
        return Ok(None);
    };
    let node_id = with_context_host(context, |host| host.node_for_handle(handle))
        .ok_or_else(|| js_error("no active JavaScript host"))?;
    let Ok(node_id) = node_id else {
        return Ok(None);
    };
    Ok(Some(wrap_node(context, node_id)?))
}

fn attribute_value(target: &JsObject, name: &str, context: &mut Context) -> Option<String> {
    let handle = node_of(target, context)?;
    with_context_host(context, |host| {
        let node_id = host.node_for_handle(handle).ok()?;
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .and_then(|element| element.get_attribute(name).map(str::to_owned))
    })
    .flatten()
}

fn map_keys(target: &JsObject, context: &mut Context) -> Vec<String> {
    let Some(handle) = node_of(target, context) else {
        return Vec::new();
    };
    with_context_host(context, |host| {
        let Some(Ok(node_id)) = Some(host.node_for_handle(handle)) else {
            return Vec::new();
        };
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .map(|element| {
                element
                    .attributes
                    .iter()
                    .filter_map(|attribute| map_key_from_attribute(&attribute.local_name))
                    .collect()
            })
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

fn js_error(message: impl Into<String>) -> boa_engine::JsError {
    boa_engine::JsError::from(boa_engine::JsNativeError::typ().with_message(message.into()))
}
