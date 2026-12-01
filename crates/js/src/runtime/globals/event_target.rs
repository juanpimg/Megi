use super::*;

/// Builds the `EventTarget` interface object.
///
/// Web IDL §3.7.5 requires every interface object to own a `prototype` object; ECMA-262
/// §15.7.1 then reads it as `superclass.prototype` when a class extends the interface, so
/// `class X extends EventTarget {}` needs it to be an object. Boa 0.22's
/// `FunctionObjectBuilder::constructor(true)` does not create `prototype`, while
/// `ConstructorBuilder` does (the same reason `Element` uses it, #1877).
pub(crate) fn build_event_target(context: &mut Context) -> JsValue {
    let mut builder =
        boa_engine::object::ConstructorBuilder::new(context, native(event_target_constructor));
    builder.name("EventTarget").length(0).constructor(true);
    JsValue::from(builder.build().constructor())
}

/// Web IDL §3.7.2: `EventTarget` is a non-callback, non-`[LegacyNoInterfaceObject]`
/// interface, so `new EventTarget()` constructs an ordinary object instead of throwing.
/// Real bundles subclass it (`class PopoverTarget extends EventTarget { super() }`).
fn event_target_constructor(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let prototype = context
        .global_object()
        .get(js_string!("EventTarget"), context)
        .ok()
        .and_then(|value| value.as_object())
        .and_then(|constructor| constructor.get(js_string!("prototype"), context).ok())
        .and_then(|value| value.as_object());
    let object = ObjectInitializer::new(context).build();
    if let Some(prototype) = prototype {
        let _ = object.set_prototype(Some(prototype));
    }
    Ok(JsValue::from(object))
}
