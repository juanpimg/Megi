use super::*;

pub(crate) fn target_key(this: &JsValue, context: &mut Context) -> JsResult<TargetKey> {
    let object = this
        .as_object()
        .ok_or_else(|| js_error("receiver is not an event target"))?;
    // `document` carries both markers (it is a Node); its dedicated target key
    // must win so inline handlers registered on it stay discoverable (#1905).
    if prop(&object, "__megi_document", context)
        .ok()
        .and_then(|value| value.as_boolean())
        == Some(true)
    {
        return Ok(TargetKey::Document);
    }
    if prop(&object, "__megi_window", context)
        .ok()
        .and_then(|value| value.as_boolean())
        == Some(true)
    {
        return Ok(TargetKey::Window);
    }
    if let Ok(handle) = prop(&object, "__megi_node", context)
        && let Some(handle) = handle.as_number()
    {
        return Ok(TargetKey::Node(handle as u32));
    }
    Err(js_error("receiver is not an event target"))
}

pub(crate) fn node_id_of(context: &Context, handle: u32) -> JsResult<NodeId> {
    host_ref(context)?.node_for_handle(handle).map_err(js_error)
}

// ---------------------------------------------------------------------------
// Event objects
// ---------------------------------------------------------------------------

/// Hidden storage key for an Event IDL attribute.
pub(crate) fn event_field_name(field: &str) -> String {
    format!("__megi_ev_{field}")
}

pub(crate) fn set_event_field(
    object: &JsObject,
    field: &str,
    value: JsValue,
    context: &mut Context,
) {
    let _ = object.set(js_string!(event_field_name(field)), value, false, context);
}

pub(crate) fn event_field(
    object: &JsObject,
    field: &str,
    context: &mut Context,
) -> Option<JsValue> {
    prop(object, &event_field_name(field), context).ok()
}

macro_rules! event_getter {
    ($name:ident, $field:literal) => {
        pub(crate) fn $name(
            this: &JsValue,
            _args: &[JsValue],
            context: &mut Context,
        ) -> JsResult<JsValue> {
            let Some(object) = this.as_object() else {
                return Ok(JsValue::undefined());
            };
            Ok(event_field(&object, $field, context).unwrap_or(JsValue::undefined()))
        }
    };
}

event_getter!(event_get_type, "type");
event_getter!(event_get_bubbles, "bubbles");
event_getter!(event_get_cancelable, "cancelable");
event_getter!(event_get_detail, "detail");
event_getter!(event_get_target, "target");
event_getter!(event_get_current_target, "currentTarget");
event_getter!(event_get_default_prevented, "defaultPrevented");
event_getter!(event_get_event_phase, "eventPhase");
event_getter!(event_get_time_stamp, "timeStamp");

/// Installs the read-only IDL attribute accessors (DOM §2.2) on a new event object.
pub(crate) fn install_event_fields(context: &mut Context, object: &JsObject) {
    let initial = [
        ("type", JsValue::from(js_string!(""))),
        ("bubbles", JsValue::from(false)),
        ("cancelable", JsValue::from(false)),
        ("detail", JsValue::undefined()),
        ("target", JsValue::null()),
        ("currentTarget", JsValue::null()),
        ("defaultPrevented", JsValue::from(false)),
        ("eventPhase", JsValue::from(0.0)),
        ("timeStamp", JsValue::from(event_time_stamp(context))),
    ];
    for (field, value) in initial {
        if event_field(object, field, context).is_none() {
            set_event_field(object, field, value, context);
        }
    }
    let getters: [(&str, NativeFn); 9] = [
        ("type", event_get_type),
        ("bubbles", event_get_bubbles),
        ("cancelable", event_get_cancelable),
        ("detail", event_get_detail),
        ("target", event_get_target),
        ("currentTarget", event_get_current_target),
        ("defaultPrevented", event_get_default_prevented),
        ("eventPhase", event_get_event_phase),
        ("timeStamp", event_get_time_stamp),
    ];
    for (name, getter) in getters {
        let get = accessor_fn(context, getter);
        let descriptor = PropertyDescriptor::builder()
            .get(get)
            .enumerable(true)
            .configurable(true)
            .build();
        let _ = object.define_property_or_throw(js_string!(name), descriptor, context);
    }
}

pub(crate) fn build_event(
    context: &mut Context,
    event_type: &str,
    bubbles: bool,
    cancelable: bool,
    detail: JsValue,
) -> JsValue {
    let prevent = accessor_fn(context, event_prevent_default);
    let stop = accessor_fn(context, event_stop_propagation);
    let stop_immediate = accessor_fn(context, event_stop_immediate);
    let timestamp = event_time_stamp(context);
    let mut init = ObjectInitializer::new(context);
    init.property(js_string!("__megi_event"), true, Attribute::all())
        .property(
            js_string!("__megi_ev_type"),
            js_string!(event_type),
            Attribute::all(),
        )
        .property(js_string!("__megi_ev_bubbles"), bubbles, Attribute::all())
        .property(
            js_string!("__megi_ev_cancelable"),
            cancelable,
            Attribute::all(),
        )
        .property(js_string!("__megi_ev_detail"), detail, Attribute::all())
        .property(
            js_string!("__megi_ev_target"),
            JsValue::null(),
            Attribute::all(),
        )
        .property(
            js_string!("__megi_ev_currentTarget"),
            JsValue::null(),
            Attribute::all(),
        )
        .property(
            js_string!("__megi_ev_defaultPrevented"),
            false,
            Attribute::all(),
        )
        .property(js_string!("__megi_ev_eventPhase"), 0.0, Attribute::all())
        .function(
            native(event_prevent_default),
            js_string!("preventDefault"),
            0,
        )
        .function(
            native(event_stop_propagation),
            js_string!("stopPropagation"),
            0,
        )
        .function(
            native(event_stop_immediate),
            js_string!("stopImmediatePropagation"),
            0,
        )
        .function(native(event_init_event), js_string!("initEvent"), 3)
        .property(
            js_string!("__megi_ev_timeStamp"),
            JsValue::from(timestamp),
            Attribute::all(),
        );
    let _ = (prevent, stop, stop_immediate);
    let object = init.build();
    install_event_fields(context, &object);
    set_event_prototype(context, &object, "Event");
    JsValue::from(object)
}

/// Initializes an event object in place, used by the native `Event` constructor when called
/// via `new` (including from the JS subclass prelude, e.g. `KeyboardEvent`).
pub(crate) fn init_event_object(
    context: &mut Context,
    object: &JsObject,
    event_type: &str,
    bubbles: bool,
    cancelable: bool,
    detail: JsValue,
) {
    let prevent = accessor_fn(context, event_prevent_default);
    let stop = accessor_fn(context, event_stop_propagation);
    let stop_immediate = accessor_fn(context, event_stop_immediate);
    let _ = object.set(js_string!("__megi_event"), true, false, context);
    set_event_field(
        object,
        "type",
        JsValue::from(js_string!(event_type)),
        context,
    );
    set_event_field(object, "bubbles", JsValue::from(bubbles), context);
    set_event_field(object, "cancelable", JsValue::from(cancelable), context);
    set_event_field(object, "detail", detail, context);
    set_event_field(object, "target", JsValue::null(), context);
    set_event_field(object, "currentTarget", JsValue::null(), context);
    set_event_field(object, "defaultPrevented", JsValue::from(false), context);
    set_event_field(object, "eventPhase", JsValue::from(0.0), context);
    let _ = object.set(
        js_string!("preventDefault"),
        JsValue::from(prevent),
        false,
        context,
    );
    let _ = object.set(
        js_string!("stopPropagation"),
        JsValue::from(stop),
        false,
        context,
    );
    let _ = object.set(
        js_string!("stopImmediatePropagation"),
        JsValue::from(stop_immediate),
        false,
        context,
    );
    let _ = object.set(
        js_string!("initEvent"),
        JsValue::from(accessor_fn(context, event_init_event)),
        false,
        context,
    );
    set_event_field(
        object,
        "timeStamp",
        JsValue::from(event_time_stamp(context)),
        context,
    );
    install_event_fields(context, object);
}

/// DOM §2.2: `timeStamp` is the high-resolution time since the time origin, in ms.
fn event_time_stamp(context: &Context) -> f64 {
    host_ref(context).map_or(0.0, |host| host.now_ms() as f64)
}

/// DOM §2.2: `Event` and derived constructors require a `type` argument;
/// `undefined` and `null` must not be coerced to `"undefined"` / `"null"`.
fn require_event_type(args: &[JsValue], context: &mut Context) -> JsResult<String> {
    if args
        .first()
        .is_none_or(|value| value.is_undefined() || value.is_null())
    {
        return Err(js_error("1 argument required, but only 0 present"));
    }
    arg_string(args, 0, context)
}

pub(crate) fn event_constructor(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    // #1621: the type argument is required; `undefined` must not be coerced to "undefined".
    let event_type = require_event_type(args, context)?;
    let options = args.get(1).and_then(|value| value.as_object());
    let bubbles = options
        .as_ref()
        .and_then(|options| {
            prop(options, "bubbles", context)
                .ok()
                .map(|v| v.to_boolean())
        })
        .unwrap_or(false);
    let cancelable = options
        .as_ref()
        .and_then(|options| {
            prop(options, "cancelable", context)
                .ok()
                .map(|v| v.to_boolean())
        })
        .unwrap_or(false);
    // Boa passes `new_target` (the constructor function itself) as `this` for `new Event(...)`;
    // only reuse `this` when a non-callable instance is explicitly passed (#2182).
    if let Some(object) = this.as_object().filter(|object| !object.is_callable()) {
        init_event_object(
            context,
            &object,
            &event_type,
            bubbles,
            cancelable,
            JsValue::undefined(),
        );
        // #1740/#1806: `new Event(...)` must use the constructor's prototype
        // so `instanceof Event` holds.
        set_event_prototype(context, &object, "Event");
        return Ok(JsValue::from(object));
    }
    Ok(build_event(
        context,
        &event_type,
        bubbles,
        cancelable,
        JsValue::undefined(),
    ))
}

pub(crate) fn custom_event_constructor(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    // #2150: DOM §2.3 — `CustomEvent(type)` requires `type`.
    let event_type = require_event_type(args, context)?;
    let options = args.get(1).and_then(|value| value.as_object());
    let detail = options
        .as_ref()
        .map(|options| prop(options, "detail", context).unwrap_or_else(|_| JsValue::undefined()))
        .unwrap_or_else(JsValue::undefined);
    let bubbles = options
        .as_ref()
        .and_then(|options| {
            prop(options, "bubbles", context)
                .ok()
                .map(|v| v.to_boolean())
        })
        .unwrap_or(false);
    // #1619: CustomEventInit.cancelable defaults to false (DOM spec).
    let cancelable = options
        .as_ref()
        .and_then(|options| {
            prop(options, "cancelable", context)
                .ok()
                .map(|v| v.to_boolean())
        })
        .unwrap_or(false);
    let event = build_event(context, &event_type, bubbles, cancelable, detail);
    if let Some(object) = event.as_object() {
        set_event_prototype(context, &object, "CustomEvent");
    }
    Ok(event)
}

pub(crate) fn build_message_event(
    context: &mut Context,
    event_type: &str,
    data: JsValue,
    origin: &str,
    source: JsValue,
) -> JsValue {
    let ev_val = build_event(context, event_type, false, false, JsValue::undefined());
    if let Some(obj) = ev_val.as_object() {
        let _ = obj.set(js_string!("data"), data, false, context);
        let _ = obj.set(js_string!("origin"), js_string!(origin), false, context);
        let _ = obj.set(js_string!("source"), source, false, context);
        let _ = obj.set(js_string!("lastEventId"), js_string!(""), false, context);
        set_event_prototype(context, &obj, "MessageEvent");
    }
    ev_val
}

/// `new CompositionEvent(type, { data })` (UI Events §4.1.3).
pub(crate) fn composition_event_constructor(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    // #2150: UI Events §4.1.3 — `CompositionEvent(type)` requires `type`.
    let event_type = require_event_type(args, context)?;
    let options = args.get(1).and_then(|value| value.as_object());
    let data = options
        .as_ref()
        .and_then(|options| prop(options, "data", context).ok())
        .and_then(|value| value.to_string(context).ok())
        .map(|text| text.to_std_string_escaped())
        .unwrap_or_default();
    let mut init = ObjectInitializer::new(context);
    init.property(
        js_string!("data"),
        js_string!(data.clone()),
        Attribute::all(),
    );
    let object = init.build();
    init_event_object(
        context,
        &object,
        &event_type,
        false,
        false,
        JsValue::undefined(),
    );
    set_event_prototype(context, &object, "CompositionEvent");
    Ok(JsValue::from(object))
}

pub(crate) fn message_event_constructor(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    // #2150: WHATWG HTML §9.2.2 — `MessageEvent(type)` requires `type`.
    let event_type = require_event_type(args, context)?;
    let options = args.get(1).and_then(|value| value.as_object());
    let data = options
        .as_ref()
        .map(|o| prop(o, "data", context).unwrap_or_else(|_| JsValue::null()))
        .unwrap_or_else(JsValue::null);
    let origin = options
        .as_ref()
        .and_then(|o| prop(o, "origin", context).ok())
        .and_then(|v| v.to_string(context).ok())
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_default();
    let source = options
        .as_ref()
        .map(|o| prop(o, "source", context).unwrap_or_else(|_| JsValue::null()))
        .unwrap_or_else(JsValue::null);
    Ok(build_message_event(
        context,
        &event_type,
        data,
        &origin,
        source,
    ))
}

/// Dispatches a `message` event (`MessageEvent`) directly on `window`.
pub(crate) fn dispatch_message_event(
    target: &JsValue,
    data: JsValue,
    origin: &str,
    source: JsValue,
    context: &mut Context,
) -> JsResult<bool> {
    let event = build_message_event(context, "message", data, origin, source);
    let result = dispatch_event(target, &[event], context)?;
    Ok(result.to_boolean())
}

pub(crate) fn check_event(this: &JsValue, context: &mut Context) -> JsResult<JsObject> {
    let object = this
        .as_object()
        .ok_or_else(|| js_error("receiver is not an Event"))?;
    if prop(&object, "__megi_event", context)
        .ok()
        .and_then(|value| value.as_boolean())
        == Some(true)
    {
        Ok(object)
    } else {
        Err(js_error("receiver is not an Event"))
    }
}

pub(crate) fn event_init_event(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(object) = this.as_object() else {
        return Err(js_error("receiver is not an Event"));
    };
    let event_type = arg_string(args, 0, context)?;
    let bubbles = args.get(1).map(|value| value.to_boolean()).unwrap_or(false);
    let cancelable = args.get(2).map(|value| value.to_boolean()).unwrap_or(false);
    // DOM §2.2 `initEvent`: reset the type/flags and the dispatch state; a fresh
    // timeStamp is not part of the algorithm, so the original one is kept.
    set_event_field(
        &object,
        "type",
        JsValue::from(js_string!(event_type)),
        context,
    );
    set_event_field(&object, "bubbles", JsValue::from(bubbles), context);
    set_event_field(&object, "cancelable", JsValue::from(cancelable), context);
    set_event_field(&object, "target", JsValue::null(), context);
    set_event_field(&object, "currentTarget", JsValue::null(), context);
    set_event_field(&object, "defaultPrevented", JsValue::from(false), context);
    set_event_field(&object, "eventPhase", JsValue::from(0.0), context);
    Ok(JsValue::undefined())
}

pub(crate) fn event_prevent_default(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let object = check_event(this, context)?;
    // DOM §2.9: only cancelable events can be canceled, and listeners registered
    // with `{ passive: true }` cannot cancel the default action (#1952).
    let cancelable = prop(&object, "cancelable", context)
        .ok()
        .and_then(|value| value.as_boolean())
        == Some(true);
    let passive = host_cell(context)?
        .dispatch
        .as_ref()
        .is_some_and(|dispatch| dispatch.passive);
    if !cancelable || passive {
        return Ok(JsValue::undefined());
    }
    // #1952: reflect the canceled flag on the event object itself so callers can
    // observe it via `defaultPrevented` even outside an active dispatch (the
    // dispatch path also derives it from `dispatch.prevent_default` on completion).
    set_event_field(&object, "defaultPrevented", JsValue::from(true), context);
    if let Some(dispatch) = &mut host_cell(context)?.dispatch {
        dispatch.prevent_default = true;
    }
    Ok(JsValue::undefined())
}

pub(crate) fn event_stop_propagation(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    check_event(this, context)?;
    if let Some(dispatch) = &mut host_cell(context)?.dispatch {
        dispatch.stop_propagation = true;
    }
    Ok(JsValue::undefined())
}

pub(crate) fn event_stop_immediate(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    check_event(this, context)?;
    if let Some(dispatch) = &mut host_cell(context)?.dispatch {
        dispatch.stop_immediate = true;
    }
    Ok(JsValue::undefined())
}

// ---------------------------------------------------------------------------
// EventTarget methods
// ---------------------------------------------------------------------------
