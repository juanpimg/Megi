//! Document mode members: `compatMode` (CSSOM View §7.1) and `scrollingElement`
//! (CSSOM View §8.1).
//!
//! Both are projections of the document's compatibility mode, which the HTML tree
//! builder records on [`megi_core::Document::quirks_mode`] from the doctype
//! (WHATWG HTML §13.2.6.4.1).

use super::*;

/// CSSOM View §7.1: `"BackCompat"` in quirks mode and `"CSS1Compat"` otherwise.
///
/// Limited-quirks is not quirks mode, so it reports `"CSS1Compat"`.
pub(crate) fn document_compat_mode(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let mode = with_context_host(context, |host| host.document.quirks_mode).unwrap_or_default();
    let value = if mode == megi_core::QuirksMode::Quirks {
        js_string!("BackCompat")
    } else {
        js_string!("CSS1Compat")
    };
    Ok(JsValue::from(value))
}

/// CSSOM View §8.1: the element the viewport scrolls.
///
/// In quirks mode that is the body element when the document has one; otherwise it
/// is the document element, and `null` when the document has no document element.
pub(crate) fn document_scrolling_element(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node = with_context_host(context, |host| {
        let document = &host.document;
        // CSSOM View §8.1 step 1: quirks documents scroll the body element.
        if document.quirks_mode == megi_core::QuirksMode::Quirks
            && let Some(body) = document.body()
        {
            return Some(body);
        }
        // Step 2: otherwise the document element (itself optional).
        document.document_element()
    })
    .flatten();
    wrap_optional(context, node)
}
