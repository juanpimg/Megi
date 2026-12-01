use super::*;

// ---------------------------------------------------------------------------
// Layout geometry provider (round 28)
// ---------------------------------------------------------------------------

pub(crate) fn node_rect(context: &mut Context, node_id: NodeId) -> Option<crate::host::LayoutRect> {
    let provider = ctx_or_mirror(
        context,
        |slot| slot.layout.clone(),
        |host| host.layout_provider.clone(),
    );
    provider.and_then(|provider| provider(node_id))
}

pub(crate) fn node_layout_rect(
    this: &JsValue,
    context: &mut Context,
) -> JsResult<Option<crate::host::LayoutRect>> {
    let node_id = this_node(this, context)?;
    Ok(node_rect(context, node_id))
}

/// Builds the `DOMRectReadOnly`-shaped `{x, y, width, height, top, right, bottom, left}`
/// object shared by `getBoundingClientRect()` and the observer-entry rects.
pub(crate) fn rect_object(rect: (f64, f64, f64, f64), context: &mut Context) -> JsValue {
    let (x, y, width, height) = rect;
    let mut init = ObjectInitializer::new(context);
    init.property(js_string!("x"), JsValue::from(x), Attribute::all())
        .property(js_string!("y"), JsValue::from(y), Attribute::all())
        .property(js_string!("width"), JsValue::from(width), Attribute::all())
        .property(
            js_string!("height"),
            JsValue::from(height),
            Attribute::all(),
        )
        .property(js_string!("top"), JsValue::from(y), Attribute::all())
        .property(js_string!("left"), JsValue::from(x), Attribute::all())
        .property(
            js_string!("right"),
            JsValue::from(x + width),
            Attribute::all(),
        )
        .property(
            js_string!("bottom"),
            JsValue::from(y + height),
            Attribute::all(),
        );
    JsValue::from(init.build())
}

/// Viewport size in CSS pixels, from the injected provider (1280x720 fallback).
pub(crate) fn viewport_size(context: &mut Context) -> (f64, f64) {
    let provider = ctx_or_mirror(
        context,
        |slot| slot.viewport.clone(),
        |host| host.viewport_provider.clone(),
    );
    provider
        .map(|provider| {
            let info = provider();
            (f64::from(info.width), f64::from(info.height))
        })
        .unwrap_or((1280.0, 720.0))
}

pub(crate) fn rect_from_border(rect: &crate::host::LayoutRect) -> (f64, f64, f64, f64) {
    let (x, y, width, height) = rect.border_box;
    (
        f64::from(x),
        f64::from(y),
        f64::from(width),
        f64::from(height),
    )
}

/// Builds a `DOMRectList` (Geometry Interfaces §4: `length` plus an `item(index)` getter)
/// over the given viewport-space rectangles.
///
/// `DOMRectList` is a readonly Web IDL collection, so both the numeric indices and `length`
/// are non-writable data properties: a script cannot forge a length that makes a native
/// `item()` walk off the snapshot (Web IDL §3.7.8 readonly attributes).
///
/// The IDL also declares `getter DOMRect? item(unsigned long index)`, so WebIDL §3.7.9
/// installs `%Symbol.iterator%` (= `%Array.prototype.values%`) over those indices:
/// `[...el.getClientRects()]` is the list of `DOMRect`s, and `Array.isArray` stays `false`.
/// There is no `iterable<T>` in the IDL, so `entries`/`keys`/`values`/`forEach` stay absent.
pub(crate) fn rect_list(
    rects: Vec<(f64, f64, f64, f64)>,
    context: &mut Context,
) -> JsResult<JsValue> {
    let length = rects.len();
    let objects: Vec<JsValue> = rects
        .into_iter()
        .map(|rect| rect_object(rect, context))
        .collect();
    let mut init = ObjectInitializer::new(context);
    for (index, object) in objects.into_iter().enumerate() {
        init.property(
            js_string!(index.to_string()),
            object,
            Attribute::READONLY | Attribute::ENUMERABLE,
        );
    }
    init.property(
        js_string!("length"),
        JsValue::from(length as u64),
        Attribute::READONLY,
    );
    init.function(native(rect_list_item), js_string!("item"), 1);
    let list = init.build();
    define_iteration_methods(&list, IterationKind::Indexed, context)?;
    Ok(JsValue::from(list))
}

/// WebIDL `unsigned long` conversion (WebIDL §3.2.4.10 `ToUint32`) for
/// `DOMRectList.item(unsigned long index)`; out-of-range or non-numeric indices count as `0` and
/// therefore fall off the end of the list.
fn unsigned_long_argument(args: &[JsValue], context: &mut Context) -> usize {
    let Some(argument) = args.first().filter(|value| !value.is_undefined()) else {
        return 0;
    };
    let Ok(number) = argument.to_number(context) else {
        return 0;
    };
    if !number.is_finite() || number <= 0.0 {
        return 0;
    }
    number.trunc() as usize
}

pub(crate) fn rect_list_item(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let index = unsigned_long_argument(args, context);
    let object = this
        .as_object()
        .ok_or_else(|| js_error("invalid DOMRectList receiver"))?;
    let value = object
        .get(js_string!(index.to_string()), context)
        .map_err(|error| js_error(error.to_string()))?;
    if value.is_undefined() {
        Ok(JsValue::null())
    } else {
        Ok(value)
    }
}

/// CSSOM View §3.3 `Element.getClientRects()`.
///
/// "If the element on which it was invoked does not have an associated box return an empty
/// DOMRectList object"; otherwise one `DOMRect` per box fragment describing its border area.
/// Megi's layout exposes one border box per node (no fragmentation), so the list holds at
/// most one rectangle. jQuery's `.fn.offset()` getter reads `getClientRects().length` before
/// touching `getBoundingClientRect()`, so DataTables 2.x aborted its browser probe without it.
pub(crate) fn node_get_client_rects(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let rect = node_layout_rect(this, context)?;
    let rects = rect
        .as_ref()
        .map(|rect| vec![rect_from_border(rect)])
        .unwrap_or_default();
    rect_list(rects, context)
}

/// CSSOM View §3.3 `Element.getBoundingClientRect()`: the bounding box of the
/// `getClientRects()` list, i.e. zeroes when the list is empty and otherwise the smallest
/// rectangle enclosing every rectangle with a non-zero width or height.
pub(crate) fn node_get_bounding_client_rect(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let rect = node_layout_rect(this, context)?;
    let rect = rect
        .as_ref()
        .map(rect_from_border)
        .unwrap_or((0.0, 0.0, 0.0, 0.0));
    Ok(rect_object(rect, context))
}

pub(crate) fn layout_metric(
    this: &JsValue,
    context: &mut Context,
    border: bool,
    width: bool,
) -> JsResult<JsValue> {
    let rect = node_layout_rect(this, context)?;
    let Some(rect) = rect else {
        return Ok(JsValue::from(0.0));
    };
    let (x, y, w, h) = if border {
        rect.border_box
    } else {
        rect.content_box
    };
    let value = if width { w } else { h };
    let _ = (x, y);
    Ok(JsValue::from((value.round() as i64) as f64))
}

pub(crate) fn node_offset_width(
    this: &JsValue,
    _a: &[JsValue],
    c: &mut Context,
) -> JsResult<JsValue> {
    layout_metric(this, c, true, true)
}
pub(crate) fn node_offset_height(
    this: &JsValue,
    _a: &[JsValue],
    c: &mut Context,
) -> JsResult<JsValue> {
    layout_metric(this, c, true, false)
}
pub(crate) fn node_client_width(
    this: &JsValue,
    _a: &[JsValue],
    c: &mut Context,
) -> JsResult<JsValue> {
    layout_metric(this, c, false, true)
}
pub(crate) fn node_client_height(
    this: &JsValue,
    _a: &[JsValue],
    c: &mut Context,
) -> JsResult<JsValue> {
    layout_metric(this, c, false, false)
}

pub(crate) fn viewport_metric(context: &mut Context, width: bool) -> JsResult<JsValue> {
    let provider = ctx_or_mirror(
        context,
        |slot| slot.viewport.clone(),
        |host| host.viewport_provider.clone(),
    );
    let value = provider
        .map(|provider| {
            let info = provider();
            if width { info.width } else { info.height }
        })
        .unwrap_or(if width { 1280 } else { 720 });
    Ok(JsValue::from(f64::from(value)))
}

pub(crate) fn window_inner_width(
    _t: &JsValue,
    _a: &[JsValue],
    c: &mut Context,
) -> JsResult<JsValue> {
    viewport_metric(c, true)
}
pub(crate) fn window_inner_height(
    _t: &JsValue,
    _a: &[JsValue],
    c: &mut Context,
) -> JsResult<JsValue> {
    viewport_metric(c, false)
}
pub(crate) fn window_device_pixel_ratio(
    _t: &JsValue,
    _a: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let provider = ctx_or_mirror(
        context,
        |slot| slot.viewport.clone(),
        |host| host.viewport_provider.clone(),
    );
    let ratio = provider
        .map(|provider| provider().device_pixel_ratio)
        .unwrap_or(1.0);
    Ok(JsValue::from(ratio))
}
