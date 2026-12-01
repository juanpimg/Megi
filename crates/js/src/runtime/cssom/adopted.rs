//! `document.adoptedStyleSheets` (CSSOM §3.1).
//!
//! Adopted sheets are mirrored into [`megi_core::Document::adopted_style_sheets`],
//! which the renderer appends to the author-origin collection after every
//! `<style>`/`<link>` source in adoption-array order. Values that are not
//! constructed sheets (the only kind this engine creates) throw
//! `NotAllowedError`.
//!
//! `ShadowRoot.adoptedStyleSheets` is intentionally absent: shadow roots exist
//! here without a shadow cascade, so adopting into one could not reach any
//! computed style.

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
