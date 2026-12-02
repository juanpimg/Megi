//! `performance` and the User Timing APIs (W3C User Timing Level 2, #2245).

use super::*;

/// Builds the `performance` host object (User Timing Level 2, #2245).
pub(crate) fn build_performance(context: &mut Context) -> JsObject {
    let timing = build_performance_timing(context);
    let navigation = ObjectInitializer::new(context)
        .property(js_string!("type"), JsValue::from(0), Attribute::all())
        .property(
            js_string!("redirectCount"),
            JsValue::from(0),
            Attribute::all(),
        )
        .build();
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
    init.property(
        js_string!("timing"),
        JsValue::from(timing),
        Attribute::all(),
    );
    init.property(
        js_string!("navigation"),
        JsValue::from(navigation),
        Attribute::all(),
    );
    init.build()
}

fn build_performance_timing(context: &mut Context) -> JsObject {
    const BASE_EPOCH_MS: f64 = 1_700_000_000_000.0;
    let mut timing = ObjectInitializer::new(context);
    for (name, offset) in [
        ("navigationStart", 0.0),
        ("unloadEventStart", 0.0),
        ("unloadEventEnd", 0.0),
        ("redirectStart", 0.0),
        ("redirectEnd", 0.0),
        ("fetchStart", 1.0),
        ("domainLookupStart", 2.0),
        ("domainLookupEnd", 3.0),
        ("connectStart", 4.0),
        ("connectEnd", 8.0),
        ("secureConnectionStart", 5.0),
        ("requestStart", 9.0),
        ("responseStart", 15.0),
        ("responseEnd", 22.0),
        ("domLoading", 23.0),
        ("domInteractive", 35.0),
        ("domContentLoadedEventStart", 40.0),
        ("domContentLoadedEventEnd", 42.0),
        ("domComplete", 50.0),
        ("loadEventStart", 51.0),
        ("loadEventEnd", 52.0),
    ] {
        timing.property(
            js_string!(name),
            JsValue::from(BASE_EPOCH_MS + offset),
            Attribute::all(),
        );
    }
    timing.build()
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
