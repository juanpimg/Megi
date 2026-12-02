use super::*;

/// `new Image()` creates a detached HTML `<img>` element (DOM HTMLImageElement).
fn image_constructor(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let node =
        host_cell(context)?
            .document
            .create_element(Namespace::Html, "img".to_owned(), Vec::new());
    let wrapper = wrap_node(context, node)?;
    if let Some(src) = args.first().and_then(|value| value.as_string())
        && let Some(object) = wrapper.as_object()
    {
        let _ = object.set(js_string!("src"), js_string!(src), false, context);
    }
    Ok(wrapper)
}

/// WHATWG HTML §7.3.3: `Window` is an interface with an illegal constructor.
fn window_illegal_constructor(
    _this: &JsValue,
    _args: &[JsValue],
    _context: &mut Context,
) -> JsResult<JsValue> {
    Err(boa_engine::JsNativeError::typ()
        .with_message("Illegal constructor")
        .into())
}

/// Installs History/location, Web Storage and MutationObserver (round 24).
/// `new Element()` is illegal per Web IDL, but the constructor must exist for
/// `instanceof Element` and `Element.prototype` (#1877).
fn element_illegal_constructor(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    // Boa passes `new.target` (the constructor function) as `this` for `new`.
    // WHATWG HTML §3.2.3 step 1: NewTarget equal to the active function object is a TypeError.
    let html_constructor = context
        .global_object()
        .get(js_string!("HTMLElement"), context)
        .ok()
        .and_then(|value| value.as_object());
    if html_constructor
        .as_ref()
        .is_some_and(|constructor| JsValue::from(constructor.clone()).strict_equals(this))
    {
        return Err(boa_engine::JsNativeError::typ()
            .with_message("Illegal constructor")
            .into());
    }
    // Lookup the definition by constructor identity, before reading `.prototype`
    // (WHATWG HTML §3.2.3 steps 2-4; proxy get-count tests rely on this ordering).
    let registered = with_context_host(context, |host| {
        host.custom_elements
            .iter()
            .map(|(name, handle)| {
                (
                    name.clone(),
                    *handle,
                    host.custom_element_extends.get(name).cloned(),
                )
            })
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    let mut definition = None;
    for (name, handle, extends) in registered {
        if let Ok(constructor) = context
            .global_object()
            .get(js_string!(format!("__megi_ce_{handle}")), context)
            && constructor.strict_equals(this)
        {
            definition = Some((name, extends));
            break;
        }
    }
    let Some((name, extends)) = definition else {
        return Err(boa_engine::JsNativeError::typ()
            .with_message("Illegal constructor")
            .into());
    };
    // WHATWG Custom Elements §4.2: an upgrade reaction reuses the existing wrapper;
    // `super()` returns that object to the derived constructor instead of a new node.
    if let Some(target) =
        with_context_host(context, |host| host.custom_element_upgrade_target.take()).flatten()
    {
        let new_target_prototype = this
            .as_object()
            .filter(|object| object.is_callable())
            .and_then(|object| object.get(js_string!("prototype"), context).ok())
            .and_then(|value| value.as_object());
        let wrapper = wrap_node(context, target)?;
        if let (Some(object), Some(prototype)) =
            (wrapper.as_object(), new_target_prototype.as_ref())
        {
            object.set_prototype(Some(prototype.clone()));
        }
        return Ok(wrapper);
    }
    // WHATWG HTML §3.2.3: autonomous definitions require HTMLElement as the active
    // interface; customized built-ins require the interface for `extends`.
    let active_local_name = html_interface_local_name(this, context);
    match extends.as_deref() {
        None if !active_local_name.is_empty() => {
            return Err(boa_engine::JsNativeError::typ()
                .with_message("Custom element constructor does not extend HTMLElement")
                .into());
        }
        Some(expected) if expected != active_local_name => {
            return Err(boa_engine::JsNativeError::typ()
                .with_message(
                    "Custom element constructor does not extend the proper element interface",
                )
                .into());
        }
        _ => {}
    }
    // Read `.prototype` exactly once, after all sanity checks.
    let new_target_prototype = this
        .as_object()
        .filter(|object| object.is_callable())
        .and_then(|object| object.get(js_string!("prototype"), context).ok())
        .and_then(|value| value.as_object());
    let tag = extends.filter(|text| !text.is_empty()).unwrap_or(name);
    let node = with_context_host(context, |host| {
        host.document
            .create_element(Namespace::Html, tag.clone(), Vec::new())
    });
    if let Some(node) = node {
        let wrapper = wrap_node(context, node)?;
        // WHATWG Custom Elements §4.4.3: `new X()` must inherit from X.prototype,
        // not from HTMLElement.prototype (so `instanceof X` holds).
        if let (Some(object), Some(prototype)) =
            (wrapper.as_object(), new_target_prototype.as_ref())
        {
            object.set_prototype(Some(prototype.clone()));
        }
        return Ok(wrapper);
    }
    Err(boa_engine::JsNativeError::typ()
        .with_message("Illegal constructor")
        .into())
}

/// Resolves the HTML interface constructor active in a `super()` call by walking
/// `new.target`'s constructor prototype chain (WHATWG HTML §3.2.3). Returns an empty
/// string for HTMLElement itself, which is the autonomous custom element base.
fn html_interface_local_name(new_target: &JsValue, context: &mut Context) -> String {
    let interfaces = [
        ("HTMLElement", ""),
        ("HTMLParagraphElement", "p"),
        ("HTMLButtonElement", "button"),
        ("HTMLAddressElement", "address"),
        ("HTMLUnknownElement", ""),
        ("HTMLLinkElement", "link"),
    ];
    let mut known = Vec::new();
    for (global_name, local_name) in interfaces {
        if let Some(object) = context
            .global_object()
            .get(js_string!(global_name), context)
            .ok()
            .and_then(|value| value.as_object())
        {
            known.push((object, local_name));
        }
    }
    let mut current = new_target
        .as_object()
        .filter(|object| object.is_callable())
        .and_then(|object| object.prototype());
    while let Some(object) = current {
        for (candidate, local_name) in &known {
            if candidate == &object {
                return (*local_name).to_owned();
            }
        }
        current = object.prototype();
    }
    String::new()
}

pub(crate) fn install_browser_features(context: &mut Context) -> Result<(), JsError> {
    for name in [
        "__megi_history_state",
        "__megi_observer_callbacks",
        "__megi_observer_objects",
    ] {
        let array = JsArray::from_iter([], context);
        context
            .global_object()
            .set(js_string!(name), JsValue::from(array), false, context)
            .map_err(|error| JsError::Internal(error.to_string()))?;
    }
    let history = build_history(context)?;
    let location = build_location(context)?;
    let local_storage = build_storage(context, StorageKind::Local)?;
    let session_storage = build_storage(context, StorageKind::Session)?;
    for (name, value) in [
        ("history", JsValue::from(history)),
        ("location", JsValue::from(location)),
        ("localStorage", JsValue::from(local_storage)),
        ("sessionStorage", JsValue::from(session_storage)),
    ] {
        context
            .global_object()
            .set(js_string!(name), value, false, context)
            .map_err(|error| JsError::Internal(error.to_string()))?;
    }
    // F7-A11Y (partial): deterministic accessibility snapshot for embedders/tests.
    context
        .global_object()
        .set(
            js_string!("__megiAccessibilityTree"),
            JsValue::from(accessor_fn(context, accessibility_tree_snapshot)),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    // #1882: `self` aliases the global object and feature-detected DOM constructors exist.
    context
        .global_object()
        .set(
            js_string!("self"),
            JsValue::from(context.global_object()),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    // Web IDL §3.7.5: `EventTarget` needs a real `prototype` object so bundles can extend it.
    context
        .global_object()
        .set(
            js_string!("EventTarget"),
            build_event_target(context),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    // HTML §7.3.3: the realm's global is a Window, and Window.prototype inherits
    // EventTarget.prototype. Bundles feature-detect `window instanceof Window` and patch
    // `Window.prototype`, so the constructor and global prototype chain must exist.
    let event_target_proto = context
        .global_object()
        .get(js_string!("EventTarget"), context)
        .ok()
        .and_then(|value| value.as_object())
        .and_then(|constructor| constructor.get(js_string!("prototype"), context).ok())
        .and_then(|value| value.as_object());
    let mut window_builder =
        boa_engine::object::ConstructorBuilder::new(context, native(window_illegal_constructor));
    window_builder.name("Window").length(0).constructor(true);
    let window_constructor = window_builder.build().constructor();
    if let Some(prototype) = window_constructor
        .get(js_string!("prototype"), context)
        .ok()
        .and_then(|value| value.as_object())
    {
        if let Some(parent) = event_target_proto {
            let _ = prototype.set_prototype(Some(parent));
        }
        let _ = context.global_object().set_prototype(Some(prototype));
    }
    context
        .global_object()
        .set(
            js_string!("Window"),
            JsValue::from(window_constructor),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    let image_ctor = FunctionObjectBuilder::new(context.realm(), native(image_constructor))
        .name(js_string!("Image"))
        .length(0)
        .constructor(true)
        .build();
    context
        .global_object()
        .set(
            js_string!("Image"),
            JsValue::from(image_ctor),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    // #1877/#1882: a global `Element` constructor with a real `.prototype` object.
    // `FunctionObjectBuilder::constructor(true)` does NOT create `prototype` in Boa 0.22;
    // `ConstructorBuilder` does, so `instanceof Element` works.
    let mut element_builder =
        boa_engine::object::ConstructorBuilder::new(context, native(element_illegal_constructor));
    element_builder.name("Element").length(0).constructor(true);
    let element_constructor = element_builder.build();
    context
        .global_object()
        .set(
            js_string!("Element"),
            JsValue::from(element_constructor.constructor()),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    // WHATWG DOM §4.9: the prelude installs the validating `Element.prototype.attachShadow`
    // on top of this native entry point (it needs to throw real DOMExceptions).
    let _ = context.register_global_builtin_callable(
        js_string!("__megi_slot_assigned_nodes_native"),
        0,
        native(crate::runtime::slot_assigned_nodes),
    );
    let _ = context.register_global_builtin_callable(
        js_string!("__megi_assigned_slot_native"),
        0,
        native(crate::runtime::node_assigned_slot_get),
    );
    let _ = context.register_global_builtin_callable(
        js_string!("__megi_attach_shadow_native"),
        1,
        native(crate::runtime::node_attach_shadow),
    );
    let _ = context.register_global_builtin_callable(
        js_string!("__megi_shadow_root_native"),
        0,
        native(crate::runtime::node_shadow_root_get),
    );
    // #1915: `HTMLElement` is a subclass of Element; element wrappers inherit from
    // its prototype so both `instanceof Element` and `instanceof HTMLElement` hold.
    let element_proto = element_constructor
        .constructor()
        .get(js_string!("prototype"), context)?;
    // #2245: Element.prototype must expose the DOM query methods so libraries
    // that call `Element.prototype.querySelectorAll.call(el, sel)` work.
    if let Some(proto) = element_proto.as_object() {
        for (name, function, length) in [
            (
                "querySelector",
                crate::runtime::node_query_selector
                    as fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>,
                1usize,
            ),
            (
                "querySelectorAll",
                crate::runtime::node_query_selector_all,
                1,
            ),
        ] {
            let _ = proto.set(
                js_string!(name),
                JsValue::from(
                    boa_engine::object::FunctionObjectBuilder::new(
                        context.realm(),
                        native(function),
                    )
                    .name(name)
                    .length(length)
                    .build(),
                ),
                false,
                context,
            );
        }
    }
    let mut html_builder =
        boa_engine::object::ConstructorBuilder::new(context, native(element_illegal_constructor));
    html_builder.name("HTMLElement").length(0).constructor(true);
    let html_constructor = html_builder.build();
    if let (Some(html_proto), Some(element_proto)) = (
        html_constructor
            .constructor()
            .get(js_string!("prototype"), context)?
            .as_object(),
        element_proto.as_object(),
    ) {
        let _ = html_proto.set_prototype(Some(element_proto.clone()));
    }
    context
        .global_object()
        .set(
            js_string!("HTMLElement"),
            JsValue::from(html_constructor.constructor()),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;

    let constructor =
        FunctionObjectBuilder::new(context.realm(), native(mutation_observer_constructor))
            .name(js_string!("MutationObserver"))
            .length(1)
            .constructor(true)
            .build();
    let intersection_constructor =
        FunctionObjectBuilder::new(context.realm(), native(intersection_observer_constructor))
            .name(js_string!("IntersectionObserver"))
            .length(1)
            .constructor(true)
            .build();
    let worker_constructor =
        FunctionObjectBuilder::new(context.realm(), native(worker_constructor))
            .name(js_string!("Worker"))
            .length(1)
            .constructor(true)
            .build();
    context
        .global_object()
        .set(
            js_string!("Worker"),
            JsValue::from(worker_constructor),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    context
        .global_object()
        .set(
            js_string!("MutationObserver"),
            JsValue::from(constructor),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    context
        .global_object()
        .set(
            js_string!("IntersectionObserver"),
            JsValue::from(intersection_constructor),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    let text_encoder = build_text_encoder(context);
    let text_decoder = build_text_decoder(context);
    context
        .global_object()
        .set(
            js_string!("TextEncoder"),
            JsValue::from(text_encoder),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    context
        .global_object()
        .set(
            js_string!("TextDecoder"),
            JsValue::from(text_decoder),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    let navigator = build_navigator(context);
    let performance = build_performance(context);
    let crypto = build_crypto(context);
    for (name, value) in [
        ("navigator", JsValue::from(navigator)),
        ("performance", JsValue::from(performance)),
        ("crypto", JsValue::from(crypto)),
    ] {
        context
            .global_object()
            .set(js_string!(name), value, false, context)
            .map_err(|error| JsError::Internal(error.to_string()))?;
    }
    install_notification_global(context)?;
    install_window_print(context)?;
    crate::runtime::webgpu::install_webgpu_constants(context)?;
    crate::runtime::webrtc::install_webrtc_globals(context)?;
    install_frame_globals(context)?;
    Ok(())
}

pub(crate) fn build_history(context: &mut Context) -> Result<JsObject, JsError> {
    let mut init = ObjectInitializer::new(context);
    init.function(native(history_push_state), js_string!("pushState"), 3);
    init.function(native(history_replace_state), js_string!("replaceState"), 3);
    init.function(native(history_back), js_string!("back"), 0);
    init.function(native(history_forward), js_string!("forward"), 0);
    init.function(native(history_go), js_string!("go"), 1);
    let history = init.build();
    define_accessor(context, &history, "length", history_length_get, None)?;
    define_accessor(context, &history, "state", history_state_get, None)?;
    Ok(history)
}

pub(crate) fn build_location(context: &mut Context) -> Result<JsObject, JsError> {
    let mut init = ObjectInitializer::new(context);
    init.function(native(location_assign), js_string!("assign"), 1);
    init.function(native(location_replace), js_string!("replace"), 1);
    init.function(native(location_reload), js_string!("reload"), 0);
    // #1935: `String(location)` / `new URL('.', location)` need a string representation.
    init.function(native(location_href_get), js_string!("toString"), 0);
    init.function(native(location_href_get), js_string!("valueOf"), 0);
    let location = init.build();
    for (name, getter, setter) in [
        (
            "href",
            location_href_get as NativeFn,
            Some(location_href_set as NativeFn),
        ),
        ("pathname", location_pathname_get as NativeFn, None),
        ("search", location_search_get as NativeFn, None),
        ("hash", location_hash_get as NativeFn, None),
        ("origin", location_origin_get as NativeFn, None),
        ("protocol", location_protocol_get as NativeFn, None),
        ("host", location_host_get as NativeFn, None),
        ("hostname", location_hostname_get as NativeFn, None),
    ] {
        let get = accessor_fn(context, getter);
        let descriptor = match setter {
            Some(setter) => {
                let set = accessor_fn(context, setter);
                PropertyDescriptor::builder()
                    .get(JsValue::from(get))
                    .set(JsValue::from(set))
                    .enumerable(true)
                    .configurable(true)
                    .build()
            }
            None => PropertyDescriptor::builder()
                .get(JsValue::from(get))
                .enumerable(true)
                .configurable(true)
                .build(),
        };
        location
            .define_property_or_throw(js_string!(name), descriptor, context)
            .map_err(|error| JsError::Internal(error.to_string()))?;
    }
    Ok(location)
}

pub(crate) fn define_accessor(
    context: &mut Context,
    object: &JsObject,
    name: &str,
    getter: NativeFn,
    setter: Option<NativeFn>,
) -> Result<(), JsError> {
    let get = accessor_fn(context, getter);
    let descriptor = match setter {
        Some(setter) => {
            let set = accessor_fn(context, setter);
            PropertyDescriptor::builder()
                .get(JsValue::from(get))
                .set(JsValue::from(set))
                .enumerable(true)
                .configurable(true)
                .build()
        }
        None => PropertyDescriptor::builder()
            .get(JsValue::from(get))
            .enumerable(true)
            .configurable(true)
            .build(),
    };
    object
        .define_property_or_throw(js_string!(name), descriptor, context)
        .map_err(|error| JsError::Internal(error.to_string()))?;
    Ok(())
}

pub(crate) fn build_storage(context: &mut Context, kind: StorageKind) -> Result<JsObject, JsError> {
    let mut init = ObjectInitializer::new(context);
    init.function(native(storage_get_item), js_string!("getItem"), 1);
    init.function(native(storage_set_item), js_string!("setItem"), 2);
    init.function(native(storage_remove_item), js_string!("removeItem"), 1);
    init.function(native(storage_clear), js_string!("clear"), 0);
    init.function(native(storage_key), js_string!("key"), 1);
    let storage = init.build();
    storage
        .set(
            js_string!("__megi_storage_kind"),
            JsValue::from(kind == StorageKind::Session),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    define_accessor(context, &storage, "length", storage_length_get, None)?;
    Ok(storage)
}

pub(crate) fn build_console(context: &mut Context) -> JsObject {
    let mut init = ObjectInitializer::new(context);
    let methods: [(&str, NativeFn); 8] = [
        ("log", console_log),
        ("info", console_info),
        ("warn", console_warn),
        ("error", console_error),
        ("debug", console_debug),
        ("assert", console_assert),
        ("table", console_table),
        ("dir", console_debug),
    ];
    for (name, function) in methods {
        init.function(native(function), js_string!(name), 0);
    }
    init.build()
}

pub(crate) fn console_log(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    record_console(this, args, context, "log")
}
pub(crate) fn console_info(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    record_console(this, args, context, "info")
}
pub(crate) fn console_warn(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    record_console(this, args, context, "warn")
}
pub(crate) fn console_error(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    record_console(this, args, context, "error")
}
pub(crate) fn console_debug(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    record_console(this, args, context, "debug")
}
pub(crate) fn console_table(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    record_console(this, args, context, "table")
}

/// `console.assert(condition, ...)` — logs only when the condition is falsy.
pub(crate) fn console_assert(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let truthy = args
        .first()
        .map(|value| value.to_boolean())
        .unwrap_or(false);
    if truthy {
        return Ok(JsValue::undefined());
    }
    let rest = args.get(1..).unwrap_or_default();
    let mut parts = vec!["Assertion failed".to_string()];
    for argument in rest {
        parts.push(match argument.to_string(context) {
            Ok(text) => text.to_std_string_escaped(),
            Err(_) => "<unprintable>".to_string(),
        });
    }
    let message = parts.join(" ");
    let _ = with_context_host(context, |host| {
        host.push_console(ConsoleEntry {
            level: "assert".to_string(),
            message,
        })
    });
    Ok(JsValue::undefined())
}

/// `console.*` — space-joined argument stringification into the capture buffer.
pub(crate) fn record_console(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
    level: &str,
) -> JsResult<JsValue> {
    let mut parts = Vec::with_capacity(args.len());
    for argument in args {
        let mut text = match argument.to_string(context) {
            Ok(text) => text.to_std_string_escaped(),
            Err(_) => "<unprintable>".to_string(),
        };
        // Append the stack trace when an Error is logged, so site failures can
        // be traced back to their source (#audit).
        let stack = argument
            .as_object()
            .and_then(|object| object.get(js_string!("stack"), context).ok())
            .and_then(|stack| stack.as_string())
            .map(|stack_text| stack_text.to_std_string_escaped())
            .filter(|stack| !stack.is_empty() && !text.contains(stack));
        if let Some(stack) = stack {
            text = format!("{text}\n{stack}");
        }
        parts.push(text);
    }
    let message = parts.join(" ");
    let level = level.to_string();
    let _ = with_context_host(context, |host| {
        host.push_console(ConsoleEntry { level, message })
    });
    Ok(JsValue::undefined())
}

/// DOM `DOMImplementation.createHTMLDocument(title)` — returns a minimal
/// document whose `body` is a real element wrapper (with `innerHTML`/`childNodes`),
/// enough for library feature detection such as jQuery 3.5.1 (#1880).
fn document_impl_create_html_document(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let body = with_context_host(context, |host| {
        host.document
            .create_element(Namespace::Html, "body".to_owned(), Vec::new())
    })
    .ok_or_else(|| js_error("no active JavaScript host"))?;
    let body = wrap_node(context, body)?;
    let mut init = ObjectInitializer::new(context);
    init.property(js_string!("body"), body, Attribute::all());
    Ok(JsValue::from(init.build()))
}

/// Builds the `document.implementation` host object (DOMImplementation).
fn build_document_implementation(context: &mut Context) -> JsObject {
    let create = accessor_fn(context, document_impl_create_html_document);
    let has_feature = accessor_fn(context, document_impl_has_feature);
    let mut init = ObjectInitializer::new(context);
    init.property(js_string!("createHTMLDocument"), create, Attribute::all());
    init.property(js_string!("hasFeature"), has_feature, Attribute::all());
    init.build()
}

/// `DOMImplementation.hasFeature(feature, version)` (DOM §4.5.1).
///
/// The method is obsolete but still present in every browser, which answers
/// `true` for each query. Modernizr 3.6 calls it unconditionally while
/// detecting SVG support, so a missing method aborted the whole bundle on
/// torproject.org.
fn document_impl_has_feature(
    _this: &JsValue,
    _args: &[JsValue],
    _context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(true))
}

/// Builds the `document` host object.
pub(crate) fn build_document_object(context: &mut Context) -> JsObject {
    let pick = |context: &mut Context,
                get: fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>| {
        accessor_fn(context, get)
    };
    let document_element = pick(context, document_element);
    // CSSOM View §7.1 / §8.1: `compatMode` and the element the viewport scrolls.
    // mdBook's `controllPosition()` reads `document.scrollingElement.scrollTop` on
    // load, so an absent attribute took down `book-*.js` on doc.rust-lang.org/book/.
    let compat_mode = pick(context, document_compat_mode);
    let scrolling_element = pick(context, document_scrolling_element);
    let document_current_script = pick(context, document_current_script);
    let document_body = pick(context, document_body);
    let document_head = pick(context, document_head);
    let title_get = pick(context, document_title_get);
    let title_set = pick(context, document_title_set);
    let adopted_style_sheets_get = pick(context, document_adopted_style_sheets_get);
    let adopted_style_sheets_set = pick(context, document_adopted_style_sheets_set);
    let style_sheets_get = pick(context, document_style_sheets_get);
    let url = pick(context, document_url);
    // HTML §7.1.1.2: libraries read `document.domain` to derive a cookie domain and throw
    // when it is nullish, which takes down the whole bundle.
    let domain_get = pick(context, document_domain_get);
    let domain_set = pick(context, document_domain_set);
    let ready_state = pick(context, document_ready_state);
    // HTML §7.3.3: `document.defaultView` is the realm's WindowProxy. jQuery's offset
    // getter and countless analytics bundles read `ownerDocument.defaultView`.
    let default_view = pick(context, document_default_view);
    let inline_accessors: Vec<(
        &'static str,
        boa_engine::object::builtins::JsFunction,
        boa_engine::object::builtins::JsFunction,
    )> = crate::events::inline_node_accessors()
        .into_iter()
        .map(|(name, get, set)| (name, accessor_fn(context, get), accessor_fn(context, set)))
        .collect();
    let active_element = pick(context, document_active_element);
    // DOM: `document` is a Node, so it exposes `childNodes` (#1880). jQuery's
    // Sizzle initialization calls `Array.prototype.slice.call(document.childNodes)`;
    // without this accessor the value is undefined and the whole library aborts.
    let child_nodes = pick(context, node_child_nodes);
    // WHATWG DOM §4.2.6: `Document` includes `ParentNode`, so
    // `document.firstElementChild` is the root element. github.com's scroll handler
    // reads `document.firstElementChild.classList` on every scroll event; the value
    // being `undefined` aborted the handler with
    // `TypeError: cannot convert 'null' or 'undefined' to object`.
    let first_element_child = pick(context, node_first_element_child);
    // WHATWG DOM §4.2.6/§4.2.7/§4.4: `Document` includes `ParentNode`, so the rest of the
    // mixin reads the same element-only collection as `firstElementChild`. Generic tree
    // walkers start at `document` and read `children`/`childElementCount`/`lastElementChild`;
    // `parentElement` is `null` because the document's parent is not an element.
    let parent_node_accessors = [
        ("children", pick(context, node_children)),
        ("childElementCount", pick(context, node_child_element_count)),
        ("lastElementChild", pick(context, node_last_element_child)),
        ("parentElement", pick(context, node_parent_element)),
    ];
    // WHATWG DOM: `document.nodeType` is 9 (DOCUMENT_NODE). jQuery's setDocument()
    // gates initialization on `9 === a.nodeType`, so omitting it aborts the library (#1880).
    let node_type = pick(context, node_node_type);
    // DOM §4.4: `document` is a `Node`, so `document.nodeName` is `#document`.
    let node_name = pick(context, node_node_name);
    // #2245: document.location (alias of window.location) is read by paywall
    // bundles as `document.location.protocol`.
    let document_location = build_location(context).ok();
    let implementation = build_document_implementation(context);
    let cookie_get = pick(context, document_cookie_get);
    let cookie_set = pick(context, document_cookie_set);
    // WHATWG DOM: `document` is itself a Node. Expose the root's handle so
    // MutationObserver.observe(document) and other node APIs accept it (#1905).
    let root_handle = with_context_host(context, |host| {
        let root = host.document.root();
        host.handle_for(root).ok()
    })
    .flatten();

    let mut init = ObjectInitializer::new(context);
    // Methods.
    for (name, length, function) in [
        (
            "write",
            1usize,
            document_write as fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>,
        ),
        ("writeln", 1, document_writeln),
        ("contains", 1, node_contains),
        ("isSameNode", 1, node_is_same_node),
        // WHATWG DOM §4.4: `document` is a `Node`, so it answers `getRootNode()`
        // (which is the document itself) and the composed walk reaches it.
        ("getRootNode", 0, node_get_root_node),
        ("getElementById", 1, document_get_element_by_id),
        ("getElementsByTagName", 1, document_get_elements_by_tag_name),
        (
            "getElementsByClassName",
            1,
            document_get_elements_by_class_name,
        ),
        ("getElementsByName", 1, document_get_elements_by_name),
        ("querySelector", 1, document_query_selector),
        ("querySelectorAll", 1, document_query_selector_all),
        ("createElement", 1, document_create_element),
        ("createElementNS", 2, document_create_element_ns),
        ("createTextNode", 1, document_create_text_node),
        ("createComment", 1, document_create_comment),
        ("createTreeWalker", 1, document_create_tree_walker),
        (
            "createProcessingInstruction",
            2,
            document_create_processing_instruction,
        ),
        (
            "createDocumentFragment",
            0,
            document_create_document_fragment,
        ),
        ("normalize", 0, document_normalize),
        (
            "compareDocumentPosition",
            1,
            document_compare_document_position,
        ),
        ("toString", 0, document_url),
        ("valueOf", 0, document_url),
    ] {
        init.function(native(function), js_string!(name), length);
    }
    // Properties.
    init.accessor(
        js_string!("documentElement"),
        Some(document_element),
        None,
        Attribute::all(),
    );
    // CSSOM View §7.1 / §8.1: the document's compatibility mode and the element the
    // viewport scrolls (mdBook reads `document.scrollingElement.scrollTop` on load).
    init.accessor(
        js_string!("compatMode"),
        Some(compat_mode),
        None,
        Attribute::all(),
    );
    init.accessor(
        js_string!("scrollingElement"),
        Some(scrolling_element),
        None,
        Attribute::all(),
    );
    init.accessor(
        js_string!("currentScript"),
        Some(document_current_script),
        None,
        Attribute::all(),
    );
    init.accessor(
        js_string!("body"),
        Some(document_body),
        None,
        Attribute::all(),
    );
    init.accessor(
        js_string!("head"),
        Some(document_head),
        None,
        Attribute::all(),
    );
    init.accessor(
        js_string!("title"),
        Some(title_get),
        Some(title_set),
        Attribute::all(),
    );
    // CSSOM §3.1: constructed stylesheets adopted by this document.
    init.accessor(
        js_string!("adoptedStyleSheets"),
        Some(adopted_style_sheets_get),
        Some(adopted_style_sheets_set),
        Attribute::all(),
    );
    init.accessor(
        js_string!("styleSheets"),
        Some(style_sheets_get),
        None,
        Attribute::all(),
    );
    init.accessor(
        js_string!("activeElement"),
        Some(active_element),
        None,
        Attribute::all(),
    );
    init.accessor(
        js_string!("childNodes"),
        Some(child_nodes),
        None,
        Attribute::all(),
    );
    init.accessor(
        js_string!("firstElementChild"),
        Some(first_element_child),
        None,
        Attribute::all(),
    );
    for (name, get) in parent_node_accessors {
        init.accessor(js_string!(name), Some(get), None, Attribute::all());
    }
    if let Some(document_location) = document_location {
        init.property(
            js_string!("location"),
            JsValue::from(document_location),
            Attribute::all(),
        );
    }
    init.accessor(
        js_string!("nodeType"),
        Some(node_type),
        None,
        Attribute::all(),
    );
    init.accessor(
        js_string!("nodeName"),
        Some(node_name),
        None,
        Attribute::all(),
    );
    init.property(
        js_string!("implementation"),
        JsValue::from(implementation),
        Attribute::all(),
    );
    init.accessor(
        js_string!("cookie"),
        Some(cookie_get),
        Some(cookie_set),
        Attribute::all(),
    );
    init.accessor(js_string!("URL"), Some(url), None, Attribute::all());
    init.accessor(
        js_string!("domain"),
        Some(domain_get),
        Some(domain_set),
        Attribute::all(),
    );
    init.accessor(
        js_string!("readyState"),
        Some(ready_state),
        None,
        Attribute::all(),
    );
    init.accessor(
        js_string!("defaultView"),
        Some(default_view),
        None,
        Attribute::all(),
    );
    init.property(js_string!("__megi_document"), true, Attribute::all());
    if let Some(handle) = root_handle {
        init.property(
            js_string!("__megi_node"),
            JsValue::from(f64::from(handle)),
            Attribute::all(),
        );
    }
    for (name, length, function) in crate::events::node_methods() {
        init.function(native(function), js_string!(name), length);
    }
    for (name, get, set) in inline_accessors {
        init.accessor(js_string!(name), Some(get), Some(set), Attribute::all());
    }
    init.function(native(document_close), js_string!("close"), 0);
    init.build()
}
