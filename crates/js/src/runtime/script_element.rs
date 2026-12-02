//! `HTMLScriptElement`'s content attributes (WHATWG HTML §4.12.1, Web IDL §2.2 reflection).
//!
//! These accessors matter for script-inserted scripts, which is how most bundles load
//! their chunks: `const s = document.createElement('script'); s.type = 'module'; s.src = …`
//! builds a module request through the IDL attributes, and a missing `type` setter leaves
//! the element as a classic script (and makes the insertion steps queue the wrong graph).
//!
//! They are installed only on `<script>` wrappers instead of joining the flat table every
//! wrapper installs, so a `<div>` still answers `undefined` for `.type`/`.defer`.

use super::*;

/// The `<script>`-only accessors, in instantiation order.
pub(crate) const SCRIPT_ACCESSORS: [(&str, AccessorKind); 8] = [
    ("type", AccessorKind::ScriptType),
    ("async", AccessorKind::ScriptAsync),
    ("defer", AccessorKind::ScriptDefer),
    ("noModule", AccessorKind::ScriptNoModule),
    ("text", AccessorKind::ScriptText),
    ("charset", AccessorKind::ScriptCharset),
    ("crossOrigin", AccessorKind::ScriptCrossOrigin),
    ("integrity", AccessorKind::ScriptIntegrity),
];

/// Reads one content attribute of the wrapper's element as a string (`""` when absent, the
/// Web IDL `DOMString` reflection default for `HTMLScriptElement`).
fn attribute_value(context: &mut Context, this: &JsValue, name: &str) -> JsResult<String> {
    let node_id = this_node(this, context)?;
    Ok(with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .and_then(|element| element.get_attribute(name).map(str::to_owned))
    })
    .flatten()
    .unwrap_or_default())
}

pub(crate) fn script_type_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(js_string!(attribute_value(
        context, this, "type"
    )?)))
}

pub(crate) fn script_type_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    set_reflected_string(this, args, context, "type")
}

pub(crate) fn script_charset_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(js_string!(attribute_value(
        context, this, "charset"
    )?)))
}

pub(crate) fn script_charset_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    set_reflected_string(this, args, context, "charset")
}

pub(crate) fn script_cross_origin_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(js_string!(attribute_value(
        context,
        this,
        "crossorigin"
    )?)))
}

pub(crate) fn script_cross_origin_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    set_reflected_string(this, args, context, "crossorigin")
}

pub(crate) fn script_integrity_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(js_string!(attribute_value(
        context,
        this,
        "integrity"
    )?)))
}

pub(crate) fn script_integrity_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    set_reflected_string(this, args, context, "integrity")
}

/// Reflected boolean attribute (Web IDL §2.2.2): the getter reports presence and the setter
/// removes the attribute when the value is falsy, which is how `s.async = false` keeps a
/// script-inserted bundle in document order.
pub(crate) fn script_boolean_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
    name: &str,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let present = with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .is_some_and(|element| element.has_attribute(name))
    })
    .unwrap_or(false);
    Ok(JsValue::from(present))
}

pub(crate) fn script_boolean_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
    name: &str,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let enabled = args.first().is_some_and(JsValue::to_boolean);
    if enabled {
        reflect_attribute(context, node_id, name, String::new())?;
    } else {
        with_context_host(context, |host| {
            if let Some(element) = host
                .document
                .try_node_mut(node_id)
                .and_then(|node| node.as_element_mut())
            {
                element.remove_attribute(name);
            }
        });
    }
    Ok(JsValue::undefined())
}

pub(crate) fn script_async_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    script_boolean_get(this, _args, context, "async")
}

pub(crate) fn script_async_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    script_boolean_set(this, args, context, "async")
}

pub(crate) fn script_defer_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    script_boolean_get(this, _args, context, "defer")
}

pub(crate) fn script_defer_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    script_boolean_set(this, args, context, "defer")
}

pub(crate) fn script_no_module_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    script_boolean_get(this, _args, context, "nomodule")
}

pub(crate) fn script_no_module_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    script_boolean_set(this, args, context, "nomodule")
}

/// HTML §4.12.1 `text`: the element's children as text; the setter replaces them with the
/// single text node the script will run.
pub(crate) fn script_text_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let text =
        with_context_host(context, |host| host.document.text_content(node_id)).unwrap_or_default();
    Ok(JsValue::from(js_string!(text)))
}

pub(crate) fn script_text_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let text = arg_string(args, 0, context)?;
    let child = with_context_host(context, |host| {
        let child = host.document.create_text_node(&text);
        host.document.replace_all_children(node_id, &[child]).ok()?;
        Some(())
    })
    .flatten();
    if child.is_none() {
        return Err(js_error("setting script.text failed"));
    }
    Ok(JsValue::undefined())
}

fn set_reflected_string(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
    name: &str,
) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let value = arg_string(args, 0, context)?;
    reflect_attribute(context, node_id, name, value)?;
    Ok(JsValue::undefined())
}
