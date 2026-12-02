//! W3C Permissions API (`navigator.permissions.query`) and WHATWG `Notification` (M11#2).
//!
//! Reflects host-seeded [`crate::host::PermissionGrant`] entries into JS and only queues
//! [`crate::host::HostNotification`]s when `"notifications"` is `"granted"`.

use boa_engine::object::builtins::JsPromise;
use boa_engine::property::Attribute;

use super::*;
use crate::host::{HostNotification, truncate_utf8};

const MAX_NOTIFICATIONS: usize = 64;
const MAX_NOTIFICATION_TEXT_BYTES: usize = 512;

fn resolved_promise(value: JsValue, context: &mut Context) -> JsResult<JsValue> {
    JsPromise::new(
        move |resolvers, context| {
            resolvers
                .resolve
                .call(&JsValue::undefined(), std::slice::from_ref(&value), context)?;
            Ok(JsValue::undefined())
        },
        context,
    )
    .map(JsValue::from)
}

fn rejected_promise(reason: JsValue, context: &mut Context) -> JsResult<JsValue> {
    JsPromise::new(
        move |resolvers, context| {
            resolvers.reject.call(
                &JsValue::undefined(),
                std::slice::from_ref(&reason),
                context,
            )?;
            Ok(JsValue::undefined())
        },
        context,
    )
    .map(JsValue::from)
}

fn lookup_permission_state(context: &mut Context, name: &str) -> String {
    let key = name.trim().to_ascii_lowercase();
    let Ok(host) = host_ref(context) else {
        return "prompt".to_owned();
    };
    host.permission_grants
        .iter()
        .find(|grant| grant.name.eq_ignore_ascii_case(&key))
        .map(|grant| normalize_permission_state(&grant.state).to_owned())
        .unwrap_or_else(|| "prompt".to_owned())
}

fn normalize_permission_state(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "granted" => "granted",
        "denied" => "denied",
        _ => "prompt",
    }
}

fn notification_permission_label(state: &str) -> &'static str {
    match state {
        "granted" => "granted",
        "denied" => "denied",
        _ => "default",
    }
}

fn permissions_query(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let name = if let Some(obj) = args.first().and_then(JsValue::as_object) {
        let val = obj.get(js_string!("name"), context)?;
        if val.is_undefined() || val.is_null() {
            String::new()
        } else {
            val.to_string(context)?.to_std_string_escaped()
        }
    } else {
        String::new()
    };

    if name.trim().is_empty() {
        return rejected_promise(
            JsValue::from(js_string!("TypeError: permission name is required")),
            context,
        );
    }

    let state = lookup_permission_state(context, &name);
    let mut status = ObjectInitializer::new(context);
    status.property(js_string!("name"), js_string!(name), Attribute::all());
    status.property(js_string!("state"), js_string!(state), Attribute::all());
    status.property(js_string!("onchange"), JsValue::null(), Attribute::all());
    resolved_promise(JsValue::from(status.build()), context)
}

/// Builds `navigator.permissions` (W3C Permissions §6).
pub(crate) fn build_permissions(context: &mut Context) -> JsObject {
    let mut init = ObjectInitializer::new(context);
    init.function(native(permissions_query), js_string!("query"), 1);
    init.build()
}

fn notification_construct(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let raw_title = match args.first() {
        Some(v) if !v.is_undefined() => v.to_string(context)?.to_std_string_escaped(),
        _ => String::new(),
    };
    let mut body = String::new();
    let mut tag: Option<String> = None;

    if let Some(opts) = args.get(1).and_then(JsValue::as_object) {
        let b = opts.get(js_string!("body"), context)?;
        if !b.is_undefined() && !b.is_null() {
            body = b.to_string(context)?.to_std_string_escaped();
        }
        let t = opts.get(js_string!("tag"), context)?;
        if !t.is_undefined() && !t.is_null() {
            let s = t.to_string(context)?.to_std_string_escaped();
            if !s.is_empty() {
                tag = Some(truncate_utf8_copy(s, MAX_NOTIFICATION_TEXT_BYTES));
            }
        }
    }

    let title = truncate_utf8_copy(raw_title, MAX_NOTIFICATION_TEXT_BYTES);
    let body = truncate_utf8_copy(body, MAX_NOTIFICATION_TEXT_BYTES);

    if lookup_permission_state(context, "notifications") == "granted"
        && let Ok(mut host) = host_cell(context)
        && host.notifications.len() < MAX_NOTIFICATIONS
    {
        host.notifications.push(HostNotification {
            title: title.clone(),
            body: body.clone(),
            tag: tag.clone(),
        });
    }

    let mut instance = ObjectInitializer::new(context);
    instance.property(js_string!("title"), js_string!(title), Attribute::all());
    instance.property(js_string!("body"), js_string!(body), Attribute::all());
    instance.property(
        js_string!("tag"),
        js_string!(tag.unwrap_or_default()),
        Attribute::all(),
    );
    instance.function(
        native(|_, _, _| Ok(JsValue::undefined())),
        js_string!("close"),
        0,
    );
    Ok(JsValue::from(instance.build()))
}

fn notification_permission_getter(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let state = lookup_permission_state(context, "notifications");
    let label = notification_permission_label(&state);
    Ok(JsValue::from(js_string!(label)))
}

fn notification_request_permission(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let state = lookup_permission_state(context, "notifications");
    let label = notification_permission_label(&state);
    let result = JsValue::from(js_string!(label));
    if let Some(cb) = args.first().and_then(JsValue::as_callable) {
        let _ = cb.call(
            &JsValue::undefined(),
            std::slice::from_ref(&result),
            context,
        );
    }
    resolved_promise(result, context)
}

/// Installs global `Notification` constructor and static permission helpers (WHATWG Notifications §4).
pub(crate) fn install_notification_global(context: &mut Context) -> Result<(), JsError> {
    let ctor = FunctionObjectBuilder::new(context.realm(), native(notification_construct))
        .name("Notification")
        .length(2)
        .constructor(true)
        .build();
    let perm_getter =
        NativeFunction::from_fn_ptr(notification_permission_getter).to_js_function(context.realm());
    let perm_desc = boa_engine::property::PropertyDescriptor::builder()
        .get(perm_getter)
        .enumerable(true)
        .configurable(true)
        .build();
    let ctor_obj: JsObject = ctor.into();
    ctor_obj
        .define_property_or_throw(js_string!("permission"), perm_desc, context)
        .map_err(|e| JsError::Internal(e.to_string()))?;
    ctor_obj
        .set(
            js_string!("requestPermission"),
            JsValue::from(
                NativeFunction::from_fn_ptr(notification_request_permission)
                    .to_js_function(context.realm()),
            ),
            false,
            context,
        )
        .map_err(|e| JsError::Internal(e.to_string()))?;
    context
        .global_object()
        .set(
            js_string!("Notification"),
            JsValue::from(ctor_obj),
            false,
            context,
        )
        .map_err(|e| JsError::Internal(e.to_string()))?;
    Ok(())
}

fn window_print(_this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let win = JsValue::from(context.global_object());
    let _ = crate::events::dispatch_event_type(&win, "beforeprint", false, false, context);
    if let Ok(mut host) = host_cell(context) {
        host.print_requests = host.print_requests.saturating_add(1);
    }
    let _ = crate::events::dispatch_event_type(&win, "afterprint", false, false, context);
    Ok(JsValue::undefined())
}

/// Installs global `window.print()` (WHATWG HTML §8.9.2).
pub(crate) fn install_window_print(context: &mut Context) -> Result<(), JsError> {
    context
        .global_object()
        .set(
            js_string!("print"),
            JsValue::from(
                NativeFunction::from_fn_ptr(window_print).to_js_function(context.realm()),
            ),
            false,
            context,
        )
        .map_err(|e| JsError::Internal(e.to_string()))?;
    Ok(())
}

fn truncate_utf8_copy(mut text: String, max_bytes: usize) -> String {
    truncate_utf8(&mut text, max_bytes);
    text
}
