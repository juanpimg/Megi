use super::*;
use crate::runtime::{IterationKind, define_iteration_methods};
use boa_engine::object::builtins::JsProxy;
use boa_engine::property::PropertyKey;

/// The resolved property list of one element: the engine's computed-style provider when one
/// is installed, otherwise — with no cascade available in the bare JS runtime — the inline
/// `style` declarations, which is what `getComputedStyle()` degrades to there.
///
/// CSSOM §6.6.1 models a *resolved* declaration, so the provider's list is authoritative and
/// is not merged with anything. HTML §7.4.2 (`innerText`) reads the same list to answer
/// «is this box rendered», so both consumers share one definition of «computed style».
pub(crate) fn computed_pairs_for_node(
    node_id: NodeId,
    context: &mut Context,
) -> Vec<(String, String)> {
    // Clone the Arc from the immutable provider slot. Providers are `'static +
    // Send + Sync` closures with no `&mut Context`, so they cannot re-enter
    // this realm; calling under a short shared borrow is safe and avoids an
    // O(arena) deep clone of the document on every call.
    let provider = provider_or_mirror(
        context,
        |slot| slot.computed_style.clone(),
        |host| host.computed_style_provider.clone(),
    );
    match provider {
        Some(provider) => {
            let mut pairs = host_ref(context)
                .map(|host| provider(&host.document, node_id))
                .unwrap_or_default();
            resolve_used_box(&mut pairs, node_id, context);
            pairs
        }
        None => {
            // Fallback reads the inline `style` attribute with its own short borrow.
            host_ref(context)
                .map(|host| {
                    host.document
                        .try_node(node_id)
                        .and_then(|node| node.as_element())
                        .and_then(|element| element.get_attribute("style"))
                        .map(|style| {
                            megi_css::parser::parse_list_of_declarations(style)
                                .into_iter()
                                .map(|declaration| (declaration.name, declaration.raw_value))
                                .collect()
                        })
                        .unwrap_or_default()
                })
                .unwrap_or_default()
        }
    }
}

/// CSSOM §6.6.1 resolves `width`/`height` to used values, so `auto` must never come out
/// of `getComputedStyle()`. Frameworks branch on the number they read here — DataTables
/// builds its `<colgroup>` widths from it, and a page that reads the keyword measures
/// nothing.
fn resolve_used_box(pairs: &mut [(String, String)], node_id: NodeId, context: &mut Context) {
    let needs_used = |pairs: &[(String, String)]| {
        pairs.iter().any(|(name, value)| {
            matches!(name.as_str(), "width" | "height") && (value == "auto" || value.is_empty())
        })
    };
    if !needs_used(pairs) {
        return;
    }
    let Some(rect) = crate::runtime::node_rect(context, node_id) else {
        return;
    };
    for (name, value) in pairs.iter_mut() {
        if value != "auto" && !value.is_empty() {
            continue;
        }
        match name.as_str() {
            "width" => *value = format!("{}px", rect.content_box.2),
            "height" => *value = format!("{}px", rect.content_box.3),
            _ => {}
        }
    }
}

/// CSSOM §7.2 (`getComputedStyle()`) returns a `CSSStyleDeclaration` (§6.6.1), so the
/// resolved block is the same array-like as `element.style`: the indexed getter yields the
/// *property names* and WebIDL §3.7.9 therefore gives it `%Symbol.iterator%` over
/// `%Array.prototype.values%` — no `iterable<T>` in the IDL, so no `entries`/`keys`/
/// `values`/`forEach`. The engine models it as a plain platform object (the names are
/// copied out of the provider at call time), which keeps the snapshot semantics of
/// §6.6.1 «computed» declaration blocks.
pub(crate) fn get_computed_style(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node = args
        .first()
        .and_then(|value| value.as_object())
        .and_then(|object| {
            prop(&object, "__megi_node", context)
                .ok()
                .and_then(|value| value.as_number())
                .map(|value| value as u32)
        })
        .ok_or_else(|| js_error("getComputedStyle expects an element"))?;
    let node_id = node_id_of(context, node)?;
    let pairs = computed_pairs_for_node(node_id, context);
    let getter = accessor_fn(context, computed_get_property);
    let setter = accessor_fn(context, computed_set_property);
    let item = accessor_fn(context, computed_item);
    let names = JsArray::from_iter([], context);
    for (name, _value) in &pairs {
        let _ = names.push(js_string!(name.clone()), context);
    }
    let mut init = ObjectInitializer::new(context);
    // CSSOM §6.6.1: the resolved declaration's enumerated properties are the CSS properties
    // ("supported property indices … the list of CSS properties"). The engine's bookkeeping
    // slots and the interface members `length`/`cssText` therefore stay non-enumerable, so
    // `Object.keys(getComputedStyle(el))` never leaks them to feature-detecting script.
    init.property(js_string!("__megi_computed"), true, Attribute::READONLY)
        .property(
            js_string!("__megi_computed_names"),
            JsValue::from(names),
            Attribute::READONLY,
        );
    for (name, value) in &pairs {
        init.property(
            js_string!(name.clone()),
            js_string!(value.clone()),
            Attribute::all(),
        );
    }
    init.property(
        js_string!("length"),
        f64::from(pairs.len() as u32),
        Attribute::READONLY,
    )
    .function(
        NativeFunction::from_fn_ptr(computed_get_property),
        js_string!("getPropertyValue"),
        1,
    )
    .function(
        NativeFunction::from_fn_ptr(computed_set_property),
        js_string!("setProperty"),
        2,
    )
    .function(
        NativeFunction::from_fn_ptr(computed_item),
        js_string!("item"),
        1,
    );
    let css_text = pairs
        .iter()
        .map(|(name, value)| format!("{name}: {value};"))
        .collect::<Vec<_>>()
        .join(" ");
    init.property(
        js_string!("cssText"),
        js_string!(css_text),
        Attribute::READONLY,
    );
    for (index, (name, _value)) in pairs.iter().enumerate() {
        init.property(
            js_string!(index.to_string()),
            js_string!(name.clone()),
            Attribute::all(),
        );
    }
    let _ = (getter, setter, item);
    let declaration = init.build();
    define_iteration_methods(&declaration, IterationKind::Indexed, context)?;
    // CSSOM §6.5.1: a CSS property is reachable through its dashed attribute *and* through
    // the camel-cased one, but only the dashed name is an own property (that is what the
    // declaration enumerates). The alias is resolved on read, so `cs.backgroundColor` answers
    // like `cs.getPropertyValue('background-color')` for every provider-supplied property.
    let fallback = declaration.clone();
    Ok(JsProxy::builder(declaration)
        .get(computed_alias_get)
        .has(computed_alias_has)
        .build(context)
        .map_or_else(|_| JsValue::from(fallback), JsValue::from))
}

/// Resolves a camel-cased CSS attribute to the dashed own property behind it.
fn alias_property_key(key: &JsValue) -> Option<PropertyKey> {
    let name = key.as_string()?.to_std_string_escaped();
    let property = crate::runtime::css_property_name(&name)?;
    if property == name {
        return None;
    }
    Some(PropertyKey::from(js_string!(property)))
}

fn computed_alias_get(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let target = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| js_error("invalid computed style target"))?;
    let key = args.get(1).cloned().unwrap_or_else(JsValue::undefined);
    let own = key.to_property_key(context)?;
    if target.has_own_property(own.clone(), context)? {
        return target.get(own, context);
    }
    let Some(alias) = alias_property_key(&key) else {
        return Ok(JsValue::undefined());
    };
    target.get(alias, context)
}

fn computed_alias_has(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let target = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| js_error("invalid computed style target"))?;
    let key = args.get(1).cloned().unwrap_or_else(JsValue::undefined);
    if target.has_own_property(key.to_property_key(context)?, context)? {
        return Ok(JsValue::from(true));
    }
    match alias_property_key(&key) {
        Some(alias) => Ok(JsValue::from(target.has_own_property(alias, context)?)),
        None => Ok(JsValue::from(false)),
    }
}

pub(crate) fn computed_get_property(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let name = arg_string(args, 0, context)?;
    let object = this
        .as_object()
        .ok_or_else(|| js_error("invalid computed style receiver"))?;
    if matches!(
        name.as_str(),
        "__megi_computed"
            | "__megi_computed_names"
            | "length"
            | "getPropertyValue"
            | "setProperty"
            | "item"
            | "cssText"
    ) {
        return Ok(JsValue::from(js_string!("")));
    }
    let has_own = object
        .has_own_property(js_string!(name.clone()), context)
        .unwrap_or(false);
    if !has_own {
        return Ok(JsValue::from(js_string!("")));
    }
    let value = prop(&object, &name, context).unwrap_or_else(|_| JsValue::from(js_string!("")));
    if let Some(s) = value.as_string() {
        Ok(JsValue::from(s.clone()))
    } else {
        Ok(JsValue::from(js_string!("")))
    }
}

pub(crate) fn computed_set_property(
    _this: &JsValue,
    _args: &[JsValue],
    _context: &mut Context,
) -> JsResult<JsValue> {
    Err(js_error("computed styles are read-only"))
}

pub(crate) fn webidl_uint32_index(args: &[JsValue], context: &mut Context) -> usize {
    let Some(arg) = args.first() else {
        return 0;
    };
    if arg.is_undefined() {
        return 0;
    }
    let Some(num) = arg.to_number(context).ok() else {
        return 0;
    };
    if !num.is_finite() || num == 0.0 {
        return 0;
    }
    num.trunc().rem_euclid(4_294_967_296.0) as u32 as usize
}

pub(crate) fn computed_item(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let index = webidl_uint32_index(args, context);
    let object = this
        .as_object()
        .ok_or_else(|| js_error("invalid computed style receiver"))?;
    let names = prop(&object, "__megi_computed_names", context)?;
    let names = names
        .as_object()
        .ok_or_else(|| js_error("computed style names missing"))?;
    let name = names
        .get(js_string!(index.to_string()), context)
        .map_err(|error| js_error(error.to_string()))?;
    if name.is_undefined() {
        Ok(JsValue::from(js_string!("")))
    } else {
        Ok(name)
    }
}

// ---------------------------------------------------------------------------
// Timers
// ---------------------------------------------------------------------------
