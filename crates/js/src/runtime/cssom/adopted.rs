//! `document.adoptedStyleSheets` (CSSOM §3.1).
//!
//! Adopted sheets are mirrored into [`megi_core::Document::adopted_style_sheets`],
//! which the renderer appends to the author-origin collection after every
//! `<style>`/`<link>` source in adoption-array order. Values that are not
//! constructed sheets (the only kind this engine creates) throw
//! `NotAllowedError`.
//!
//! `ShadowRoot.adoptedStyleSheets` (CSSOM §3.1) is stored per shadow root in the
//! host so the accessor round-trips like the document one. The engine has no
//! shadow cascade, so adopted shadow sheets never reach a computed style; the
//! accessor exists so feature detection and `[...root.adoptedStyleSheets]` work
//! instead of spreading `undefined`.

use super::sheet::*;
use super::*;

pub(crate) fn document_adopted_style_sheets_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let adopted = adopted_registry(context)?;
    let length = adopted
        .get(js_string!("length"), context)?
        .to_length(context)?;
    let mut sheets = Vec::new();
    for index in 0..length {
        let entry = adopted
            .get(js_string!(index as u32), context)?
            .as_object()
            .ok_or_else(|| js_error("adopted stylesheet entry missing"))?;
        sheets.push(entry.get(js_string!("sheet"), context)?);
    }
    Ok(JsValue::from(JsArray::from_iter(sheets, context)))
}

pub(crate) fn document_adopted_style_sheets_set(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let argument = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| js_error("adoptedStyleSheets requires a sequence of CSSStyleSheet"))?;
    let length = argument
        .get(js_string!("length"), context)?
        .to_length(context)?;
    let registry = registry(context)?;
    let registry_length = registry
        .get(js_string!("length"), context)?
        .to_length(context)?;
    for index in 0..registry_length {
        if let Some(entry) = registry.get(js_string!(index as u32), context)?.as_object() {
            let _ = entry.set(js_string!("adopted"), JsValue::from(false), false, context);
        }
    }
    let mut entries = Vec::new();
    for index in 0..length {
        let sheet = argument.get(js_string!(index as u32), context)?;
        let slot = sheet
            .as_object()
            .and_then(|object| object.get(js_string!(SHEET_SLOT), context).ok())
            .and_then(|value| value.as_number())
            .filter(|value| value.is_finite() && *value >= 0.0);
        let entry = slot
            .and_then(|slot| registry.get(js_string!(slot as u32), context).ok())
            .and_then(|value| value.as_object())
            .ok_or_else(|| {
                dom_exception(
                    context,
                    "NotAllowedError",
                    "Only constructed stylesheets can be adopted",
                )
            })?;
        entry.set(js_string!("adopted"), JsValue::from(true), false, context)?;
        entries.push(JsValue::from(entry));
    }
    let adopted = JsArray::from_iter(entries, context);
    context.global_object().set(
        js_string!("__megi_adopted_sheets"),
        JsValue::from(adopted),
        false,
        context,
    )?;
    sync_document(context)?;
    Ok(JsValue::undefined())
}

/// CSSOM §3.1: `ShadowRoot.adoptedStyleSheets` getter.
pub(crate) fn shadow_adopted_style_sheets_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = crate::runtime::node_wrappers::this_node(this, context)?;
    let sheets = with_context_host(context, |host| {
        host.shadow_adopted_sheets.get(&node_id).cloned()
    })
    .flatten()
    .unwrap_or_default();
    Ok(JsValue::from(JsArray::from_iter(sheets, context)))
}

/// CSSOM §3.1: `ShadowRoot.adoptedStyleSheets` setter. Only constructed sheets
/// may be adopted, mirroring the document setter (`NotAllowedError` otherwise).
pub(crate) fn shadow_adopted_style_sheets_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node_id = crate::runtime::node_wrappers::this_node(this, context)?;
    let argument = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| js_error("adoptedStyleSheets requires a sequence of CSSStyleSheet"))?;
    let length = argument
        .get(js_string!("length"), context)?
        .to_length(context)?;
    let mut entries = Vec::new();
    for index in 0..length {
        let sheet = argument.get(js_string!(index as u32), context)?;
        let constructed = sheet
            .as_object()
            .and_then(|object| object.get(js_string!(SHEET_SLOT), context).ok())
            .and_then(|value| value.as_number())
            .is_some_and(|value| value.is_finite() && value >= 0.0);
        if !constructed {
            return Err(dom_exception(
                context,
                "NotAllowedError",
                "Only constructed stylesheets can be adopted",
            ));
        }
        entries.push(sheet);
    }
    with_context_host(context, |host| {
        host.shadow_adopted_sheets.insert(node_id, entries);
    })
    .ok_or_else(|| js_error("no active JavaScript host"))?;
    Ok(JsValue::undefined())
}
