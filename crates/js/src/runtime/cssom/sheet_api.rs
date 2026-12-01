//! `CSSStyleSheet` methods and accessors (CSSOM §3).

use super::sheet::*;
use super::*;
use boa_engine::object::builtins::JsPromise;

pub(super) fn sheet_replace(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let text = arg_string(args, 0, context)?;
    replace_text(this, &text, context)?;
    let sheet = this.clone();
    JsPromise::new(
        move |resolvers, context| {
            resolvers
                .resolve
                .call(&JsValue::undefined(), std::slice::from_ref(&sheet), context)?;
            Ok(JsValue::undefined())
        },
        context,
    )
    .map(JsValue::from)
}

pub(super) fn sheet_replace_sync(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let text = arg_string(args, 0, context)?;
    replace_text(this, &text, context)?;
    Ok(JsValue::undefined())
}

fn replace_text(this: &JsValue, text: &str, context: &mut Context) -> JsResult<()> {
    let entry = sheet_entry(this, context)?;
    let rules = parse_rules(text);
    if rules.iter().any(
        |rule| matches!(rule, megi_css::Rule::At(at) if at.name.eq_ignore_ascii_case("import")),
    ) {
        return Err(dom_exception(
            context,
            "NotAllowedError",
            "@import is not allowed in a constructed stylesheet",
        ));
    }
    let objects = rules
        .iter()
        .map(|rule| JsValue::from(rule_object(rule, context)))
        .collect();
    set_entry_rules(&entry, objects, context)?;
    sync_document(context)
}

pub(super) fn sheet_insert_rule(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let entry = sheet_entry(this, context)?;
    let text = arg_string(args, 0, context)?;
    let rules = parse_rules(&text);
    if rules.iter().any(
        |rule| matches!(rule, megi_css::Rule::At(at) if at.name.eq_ignore_ascii_case("import")),
    ) {
        return Err(dom_exception(
            context,
            "NotAllowedError",
            "@import is not allowed in a constructed stylesheet",
        ));
    }
    if rules.len() != 1 {
        return Err(syntax_error("Failed to parse the rule."));
    }
    let mut current = entry_rules(&entry, context)?;
    let index = uint32_at(args, 1, context) as usize;
    if index > current.len() {
        return Err(dom_exception(
            context,
            "IndexSizeError",
            "Index is larger than the length.",
        ));
    }
    current.insert(index, JsValue::from(rule_object(&rules[0], context)));
    set_entry_rules(&entry, current, context)?;
    sync_document(context)?;
    Ok(JsValue::from(index as f64))
}

pub(super) fn sheet_delete_rule(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let entry = sheet_entry(this, context)?;
    let index = uint32_at(args, 0, context) as usize;
    let mut rules = entry_rules(&entry, context)?;
    if index >= rules.len() {
        return Err(dom_exception(
            context,
            "IndexSizeError",
            "Index is larger than the length.",
        ));
    }
    rules.remove(index);
    set_entry_rules(&entry, rules, context)?;
    sync_document(context)?;
    Ok(JsValue::undefined())
}

pub(super) fn sheet_css_rules_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let entry = sheet_entry(this, context)?;
    let rules = entry_rules(&entry, context)?;
    let length = rules.len();
    let mut init = ObjectInitializer::new(context);
    for (index, rule) in rules.into_iter().enumerate() {
        init.property(js_string!(index.to_string()), rule, Attribute::all());
    }
    init.property(
        js_string!("length"),
        f64::from(length as u32),
        Attribute::all(),
    );
    init.function(native(rules_item), js_string!("item"), 1);
    Ok(JsValue::from(init.build()))
}

pub(super) fn rules_item(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let list = this
        .as_object()
        .ok_or_else(|| js_error("rules receiver is not a list"))?;
    let index = uint32_at(args, 0, context);
    let value = list.get(js_string!(index), context)?;
    Ok(if value.is_undefined() {
        JsValue::null()
    } else {
        value
    })
}

pub(super) fn sheet_disabled_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let entry = sheet_entry(this, context)?;
    entry.get(js_string!("disabled"), context)
}

pub(super) fn sheet_disabled_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let entry = sheet_entry(this, context)?;
    let disabled = args.first().map(JsValue::to_boolean).unwrap_or(false);
    entry.set(
        js_string!("disabled"),
        JsValue::from(disabled),
        false,
        context,
    )?;
    sync_document(context)?;
    Ok(JsValue::undefined())
}

pub(super) fn sheet_media_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let entry = sheet_entry(this, context)?;
    let index = sheet_entry_index(&entry, context)?;
    let text = accessor_fn(context, media_text_get);
    let text_set = accessor_fn(context, media_text_set);
    let length = accessor_fn(context, media_length_get);
    let mut init = ObjectInitializer::new(context);
    init.property(
        js_string!(SHEET_SLOT),
        JsValue::from(f64::from(index)),
        Attribute::all(),
    );
    init.accessor(
        js_string!("mediaText"),
        Some(text),
        Some(text_set),
        Attribute::all(),
    );
    init.accessor(js_string!("length"), Some(length), None, Attribute::all());
    init.function(native(media_item), js_string!("item"), 1);
    init.function(native(media_to_string), js_string!("toString"), 0);
    Ok(JsValue::from(init.build()))
}

/// CSSOM §4.4: `length` is the number of media queries in the collection. The
/// collection is derived from the raw text by splitting on top-level commas.
fn media_queries(text: &str) -> Vec<&str> {
    text.split(',')
        .map(str::trim)
        .filter(|query| !query.is_empty())
        .collect()
}

pub(super) fn media_length_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let entry = media_entry(this, context)?;
    let text = entry
        .get(js_string!("media"), context)?
        .to_string(context)?
        .to_std_string_escaped();
    Ok(JsValue::from(media_queries(&text).len() as f64))
}

pub(super) fn media_item(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let entry = media_entry(this, context)?;
    let text = entry
        .get(js_string!("media"), context)?
        .to_string(context)?
        .to_std_string_escaped();
    let queries = media_queries(&text);
    let index = uint32_at(args, 0, context) as usize;
    Ok(queries
        .get(index)
        .map(|query| JsValue::from(js_string!(*query)))
        .unwrap_or(JsValue::null()))
}

pub(super) fn media_to_string(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    media_text_get(this, args, context)
}

pub(super) fn sheet_entry_index(entry: &JsObject, context: &mut Context) -> JsResult<u32> {
    entry
        .get(js_string!("index"), context)?
        .as_number()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .map(|value| value as u32)
        .ok_or_else(|| js_error("stylesheet entry is not registered"))
}

pub(super) fn media_text_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let entry = media_entry(this, context)?;
    entry.get(js_string!("media"), context)
}

pub(super) fn media_text_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let entry = media_entry(this, context)?;
    let text = arg_string(args, 0, context)?;
    entry.set(
        js_string!("media"),
        JsValue::from(js_string!(text)),
        false,
        context,
    )?;
    sync_document(context)?;
    Ok(JsValue::undefined())
}

pub(super) fn media_entry(this: &JsValue, context: &mut Context) -> JsResult<JsObject> {
    let media = this
        .as_object()
        .ok_or_else(|| js_error("media receiver is not an object"))?;
    let index = media
        .get(js_string!(SHEET_SLOT), context)?
        .as_number()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .ok_or_else(|| js_error("media receiver is not a MediaList"))?;
    registry(context)?
        .get(js_string!(index as u32), context)?
        .as_object()
        .ok_or_else(|| js_error("stylesheet entry missing"))
}

pub(super) fn sheet_type_get(
    _this: &JsValue,
    _args: &[JsValue],
    _context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::from(js_string!("text/css")))
}

pub(super) fn sheet_title_get(
    _this: &JsValue,
    _args: &[JsValue],
    _context: &mut Context,
) -> JsResult<JsValue> {
    // CSSOM §6.1.1: a constructed sheet has no title, which serializes as "".
    Ok(JsValue::from(js_string!("")))
}

pub(super) fn sheet_null_get(
    _this: &JsValue,
    _args: &[JsValue],
    _context: &mut Context,
) -> JsResult<JsValue> {
    Ok(JsValue::null())
}
