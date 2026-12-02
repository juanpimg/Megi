//! CSSOM §6.1: `element.style` is a `CSSStyleDeclaration`.
//!
//! The declaration block is a Proxy (ECMA-262 §10.5) over a target object that carries the
//! interface members (`cssText`, `length`, `item`, `getPropertyValue`, `getPropertyPriority`,
//! `setProperty`, `removeProperty`) plus the hidden `__megi_node` slot. Boa 0.22 keeps
//! `InternalObjectMethods` crate-private, so a custom exotic object cannot be built: the
//! `get`/`set`/`has` traps are the only interception point for an arbitrary property name,
//! which is exactly what CSSOM §6.5 asks for:
//!
//! - §6.5.1 camel-cased attribute (`opacity`, `backgroundColor`, `cssFloat`),
//! - §6.5.2 webkit-cased attribute (`webkitMaskImage` ⇒ `-webkit-mask-image`),
//! - §6.5.3 dashed attribute (`background-color`, `-webkit-mask-image`),
//! - custom properties (`--x-gap`, case-sensitive).
//!
//! Every write rewrites the `style` content attribute (CSSOM §6.1 «update a style
//! attribute»), so the renderer re-cascades and the mutation reaches layout and paint.
//! Reads parse the attribute again, so `setAttribute('style', …)` is visible through the
//! same object without any mirror state.
//!
//! CSSOM §6.1 declares `getter CSSOMString item(unsigned long index)`, so the block is an
//! array-like and WebIDL §3.7.9 gives it `%Symbol.iterator%` = `%Array.prototype.values%`
//! (defined on the *target*: the proxy forwards symbol keys, and the values iterator then
//! reads `length` and the indices back through the `get` trap, so the spread yields the
//! live property *names*). It declares no `iterable<T>`, so `entries`/`keys`/`values`/
//! `forEach` stay absent, exactly as in a browser.
//!
//! Known deviations, by design in this pass: `Object.keys(style)` lists no indices
//! (enumerating indexed properties needs the `ownKeys`/`getOwnPropertyDescriptor` traps;
//! `for...in` and `Object.keys` under-report, iteration does not), `delete style.opacity`
//! is a no-op like in browsers, and property *values* are checked with the declaration
//! parser only — this engine has no per-property value grammar, so
//! `style.opacity = 'not-a-number'` is stored verbatim and simply has no effect when the
//! cascade reads it.

use super::style_attribute::*;
use super::*;
use boa_engine::object::builtins::JsProxy;
use boa_engine::property::PropertyKey;

/// Builds the `CSSStyleDeclaration` exposed as `element.style`.
pub(crate) fn style_object(context: &mut Context, handle: u32) -> JsResult<JsValue> {
    let methods: [(&str, usize, NativeFn); 5] = [
        ("item", 1, style_item),
        ("getPropertyValue", 1, style_get_property_value),
        ("getPropertyPriority", 1, style_get_property_priority),
        ("setProperty", 2, style_set_property),
        ("removeProperty", 1, style_remove_property),
    ];
    let css_text_get = accessor_fn(context, style_css_text_get);
    let css_text_set = accessor_fn(context, style_css_text_set);
    let length_get = accessor_fn(context, style_length_get);
    let mut init = ObjectInitializer::new(context);
    init.property(
        js_string!("__megi_node"),
        f64::from(handle),
        Attribute::default(),
    );
    init.accessor(
        js_string!("cssText"),
        Some(css_text_get),
        Some(css_text_set),
        Attribute::all(),
    );
    init.accessor(
        js_string!("length"),
        Some(length_get),
        None,
        Attribute::all(),
    );
    for (name, length, function) in methods {
        init.function(native(function), js_string!(name), length);
    }
    let target = init.build();
    define_iteration_methods(&target, IterationKind::Indexed, context)?;
    let fallback = target.clone();
    Ok(JsProxy::builder(target)
        .get(style_proxy_get)
        .set(style_proxy_set)
        .has(style_proxy_has)
        .build(context)
        .map_or_else(|_| JsValue::from(fallback), JsValue::from))
}

/// Resolves the inline-style node from a `style` object receiver.
pub(crate) fn style_node(this: &JsValue, context: &mut Context) -> JsResult<NodeId> {
    let object = this
        .as_object()
        .ok_or_else(|| js_error("style receiver is not an object"))?;
    node_of(&object, context)
}

fn node_of(object: &JsObject, context: &mut Context) -> JsResult<NodeId> {
    let handle = object
        .get(js_string!("__megi_node"), context)
        .map_err(|error| js_error(error.to_string()))?
        .as_number()
        .filter(|number| *number >= 0.0)
        .map(|number| number as u32)
        .ok_or_else(|| js_error("style receiver is not an element"))?;
    with_context_host(context, |host| host.node_for_handle(handle))
        .ok_or_else(|| js_error("no active JavaScript host"))?
        .map_err(js_error)
}

// ---------------------------------------------------------------------------
// Traps (ECMA-262 §10.5.8 get, §10.5.9 set, §10.5.7 has)
// ---------------------------------------------------------------------------

fn style_proxy_get(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let target = trap_target(args)?;
    let key = trap_key(args.get(1), context)?;
    if target.has_property(key.property.clone(), context)? {
        return target.get(key.property, context);
    }
    let Some(name) = key.name else {
        return Ok(JsValue::undefined());
    };
    let node = node_of(&target, context)?;
    if let Some(index) = array_index(&name) {
        let declaration = with_context_host(context, |host| {
            inline_declarations(&host.document, node)
                .into_iter()
                .nth(index as usize)
                .map(|declaration| declaration.name)
        })
        .flatten()
        .unwrap_or_default();
        return Ok(JsValue::from(js_string!(declaration)));
    }
    Ok(match css_property_name(&name) {
        Some(property) => {
            let value = with_context_host(context, |host| {
                inline_style_value(&host.document, node, &property)
            })
            .flatten()
            .unwrap_or_default();
            JsValue::from(js_string!(value))
        }
        None => JsValue::undefined(),
    })
}

fn style_proxy_set(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let target = trap_target(args)?;
    let key = trap_key(args.get(1), context)?;
    let value = args.get(2).cloned().unwrap_or_else(JsValue::undefined);
    if target.has_property(key.property.clone(), context)? {
        // Members keep their own semantics: `cssText` has a setter, `length` does not.
        return target
            .set(key.property, value, true, context)
            .map(JsValue::from);
    }
    let Some(name) = key.name else {
        return Ok(JsValue::from(false));
    };
    if array_index(&name).is_some() {
        // CSSOM §6.1 has no indexed setter: `style[0] = …` is accepted and ignored.
        return Ok(JsValue::from(true));
    }
    let Some(property) = css_property_name(&name) else {
        target.set(key.property, value, true, context)?;
        return Ok(JsValue::from(true));
    };
    let node = node_of(&target, context)?;
    let text = value.to_string(context)?.to_std_string_escaped();
    write_property(node, &property, &text, false, context)?;
    Ok(JsValue::from(true))
}

fn style_proxy_has(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let target = trap_target(args)?;
    let key = trap_key(args.get(1), context)?;
    if target.has_property(key.property, context)? {
        return Ok(JsValue::from(true));
    }
    let Some(name) = key.name else {
        return Ok(JsValue::from(false));
    };
    if let Some(index) = array_index(&name) {
        let node = node_of(&target, context)?;
        let present = with_context_host(context, |host| {
            inline_declarations(&host.document, node).len() > index as usize
        })
        .unwrap_or(false);
        return Ok(JsValue::from(present));
    }
    Ok(JsValue::from(css_property_name(&name).is_some()))
}

/// First argument of every proxy trap: the target object.
fn trap_target(args: &[JsValue]) -> JsResult<JsObject> {
    args.first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| js_error("style receiver is not an object"))
}

struct TrapKey {
    property: PropertyKey,
    /// `None` for symbol keys, which never name a CSS property.
    name: Option<String>,
}

fn trap_key(value: Option<&JsValue>, context: &mut Context) -> JsResult<TrapKey> {
    let value = value.cloned().unwrap_or_else(JsValue::undefined);
    if let Some(symbol) = value.as_symbol() {
        return Ok(TrapKey {
            property: PropertyKey::from(symbol.clone()),
            name: None,
        });
    }
    let name = value
        .to_string(context)
        .map(|text| text.to_std_string_escaped())
        .map_err(|error| js_error(error.to_string()))?;
    Ok(TrapKey {
        property: PropertyKey::from(js_string!(name.as_str())),
        name: Some(name),
    })
}

// ---------------------------------------------------------------------------
// Name mapping (CSSOM §6.5)
// ---------------------------------------------------------------------------

/// Maps the attribute a property is reached by (CSSOM §6.5.1–§6.5.3) to its CSS name.
pub(crate) fn css_property_name(attribute: &str) -> Option<String> {
    if attribute.is_empty() {
        return None;
    }
    // §6.5.3 dashed attribute and custom properties: already a CSS name.
    if attribute.starts_with("--") || attribute.chars().all(|ch| !ch.is_ascii_uppercase()) {
        return Some(attribute.to_string());
    }
    // §6.5.1: `cssFloat` is the one attribute that does not map mechanically.
    if attribute == "cssFloat" {
        return Some("float".to_string());
    }
    // §6.5.1: an uppercase ASCII letter becomes `-` plus its lowercase form.
    let mut name = String::with_capacity(attribute.len() + 4);
    for ch in attribute.chars() {
        if ch.is_ascii_uppercase() {
            name.push('-');
            name.push(ch.to_ascii_lowercase());
        } else {
            name.push(ch);
        }
    }
    // §6.5.2 webkit-cased attribute: `webkitMaskImage` ⇒ `-webkit-mask-image`.
    if let Some(rest) = name.strip_prefix("webkit-") {
        name = format!("-webkit-{rest}");
    }
    Some(name)
}

/// Canonical array index (ECMA-262 §7.1.21), so `style['0']` is the indexed getter.
fn array_index(name: &str) -> Option<u32> {
    if name.is_empty() || name.len() > 10 || (name.len() > 1 && name.starts_with('0')) {
        return None;
    }
    if !name.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let index: u32 = name.parse().ok()?;
    (index.to_string() == name).then_some(index)
}

fn write_property(
    node: NodeId,
    property: &str,
    value: &str,
    important: bool,
    context: &mut Context,
) -> JsResult<()> {
    match with_context_host(context, |host| {
        set_inline_style(&mut host.document, node, property, value, important)
    }) {
        Some(Ok(())) => Ok(()),
        Some(Err(message)) => Err(js_error(message)),
        None => Err(js_error("no active JavaScript host")),
    }
}

// ---------------------------------------------------------------------------
// Members (CSSOM §6.1)
// ---------------------------------------------------------------------------

pub(crate) fn style_css_text_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node = style_node(this, context)?;
    let text = with_context_host(context, |host| {
        serialize_declarations(&inline_declarations(&host.document, node))
    })
    .unwrap_or_default();
    Ok(JsValue::from(js_string!(text)))
}

pub(crate) fn style_css_text_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node = style_node(this, context)?;
    let text = arg_string(args, 0, context)?;
    let declarations = megi_css::parser::parse_list_of_declarations(&text);
    match with_context_host(context, |host| {
        write_inline_declarations(&mut host.document, node, &declarations)
    }) {
        Some(Ok(())) => Ok(JsValue::undefined()),
        Some(Err(message)) => Err(js_error(message)),
        None => Err(js_error("no active JavaScript host")),
    }
}

pub(crate) fn style_length_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node = style_node(this, context)?;
    let length = with_context_host(context, |host| {
        inline_declarations(&host.document, node).len()
    })
    .unwrap_or(0);
    Ok(JsValue::from(length as f64))
}

pub(crate) fn style_get_property_value(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node = style_node(this, context)?;
    let value = property_argument(args, 0, context)?
        .and_then(|property| {
            with_context_host(context, |host| {
                inline_style_value(&host.document, node, &property)
            })
            .flatten()
        })
        .unwrap_or_default();
    Ok(JsValue::from(js_string!(value)))
}

pub(crate) fn style_get_property_priority(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node = style_node(this, context)?;
    let priority = property_argument(args, 0, context)?
        .and_then(|property| {
            with_context_host(context, |host| {
                inline_declarations(&host.document, node)
                    .into_iter()
                    .find(|declaration| same_property(&declaration.name, &property))
                    .filter(|declaration| declaration.important)
                    .map(|_| "important".to_string())
            })
            .flatten()
        })
        .unwrap_or_default();
    Ok(JsValue::from(js_string!(priority)))
}

pub(crate) fn style_set_property(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node = style_node(this, context)?;
    let Some(property) = property_argument(args, 0, context)? else {
        return Ok(JsValue::undefined());
    };
    let value = arg_string(args, 1, context)?;
    // CSSOM §6.1 step 5: only `important` (ASCII case-insensitive) sets the priority.
    let important = match optional_string(args, 2, context)?.unwrap_or_default() {
        priority if priority.is_empty() => false,
        priority if priority.eq_ignore_ascii_case("important") => true,
        _ => return Ok(JsValue::undefined()),
    };
    write_property(node, &property, &value, important, context)?;
    Ok(JsValue::undefined())
}

pub(crate) fn style_remove_property(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node = style_node(this, context)?;
    let Some(property) = property_argument(args, 0, context)? else {
        return Ok(JsValue::from(js_string!("")));
    };
    let previous = with_context_host(context, |host| {
        let previous = inline_style_value(&host.document, node, &property).unwrap_or_default();
        let _ = remove_inline_style(&mut host.document, node, &property);
        previous
    })
    .unwrap_or_default();
    Ok(JsValue::from(js_string!(previous)))
}

pub(crate) fn style_item(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node = style_node(this, context)?;
    let index = crate::events::webidl_uint32_index(args, context);
    let name = with_context_host(context, |host| {
        inline_declarations(&host.document, node)
            .into_iter()
            .nth(index)
            .map(|declaration| declaration.name)
    })
    .flatten()
    .unwrap_or_default();
    Ok(JsValue::from(js_string!(name)))
}

/// First argument of the property methods, mapped to its CSS name.
fn property_argument(
    args: &[JsValue],
    index: usize,
    context: &mut Context,
) -> JsResult<Option<String>> {
    let attribute = arg_string(args, index, context)?;
    if args.get(index).is_none_or(JsValue::is_undefined) {
        return Ok(None);
    }
    Ok(css_property_name(&attribute))
}

fn optional_string(
    args: &[JsValue],
    index: usize,
    context: &mut Context,
) -> JsResult<Option<String>> {
    match args.get(index) {
        None => Ok(None),
        Some(value) if value.is_undefined() => Ok(None),
        Some(_) => arg_string(args, index, context).map(Some),
    }
}
