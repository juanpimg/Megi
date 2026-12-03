use super::*;

/// Builds the `navigator` host object.
pub(crate) fn build_navigator(context: &mut Context) -> JsObject {
    let languages = JsArray::from_iter([JsValue::from(js_string!("en-US"))], context);
    let plugins = JsArray::from_iter([], context);
    let permissions = build_permissions(context);
    let gpu = crate::runtime::webgpu::build_navigator_gpu(context);
    let xr = crate::runtime::webxr::build_navigator_xr(context);
    let mut init = ObjectInitializer::new(context);
    init.property(
        js_string!("userAgent"),
        js_string!("Megi/1.0"),
        Attribute::all(),
    );
    init.property(
        js_string!("language"),
        js_string!("en-US"),
        Attribute::all(),
    );
    init.property(
        js_string!("languages"),
        JsValue::from(languages),
        Attribute::all(),
    );
    init.property(js_string!("onLine"), JsValue::from(true), Attribute::all());
    init.property(
        js_string!("hardwareConcurrency"),
        JsValue::from(1),
        Attribute::all(),
    );
    init.property(
        js_string!("platform"),
        js_string!("Linux x86_64"),
        Attribute::all(),
    );
    // Legacy NavigatorID members: `navigator.appName.indexOf(...)` is how ace.js, jQuery UI
    // and friends sniff the engine, so leaving them undefined aborts a whole bundle with
    // "cannot convert 'null' or 'undefined' to object" (HTML §8.1.1 "NavigatorID").
    init.property(
        js_string!("appName"),
        js_string!("Netscape"),
        Attribute::all(),
    );
    init.property(
        js_string!("appVersion"),
        js_string!("5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Megi/1.0"),
        Attribute::all(),
    );
    init.property(
        js_string!("appCodeName"),
        js_string!("Mozilla"),
        Attribute::all(),
    );
    init.property(js_string!("vendor"), js_string!("Megi"), Attribute::all());
    init.property(js_string!("product"), js_string!("Gecko"), Attribute::all());
    init.property(
        js_string!("plugins"),
        JsValue::from(plugins),
        Attribute::all(),
    );
    init.property(
        js_string!("permissions"),
        JsValue::from(permissions),
        Attribute::all(),
    );
    init.property(js_string!("gpu"), JsValue::from(gpu), Attribute::all());
    init.property(js_string!("xr"), JsValue::from(xr), Attribute::all());
    init.function(
        native(|_this, _args, _context| Ok(JsValue::from(true))),
        js_string!("sendBeacon"),
        0,
    );
    init.build()
}

/// Builds the `crypto` host object.
pub(crate) fn build_crypto(context: &mut Context) -> JsObject {
    // Web Crypto §14: `crypto.subtle` is a SubtleCrypto. Full digest/encrypt/etc.
    // are out of scope; expose a stub whose methods return rejected promises so
    // bundles that feature-detect or call it keep running.
    let subtle = {
        let mut init = ObjectInitializer::new(context);
        for name in [
            "digest",
            "encrypt",
            "decrypt",
            "sign",
            "verify",
            "generateKey",
            "deriveKey",
            "deriveBits",
            "importKey",
            "exportKey",
            "wrapKey",
            "unwrapKey",
        ] {
            let method_name = name;
            init.function(
                native(move |_this, _args, context| {
                    let mut init = ObjectInitializer::new(context);
                    init.function(
                        native(|_this, args, context| {
                            if let Some(cb) = args.get(1).and_then(|v| v.as_callable()) {
                                let _ = cb.call(
                                    &JsValue::undefined(),
                                    &[JsValue::from(js_string!("NotSupportedError"))],
                                    context,
                                );
                            } else if let Some(cb) = args.first().and_then(|v| v.as_callable()) {
                                let _ = cb.call(
                                    &JsValue::undefined(),
                                    &[JsValue::from(js_string!("NotSupportedError"))],
                                    context,
                                );
                            }
                            Ok(JsValue::undefined())
                        }),
                        js_string!("then"),
                        2,
                    );
                    Ok(JsValue::from(init.build()))
                }),
                js_string!(method_name),
                1,
            );
        }
        init.build()
    };
    let mut init = ObjectInitializer::new(context);
    init.function(
        native(|_this, args, context| {
            let array = args.first().cloned().unwrap_or(JsValue::undefined());
            let obj = array
                .as_object()
                .ok_or_else(|| js_error("getRandomValues requires a typed array"))?;
            // #2251: Web Crypto §4.1.1 requires a cryptographically secure RNG.
            // getrandom uses the OS CSPRNG (getrandom(2)/RtlGenRand/etc.).
            let len = obj
                .get(js_string!("length"), context)
                .ok()
                .and_then(|v| v.to_number(context).ok())
                .unwrap_or(0.0) as usize;
            let mut bytes = vec![0u8; len];
            if let Err(error) = getrandom::fill(&mut bytes) {
                return Err(js_error(format!("getRandomValues failed: {error}")));
            }
            for (i, byte) in bytes.into_iter().enumerate() {
                let _ = obj.set(
                    js_string!(i.to_string()),
                    JsValue::from(byte as i32),
                    false,
                    context,
                );
            }
            Ok(array)
        }),
        js_string!("getRandomValues"),
        1,
    );
    init.function(
        native(|_this, _args, _context| {
            // Generate a v4 UUID from the OS CSPRNG (#2251).
            let mut bytes = [0u8; 16];
            if let Err(error) = getrandom::fill(&mut bytes) {
                return Err(js_error(format!("randomUUID failed: {error}")));
            }
            bytes[6] = (bytes[6] & 0x0f) | 0x40;
            bytes[8] = (bytes[8] & 0x3f) | 0x80;
            let hex: String = bytes.iter().map(|b| format!("{:02x}", b)).collect();
            let uuid = format!(
                "{}-{}-{}-{}-{}",
                &hex[0..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..32]
            );
            Ok(JsValue::from(js_string!(uuid)))
        }),
        js_string!("randomUUID"),
        0,
    );
    init.property(
        js_string!("subtle"),
        JsValue::from(subtle),
        Attribute::all(),
    );
    init.build()
}

/// Links a host-constructed instance to its interface prototype object.
///
/// ECMA-262 §10.2.2 (`[[Construct]]`) gives the new ordinary object the `[[Prototype]]`
/// read from `newTarget.prototype`, and Web IDL §3.7.5 puts the interface prototype
/// object (with `decode`, `encode`, ...) on exactly that property. A host constructor
/// that builds its instance by hand has to perform the link itself; otherwise instance
/// methods are `undefined` and `new TextDecoder().decode(...)` throws
/// `TypeError: not a callable function`.
pub(crate) fn with_interface_prototype(
    context: &mut Context,
    constructor_name: &str,
    new_target: &JsValue,
    instance: JsObject,
) -> JsValue {
    // ECMA-262 §10.1.13: `new Sub()` inherits `Sub.prototype`, not the base interface's.
    let prototype =
        super::event_target::new_target_prototype(new_target, constructor_name, context);
    if let Some(prototype) = prototype {
        let _ = instance.set_prototype(Some(prototype));
    }
    JsValue::from(instance)
}

/// Builds the `TextEncoder` constructor.
pub(crate) fn build_text_encoder(context: &mut Context) -> JsObject {
    // Web IDL §3.7.5: the interface object owns an interface prototype object holding the
    // instance methods. `ConstructorBuilder` creates it (and the `constructor` back
    // reference); `FunctionObjectBuilder::constructor(true)` does not (#1877).
    let mut builder =
        boa_engine::object::ConstructorBuilder::new(context, native(text_encoder_constructor));
    builder.name("TextEncoder").length(0).constructor(true);
    let constructor = builder.build().constructor();
    let proto = constructor
        .get(js_string!("prototype"), context)
        .unwrap_or(JsValue::undefined())
        .as_object()
        .unwrap_or_else(|| ObjectInitializer::new(context).build());
    let encode_fn = FunctionObjectBuilder::new(context.realm(), native(text_encoder_encode))
        .name(js_string!("encode"))
        .length(1)
        .build();
    let _ = proto.set(
        js_string!("encode"),
        JsValue::from(encode_fn),
        false,
        context,
    );
    let encoding_get = accessor_fn(context, text_encoder_encoding_get);
    let _ = proto.define_property_or_throw(
        js_string!("encoding"),
        PropertyDescriptor::builder()
            .get(JsValue::from(encoding_get))
            .enumerable(true)
            .configurable(true)
            .build(),
        context,
    );
    constructor
}

pub(crate) fn text_encoder_constructor(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let instance = ObjectInitializer::new(context).build();
    Ok(with_interface_prototype(
        context,
        "TextEncoder",
        this,
        instance,
    ))
}

pub(crate) fn text_encoder_encoding_get(
    _this: &JsValue,
    _args: &[JsValue],
    _context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(js_string!("utf-8")))
}

pub(crate) fn text_encoder_encode(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let input = args
        .first()
        .map(|v| {
            v.to_string(context)
                .map(|s| s.to_std_string_escaped())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let block = AlignedVec::from_iter(0, input.as_bytes().iter().copied());
    let buffer =
        JsArrayBuffer::from_byte_block(block, context).map_err(|e| js_error(e.to_string()))?;
    let arr =
        JsUint8Array::from_array_buffer(buffer, context).map_err(|e| js_error(e.to_string()))?;
    Ok(JsValue::from(arr))
}

/// Builds the `TextDecoder` constructor. See `build_text_encoder` for the prototype
/// requirement (Web IDL §3.7.5).
pub(crate) fn build_text_decoder(context: &mut Context) -> JsObject {
    let mut builder =
        boa_engine::object::ConstructorBuilder::new(context, native(text_decoder_constructor));
    builder.name("TextDecoder").length(0).constructor(true);
    let constructor = builder.build().constructor();
    let proto = constructor
        .get(js_string!("prototype"), context)
        .unwrap_or(JsValue::undefined())
        .as_object()
        .unwrap_or_else(|| ObjectInitializer::new(context).build());
    let decode_fn = FunctionObjectBuilder::new(context.realm(), native(text_decoder_decode))
        .name(js_string!("decode"))
        .length(1)
        .build();
    let _ = proto.set(
        js_string!("decode"),
        JsValue::from(decode_fn),
        false,
        context,
    );
    let encoding_get = accessor_fn(context, text_decoder_encoding_get);
    let _ = proto.define_property_or_throw(
        js_string!("encoding"),
        PropertyDescriptor::builder()
            .get(JsValue::from(encoding_get))
            .enumerable(true)
            .configurable(true)
            .build(),
        context,
    );
    constructor
}

pub(crate) fn text_decoder_constructor(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let instance = ObjectInitializer::new(context).build();
    Ok(with_interface_prototype(
        context,
        "TextDecoder",
        this,
        instance,
    ))
}

pub(crate) fn text_decoder_encoding_get(
    _this: &JsValue,
    _args: &[JsValue],
    _context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(js_string!("utf-8")))
}

pub(crate) fn text_decoder_decode(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let input = args.first().cloned().unwrap_or(JsValue::undefined());
    if input.is_undefined() || input.is_null() {
        return Ok(JsValue::from(js_string!("")));
    }
    // Try to read as Uint8Array
    let obj = input
        .as_object()
        .ok_or_else(|| js_error("decode requires a BufferSource"))?;
    let len = obj
        .get(js_string!("length"), context)
        .ok()
        .and_then(|v| v.to_number(context).ok())
        .unwrap_or(0.0) as usize;
    let mut bytes = Vec::with_capacity(len);
    for i in 0..len {
        let b = obj
            .get(js_string!(i.to_string()), context)
            .ok()
            .and_then(|v| v.to_number(context).ok())
            .unwrap_or(0.0) as u8;
        bytes.push(b);
    }
    let text = String::from_utf8_lossy(&bytes);
    Ok(JsValue::from(js_string!(text.to_string())))
}
