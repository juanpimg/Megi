use super::*;

// ---------------------------------------------------------------------------
// IntersectionObserver (W3C Intersection Observer §2–§3)
// ---------------------------------------------------------------------------
//
// Geometry comes from the same layout provider that backs `getBoundingClientRect`
// (`geometry::node_rect`); entries are computed at delivery time, on the deterministic
// microtask checkpoint, because the engine has no asynchronous layout notifications.
// The callback therefore runs after the layout that the script stage can see, exactly
// like the GitHub hero polyfill expects.

/// Distinct nodes a single `IntersectionObserver` may track (`MAX_OBSERVER_TARGETS`).
pub(crate) const MAX_INTERSECTION_TARGETS: usize = MAX_OBSERVER_TARGETS;
/// Upper bound on `options.threshold` entries read from one array.
const MAX_THRESHOLDS: u32 = 1024;

/// One computed `IntersectionObserverEntry`, before it becomes a JS object.
#[derive(Clone, Copy, Debug)]
pub(crate) struct IntersectionEntry {
    pub node: NodeId,
    pub is_intersecting: bool,
    pub ratio: f64,
    pub bounding_rect: (f64, f64, f64, f64),
    pub intersection_rect: (f64, f64, f64, f64),
    /// `None` when the explicit root is gone (§3.2: rootBounds becomes null).
    pub root_bounds: Option<(f64, f64, f64, f64)>,
    pub time: f64,
}

fn parse_margin_side(token: &str) -> Result<MarginSide, String> {
    let (number, percent) = if let Some(percent) = token.strip_suffix('%') {
        (percent, true)
    } else if let Some(px) = token.strip_suffix("px") {
        (px, false)
    } else {
        return Err(format!("invalid IntersectionObserver rootMargin '{token}'"));
    };
    let value: f64 = number
        .trim()
        .parse()
        .map_err(|_| format!("invalid IntersectionObserver rootMargin '{token}'"))?;
    if !value.is_finite() {
        return Err(format!("invalid IntersectionObserver rootMargin '{token}'"));
    }
    Ok(if percent {
        MarginSide {
            px: 0.0,
            percent: value,
        }
    } else {
        MarginSide {
            px: value,
            percent: 0.0,
        }
    })
}

/// Parses the CSS-margin shorthand used by `rootMargin` (1–4 `px`/`%` values).
pub(crate) fn parse_root_margin(text: &str) -> Result<IntersectionMargin, String> {
    let mut sides = Vec::new();
    for token in text.split_whitespace() {
        sides.push(parse_margin_side(token)?);
    }
    let (top, right, bottom, left) = match sides.as_slice() {
        [all] => (*all, *all, *all, *all),
        [vertical, horizontal] => (*vertical, *horizontal, *vertical, *horizontal),
        [top, horizontal, bottom] => (*top, *horizontal, *bottom, *horizontal),
        [top, right, bottom, left] => (*top, *right, *bottom, *left),
        _ => return Err(format!("invalid IntersectionObserver rootMargin '{text}'")),
    };
    Ok(IntersectionMargin {
        top,
        right,
        bottom,
        left,
    })
}

fn push_threshold(out: &mut Vec<f64>, value: &JsValue) -> JsResult<()> {
    let Some(number) = value.as_number() else {
        return Err(js_error(
            "IntersectionObserver threshold must be a number or a sequence of numbers",
        ));
    };
    if !(0.0..=1.0).contains(&number) {
        return Err(range_error(format!(
            "IntersectionObserver threshold {number} is outside [0, 1]"
        )));
    }
    out.push(number);
    Ok(())
}

fn parse_thresholds(value: Option<&JsValue>, context: &mut Context) -> JsResult<Vec<f64>> {
    let Some(value) = value.filter(|value| !value.is_null_or_undefined()) else {
        return Ok(vec![0.0]);
    };
    let mut out = Vec::new();
    if let Some(object) = value.as_object() {
        let length = object
            .get(js_string!("length"), context)
            .map_err(|error| js_error(error.to_string()))?
            .as_number()
            .unwrap_or(0.0)
            .max(0.0) as u32;
        for index in 0..length.min(MAX_THRESHOLDS) {
            let item = object
                .get(js_string!(index.to_string()), context)
                .map_err(|error| js_error(error.to_string()))?;
            push_threshold(&mut out, &item)?;
        }
    } else {
        push_threshold(&mut out, value)?;
    }
    if out.is_empty() {
        out.push(0.0);
    }
    out.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    out.dedup();
    Ok(out)
}

/// Resolves an `options.root` value to a node id; `null`/`undefined` means the viewport.
fn root_node(value: &JsValue, context: &mut Context) -> JsResult<Option<NodeId>> {
    let Some(object) = value.as_object() else {
        return Ok(None);
    };
    let handle = object
        .get(js_string!("__megi_node"), context)
        .map_err(|error| js_error(error.to_string()))?;
    let Some(handle) = handle
        .as_number()
        .filter(|number| *number >= 0.0 && number.fract() == 0.0)
    else {
        return Ok(None);
    };
    Ok(with_context_host(context, |host| host.node_for_handle(handle as u32)).and_then(Result::ok))
}

fn observer_slot(this: &JsValue, context: &mut Context) -> JsResult<u32> {
    let object = this
        .as_object()
        .ok_or_else(|| js_error("IntersectionObserver receiver"))?;
    object
        .get(js_string!("__megi_io"), context)
        .map_err(|error| js_error(error.to_string()))?
        .as_number()
        .filter(|number| *number >= 0.0)
        .map(|number| number as u32)
        .ok_or_else(|| js_error("invalid IntersectionObserver"))
}

pub(crate) fn intersection_observer_constructor(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(callback) = args.first().filter(|value| value.is_callable()) else {
        return Err(js_error("IntersectionObserver callback must be a function"));
    };
    let observer_count =
        with_context_host(context, |host| host.intersection_observers.len()).unwrap_or(0);
    if observer_count >= MAX_OBSERVERS {
        return Err(range_error(format!(
            "IntersectionObserver limit of {MAX_OBSERVERS} exceeded"
        )));
    }
    let mut root = None;
    let mut margin = IntersectionMargin::default();
    // §2.2: with no `rootMargin` the getter reports four zero margins.
    let mut margin_text = String::from("0px 0px 0px 0px");
    let mut thresholds = vec![0.0];
    if let Some(options) = args.get(1).and_then(|value| value.as_object()) {
        let root_value = options
            .get(js_string!("root"), context)
            .map_err(|error| js_error(error.to_string()))?;
        if !root_value.is_null_or_undefined() {
            root = root_node(&root_value, context)?;
        }
        let margin_value = options
            .get(js_string!("rootMargin"), context)
            .map_err(|error| js_error(error.to_string()))?;
        if !margin_value.is_null_or_undefined() {
            margin_text = margin_value.to_string(context)?.to_std_string_escaped();
            margin = parse_root_margin(&margin_text).map_err(js_error)?;
            margin_text = margin.serialize();
        }
        let threshold_value = options
            .get(js_string!("threshold"), context)
            .map_err(|error| js_error(error.to_string()))?;
        thresholds = parse_thresholds(Some(&threshold_value), context)?;
    }
    let callback_slot = root_push(context, "__megi_io_callbacks", callback.clone())?;
    let object_slot = {
        let array = root_array(context, "__megi_io_objects", true)?;
        array
            .get(js_string!("length"), context)
            .map_err(|error| js_error(error.to_string()))?
            .as_number()
            .unwrap_or(0.0) as u32
    };
    let root_value = match root {
        Some(node) => wrap_node(context, node)?,
        None => JsValue::null(),
    };
    let threshold_array = JsArray::from_iter(
        thresholds.iter().map(|value| JsValue::from(*value)),
        context,
    );
    let mut init = ObjectInitializer::new(context);
    init.function(native(intersection_observe), js_string!("observe"), 1);
    init.function(native(intersection_unobserve), js_string!("unobserve"), 1);
    init.function(native(intersection_disconnect), js_string!("disconnect"), 0);
    init.function(
        native(intersection_take_records),
        js_string!("takeRecords"),
        0,
    );
    init.property(js_string!("root"), root_value, Attribute::READONLY);
    init.property(
        js_string!("rootMargin"),
        JsValue::from(js_string!(margin_text)),
        Attribute::READONLY,
    );
    init.property(
        js_string!("thresholds"),
        JsValue::from(threshold_array),
        Attribute::READONLY,
    );
    let observer = init.build();
    observer
        .set(
            js_string!("__megi_io"),
            JsValue::from(object_slot),
            false,
            context,
        )
        .map_err(|error| js_error(error.to_string()))?;
    root_set(
        context,
        "__megi_io_objects",
        u64::from(object_slot),
        JsValue::from(observer.clone()),
    )?;
    with_context_host(context, |host| {
        host.intersection_observers
            .push(IntersectionObserverRegistration {
                callback_slot,
                object_slot,
                root,
                margin,
                thresholds,
                targets: Vec::new(),
            });
    });
    Ok(JsValue::from(observer))
}

pub(crate) fn intersection_observe(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let slot = observer_slot(this, context)?;
    let node = argument_node(args, 0, context)?;
    let registered = with_context_host(context, |host| {
        let Some(registration) = host
            .intersection_observers
            .iter_mut()
            .find(|registration| registration.object_slot == slot)
        else {
            return Ok(());
        };
        if registration
            .targets
            .iter()
            .any(|target| target.node == node)
        {
            return Ok(());
        }
        if registration.targets.len() >= MAX_INTERSECTION_TARGETS {
            return Err(format!(
                "IntersectionObserver target limit of {MAX_INTERSECTION_TARGETS} exceeded"
            ));
        }
        registration.targets.push(IntersectionTarget {
            node,
            notified: false,
            last_ratio: 0.0,
            last_intersecting: false,
        });
        Ok(())
    });
    if let Some(Err(message)) = registered {
        return Err(js_error(message));
    }
    Ok(JsValue::undefined())
}

pub(crate) fn intersection_unobserve(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let slot = observer_slot(this, context)?;
    let node = argument_node(args, 0, context)?;
    with_context_host(context, |host| {
        if let Some(registration) = host
            .intersection_observers
            .iter_mut()
            .find(|registration| registration.object_slot == slot)
        {
            registration.targets.retain(|target| target.node != node);
        }
    });
    Ok(JsValue::undefined())
}

pub(crate) fn intersection_disconnect(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let slot = observer_slot(this, context)?;
    // §2.3: `disconnect()` unobserves every target; the observer itself stays usable.
    with_context_host(context, |host| {
        if let Some(registration) = host
            .intersection_observers
            .iter_mut()
            .find(|registration| registration.object_slot == slot)
        {
            registration.targets.clear();
        }
    });
    Ok(JsValue::undefined())
}

pub(crate) fn intersection_take_records(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let slot = observer_slot(this, context)?;
    let entries = compute_entries(context, slot)?;
    Ok(JsValue::from(entries_array(context, &entries)?))
}
