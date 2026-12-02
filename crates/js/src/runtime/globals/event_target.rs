use super::*;

use crate::events::{add_listener, dispatch_event, remove_listener};

/// Builds the `EventTarget` interface object.
///
/// Web IDL §3.7.5 requires every interface object to own a `prototype` object; ECMA-262
/// §15.7.1 then reads it as `superclass.prototype` when a class extends the interface, so
/// `class X extends EventTarget {}` needs it to be an object. Boa 0.22's
/// `FunctionObjectBuilder::constructor(true)` does not create `prototype`, while
/// `ConstructorBuilder` does (the same reason `Element` uses it, #1877).
///
/// DOM §2.6 also gives the prototype `addEventListener`, `removeEventListener` and
/// `dispatchEvent`: real bundles subclass `EventTarget` and call them on their own
/// instances (`class CartModel extends EventTarget { … }` then
/// `this.addEventListener('cartUpdated', …)`), which used to fail with
/// `TypeError: not a callable function` because the methods existed only on `window`,
/// `document` and node wrappers.
pub(crate) fn build_event_target(context: &mut Context) -> JsValue {
    let mut builder =
        boa_engine::object::ConstructorBuilder::new(context, native(event_target_constructor));
    builder.name("EventTarget").length(0).constructor(true);
    let constructor = builder.build().constructor();
    if let Some(prototype) = constructor
        .get(js_string!("prototype"), context)
        .ok()
        .and_then(|value| value.as_object())
    {
        for (name, length, function) in [
            ("addEventListener", 2usize, add_listener as NativeFn),
            ("removeEventListener", 2, remove_listener),
            ("dispatchEvent", 1, dispatch_event),
        ] {
            let callback = FunctionObjectBuilder::new(context.realm(), native(function))
                .name(js_string!(name))
                .length(length)
                .build();
            let _ = prototype.define_property_or_throw(
                js_string!(name),
                PropertyDescriptor::builder()
                    .value(JsValue::from(callback))
                    .writable(true)
                    .enumerable(true)
                    .configurable(true)
                    .build(),
                context,
            );
        }
    }
    JsValue::from(constructor)
}

/// Web IDL §3.7.2: `EventTarget` is a non-callback, non-`[LegacyNoInterfaceObject]`
/// interface, so `new EventTarget()` constructs an ordinary object instead of throwing.
/// Real bundles subclass it (`class PopoverTarget extends EventTarget { super() }`).
fn event_target_constructor(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    // ECMA-262 §10.1.13 (GetPrototypeFromConstructor): a derived constructor's `super()`
    // passes the derived class as `newTarget`, and the instance must inherit
    // `newTarget.prototype`. Reading `EventTarget.prototype` unconditionally dropped every
    // subclass method (`class CartModel extends EventTarget { addToCart(){} }` came out as a
    // bare EventTarget, so `this.addToCart.bind(this)` threw inside the constructor).
    let prototype = new_target_prototype(this, "EventTarget", context);
    let object = ObjectInitializer::new(context).build();
    if let Some(prototype) = prototype {
        let _ = object.set_prototype(Some(prototype));
    }
    register_standalone_target(&object, context)?;
    Ok(JsValue::from(object))
}

/// Gives a standalone `EventTarget` a realm-local id and publishes it so listeners and
/// dispatch can reach the object back (DOM §2.6). The registry keeps a strong reference:
/// the table lives as long as the realm, so a page that creates thousands of targets does
/// keep them alive; that is the same lifetime the listener table already has.
fn register_standalone_target(object: &JsObject, context: &mut Context) -> JsResult<()> {
    let registry = context
        .global_object()
        .get(js_string!("__megi_target_objects"), context);
    let registry = match registry.ok().and_then(|value| value.as_object()) {
        Some(registry) => registry,
        None => {
            let array = JsArray::from_iter([], context);
            let _ = context.global_object().set(
                js_string!("__megi_target_objects"),
                JsValue::from(array.clone()),
                false,
                context,
            );
            JsObject::from(array)
        }
    };
    let next = registry
        .get(js_string!("length"), context)
        .ok()
        .and_then(|value| value.as_number())
        .unwrap_or(0.0) as u64;
    registry.set(next, JsValue::from(object.clone()), false, context)?;
    object.define_property_or_throw(
        js_string!("__megi_target_id"),
        PropertyDescriptor::builder()
            .value(JsValue::from(next as f64))
            .writable(false)
            .enumerable(false)
            .configurable(false)
            .build(),
        context,
    )?;
    Ok(())
}

/// Reads `newTarget.prototype`, falling back to the named interface's prototype.
pub(crate) fn new_target_prototype(
    new_target: &JsValue,
    interface: &str,
    context: &mut Context,
) -> Option<JsObject> {
    if let Some(prototype) = new_target
        .as_object()
        .filter(|object| object.is_callable())
        .and_then(|constructor| constructor.get(js_string!("prototype"), context).ok())
        .and_then(|value| value.as_object())
    {
        return Some(prototype);
    }
    context
        .global_object()
        .get(js_string!(interface), context)
        .ok()
        .and_then(|value| value.as_object())
        .and_then(|constructor| constructor.get(js_string!("prototype"), context).ok())
        .and_then(|value| value.as_object())
}
