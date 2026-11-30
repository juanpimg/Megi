//! Read-only IDL attribute storage for Event objects (DOM §2.2).

use super::*;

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

/// DOM §2.2: `timeStamp` is the high-resolution time since the time origin, in ms.
pub(crate) fn event_time_stamp(context: &Context) -> f64 {
    host_ref(context).map_or(0.0, |host| host.now_ms() as f64)
}
