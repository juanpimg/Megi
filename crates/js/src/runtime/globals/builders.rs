use super::*;

/// Builds the `navigator` host object.
pub(crate) fn build_navigator(context: &mut Context) -> JsObject {
    let languages = JsArray::from_iter([JsValue::from(js_string!("en-US"))], context);
    let plugins = JsArray::from_iter([], context);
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
    init.property(
        js_string!("plugins"),
        JsValue::from(plugins),
        Attribute::all(),
    );
    init.function(
        native(|_this, _args, _context| Ok(JsValue::from(true))),
        js_string!("sendBeacon"),
        0,
    );
    init.build()
}

/// Builds the `performance` host object (User Timing Level 2, #2245).
pub(crate) fn build_performance(context: &mut Context) -> JsObject {
    let mut init = ObjectInitializer::new(context);
    for (name, length, function) in [
        ("mark", 1, performance_mark as NativeFn),
        ("measure", 1, performance_measure),
        ("getEntries", 0, performance_get_entries),
        ("getEntriesByName", 1, performance_get_entries_by_name),
        ("getEntriesByType", 1, performance_get_entries_by_type),
        ("clearMarks", 0, performance_clear_marks),
        ("clearMeasures", 0, performance_clear_measures),
    ] {
        init.function(native(function), js_string!(name), length);
    }
    init.function(
        native(|_this, _args, _context| {
            let now = with_context_host(_context, |host| host.now_ms()).unwrap_or(0);
            Ok(JsValue::from(now as f64))
        }),
        js_string!("now"),
        0,
    );
    init.property(
        js_string!("timeOrigin"),
        JsValue::from(0.0_f64),
        Attribute::all(),
    );
    init.build()
}

fn performance_now(context: &mut Context) -> f64 {
    with_context_host(context, |host| host.now_ms()).unwrap_or(0) as f64
}

fn argument_text(args: &[JsValue], index: usize, context: &mut Context) -> Option<String> {
    args.get(index)
        .and_then(|value| value.to_string(context).ok())
        .map(|text| text.to_std_string_escaped())
}

fn entry_to_js(entry: &crate::host::PerformanceEntry, context: &mut Context) -> JsValue {
    let mut init = ObjectInitializer::new(context);
    init.property(
        js_string!("name"),
        js_string!(entry.name.as_str()),
        Attribute::all(),
    )
    .property(
        js_string!("entryType"),
        js_string!(entry.entry_type.as_str()),
        Attribute::all(),
    )
    .property(js_string!("startTime"), entry.start_time, Attribute::all())
    .property(js_string!("duration"), entry.duration, Attribute::all());
    JsValue::from(init.build())
}

fn entries_to_array(entries: &[crate::host::PerformanceEntry], context: &mut Context) -> JsValue {
    let values = entries
        .iter()
        .map(|entry| entry_to_js(entry, context))
        .collect::<Vec<_>>();
    JsValue::from(JsArray::from_iter(values, context))
}

fn time_point(
    value: Option<&JsValue>,
    entries: &[crate::host::PerformanceEntry],
    now: f64,
    context: &mut Context,
) -> f64 {
    let Some(value) = value else {
        return now;
    };
    if let Some(number) = value.as_number() {
        return number;
    }
    value
        .to_string(context)
        .ok()
        .map(|text| text.to_std_string_escaped())
        .and_then(|name| {
            entries
                .iter()
                .rev()
                .find(|entry| entry.name == name)
                .map(|entry| entry.start_time)
        })
        .unwrap_or(now)
}

pub(crate) fn performance_mark(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(name) = argument_text(args, 0, context) else {
        return Err(js_error("performance.mark requires a name"));
    };
    let now = performance_now(context);
    let _ = with_context_host(context, |host| {
        host.performance_entries
            .push(crate::host::PerformanceEntry {
                name,
                entry_type: "mark".to_owned(),
                start_time: now,
                duration: 0.0,
            });
    });
    Ok(JsValue::undefined())
}

pub(crate) fn performance_measure(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(name) = argument_text(args, 0, context) else {
        return Err(js_error("performance.measure requires a name"));
    };
    let now = performance_now(context);
    let existing =
        with_context_host(context, |host| host.performance_entries.clone()).unwrap_or_default();
    let start = time_point(args.get(1), &existing, now, context);
    let end = time_point(args.get(2), &existing, now, context);
    let duration = (end - start).max(0.0);
    let _ = with_context_host(context, |host| {
        host.performance_entries
            .push(crate::host::PerformanceEntry {
                name,
                entry_type: "measure".to_owned(),
                start_time: start,
                duration,
            });
    });
    Ok(JsValue::undefined())
}

pub(crate) fn performance_get_entries(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let entries =
        with_context_host(context, |host| host.performance_entries.clone()).unwrap_or_default();
    Ok(entries_to_array(&entries, context))
}

pub(crate) fn performance_get_entries_by_type(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(entry_type) = argument_text(args, 0, context) else {
        return Ok(entries_to_array(&[], context));
    };
    let entries: Vec<_> = with_context_host(context, |host| {
        host.performance_entries
            .iter()
            .filter(|entry| entry.entry_type == entry_type)
            .cloned()
            .collect()
    })
    .unwrap_or_default();
    Ok(entries_to_array(&entries, context))
}

pub(crate) fn performance_get_entries_by_name(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(name) = argument_text(args, 0, context) else {
        return Ok(entries_to_array(&[], context));
    };
    let entry_type = argument_text(args, 1, context);
    let entries: Vec<_> = with_context_host(context, |host| {
        host.performance_entries
            .iter()
            .filter(|entry| {
                entry.name == name
                    && entry_type
                        .as_ref()
                        .is_none_or(|wanted| &entry.entry_type == wanted)
            })
            .cloned()
            .collect()
    })
    .unwrap_or_default();
    Ok(entries_to_array(&entries, context))
}

fn clear_entries(args: &[JsValue], context: &mut Context, entry_type: &str) -> JsResult<JsValue> {
    let name = argument_text(args, 0, context);
    let _ = with_context_host(context, |host| {
        host.performance_entries.retain(|entry| {
            entry.entry_type != entry_type
                || name.as_ref().is_some_and(|wanted| &entry.name != wanted)
        });
    });
    Ok(JsValue::undefined())
}

pub(crate) fn performance_clear_marks(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    clear_entries(args, context, "mark")
}

pub(crate) fn performance_clear_measures(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    clear_entries(args, context, "measure")
}

/// Builds the `crypto` host object.
pub(crate) fn build_crypto(context: &mut Context) -> JsObject {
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
    instance: JsObject,
) -> JsValue {
    let prototype = context
        .global_object()
        .get(js_string!(constructor_name), context)
        .ok()
        .and_then(|constructor| constructor.as_object())
        .and_then(|constructor| constructor.get(js_string!("prototype"), context).ok())
        .and_then(|prototype| prototype.as_object());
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
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let instance = ObjectInitializer::new(context).build();
    Ok(with_interface_prototype(context, "TextEncoder", instance))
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
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let instance = ObjectInitializer::new(context).build();
    Ok(with_interface_prototype(context, "TextDecoder", instance))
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
