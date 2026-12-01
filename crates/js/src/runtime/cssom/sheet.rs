//! Constructible `CSSStyleSheet` storage: constructor, registries, rule objects.
//!
//! Each instance owns an entry in the hidden `__megi_style_sheets` array. The
//! entry holds the parsed rule list, the media text and the disabled flag.
//! Adopted entries are mirrored into `Document::adopted_style_sheets` so the
//! renderer's author cascade consumes the rules without importing `js`.
//!
//! # Scope and known deviations (CSSOM §3, §3.1)
//!
//! Implemented: `new CSSStyleSheet()`, `replace`, `replaceSync`, `insertRule`,
//! `deleteRule`, `cssRules`, `media`, `disabled`, `title`, `type`, `ownerNode`,
//! `ownerRule`, `parentStyleSheet`, and `document.adoptedStyleSheets` with the
//! adopted rules reaching the document author cascade.
//!
//! Not implemented, by design in this pass:
//! - `ShadowRoot.adoptedStyleSheets`: the engine has shadow roots but no shadow
//!   cascade, so adopting into a shadow tree would be a no-op lie. The property
//!   does not exist on the prelude `ShadowRoot`; only `document` adopts.
//! - `document.styleSheets` / `StyleSheetList` for parsed `<style>`/`<link>`.
//! - `[SameObject]`: `cssRules`, `media` and `adoptedStyleSheets` return a new
//!   object per access instead of a stable identity.
//! - CSSRule wrappers are immutable snapshots without `.style`, `.parentStyleSheet`
//!   or grouping children; `insertRule` re-parses the rule text each call.
//! - `replace()` applies the new rules synchronously and then resolves, so a
//!   `.then` observer can never see the pre-replace rule list.
//! - `MediaList` keeps the media text verbatim: `mediaText` is not normalized
//!   through a media query parser, and `item`/`length` split on commas only.
//! - Sheets are author-origin and appended after document `<style>`/`<link>`
//!   sources, matching adoption-array order.

use super::sheet_api::*;
use super::*;
use megi_core::AdoptedStyleSheet;

pub(super) const SHEET_SLOT: &str = "__megi_sheet";
pub(super) const RULES: &str = "rules";

pub(crate) fn install_cssom(context: &mut Context) -> Result<(), JsError> {
    for name in ["__megi_style_sheets", "__megi_adopted_sheets"] {
        let array = JsArray::from_iter([], context);
        context
            .global_object()
            .set(js_string!(name), JsValue::from(array), false, context)
            .map_err(|error| JsError::Internal(error.to_string()))?;
    }

    let mut builder =
        boa_engine::object::ConstructorBuilder::new(context, native(css_style_sheet_constructor));
    builder.name("CSSStyleSheet").length(0).constructor(true);
    let constructor = builder.build();
    context
        .global_object()
        .set(
            js_string!("CSSStyleSheet"),
            JsValue::from(constructor.constructor()),
            false,
            context,
        )
        .map_err(|error| JsError::Internal(error.to_string()))?;
    let prototype = constructor
        .constructor()
        .get(js_string!("prototype"), context)
        .map_err(|error| JsError::Internal(error.to_string()))?;
    let prototype = prototype
        .as_object()
        .ok_or_else(|| JsError::Internal("CSSStyleSheet.prototype missing".to_string()))?;

    for (name, length, function) in [
        ("replace", 1usize, sheet_replace as NativeFn),
        ("replaceSync", 1, sheet_replace_sync),
        ("insertRule", 2, sheet_insert_rule),
        ("deleteRule", 1, sheet_delete_rule),
    ] {
        let function = FunctionObjectBuilder::new(context.realm(), native(function))
            .name(name)
            .length(length)
            .build();
        prototype
            .set(js_string!(name), JsValue::from(function), false, context)
            .map_err(|error| JsError::Internal(error.to_string()))?;
    }
    for (name, get) in [
        ("cssRules", sheet_css_rules_get as NativeFn),
        ("media", sheet_media_get),
        ("title", sheet_title_get),
        ("type", sheet_type_get),
        ("ownerNode", sheet_null_get),
        ("ownerRule", sheet_null_get),
        ("parentStyleSheet", sheet_null_get),
        ("href", sheet_null_get),
    ] {
        let descriptor = PropertyDescriptor::builder()
            .get(JsValue::from(accessor_fn(context, get)))
            .enumerable(true)
            .configurable(true)
            .build();
        prototype
            .define_property_or_throw(js_string!(name), descriptor, context)
            .map_err(|error| JsError::Internal(error.to_string()))?;
    }
    let descriptor = PropertyDescriptor::builder()
        .get(JsValue::from(accessor_fn(context, sheet_disabled_get)))
        .set(JsValue::from(accessor_fn(context, sheet_disabled_set)))
        .enumerable(true)
        .configurable(true)
        .build();
    prototype
        .define_property_or_throw(js_string!("disabled"), descriptor, context)
        .map_err(|error| JsError::Internal(error.to_string()))?;
    Ok(())
}

fn css_style_sheet_constructor(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let registry = registry(context)?;
    let (index, entry) = register(context, registry.clone(), JsValue::undefined())?;
    let mut init = ObjectInitializer::new(context);
    init.property(
        js_string!(SHEET_SLOT),
        JsValue::from(f64::from(index)),
        Attribute::all(),
    );
    let sheet = init.build();
    entry.set(
        js_string!("sheet"),
        JsValue::from(sheet.clone()),
        false,
        context,
    )?;
    let prototype = context
        .global_object()
        .get(js_string!("CSSStyleSheet"), context)?
        .as_object()
        .and_then(|constructor| constructor.get(js_string!("prototype"), context).ok())
        .and_then(|prototype| prototype.as_object());
    if let Some(prototype) = prototype {
        let _ = sheet.set_prototype(Some(prototype));
    }
    Ok(JsValue::from(sheet))
}

// ---------------------------------------------------------------------------
// Registry plumbing
// ---------------------------------------------------------------------------

pub(super) fn registry(context: &mut Context) -> JsResult<JsObject> {
    context
        .global_object()
        .get(js_string!("__megi_style_sheets"), context)?
        .as_object()
        .ok_or_else(|| js_error("stylesheet registry missing"))
}

pub(super) fn adopted_registry(context: &mut Context) -> JsResult<JsObject> {
    context
        .global_object()
        .get(js_string!("__megi_adopted_sheets"), context)?
        .as_object()
        .ok_or_else(|| js_error("adopted stylesheet registry missing"))
}

pub(super) fn register(
    context: &mut Context,
    registry: JsObject,
    sheet: JsValue,
) -> JsResult<(u32, JsObject)> {
    let rules = JsArray::from_iter([], context);
    let mut init = ObjectInitializer::new(context);
    init.property(js_string!(RULES), JsValue::from(rules), Attribute::all());
    init.property(
        js_string!("media"),
        JsValue::from(js_string!("")),
        Attribute::all(),
    );
    init.property(
        js_string!("disabled"),
        JsValue::from(false),
        Attribute::all(),
    );
    init.property(js_string!("sheet"), sheet, Attribute::all());
    let entry = init.build();
    let length = registry
        .get(js_string!("length"), context)?
        .to_length(context)?;
    let index = length as u32;
    entry.set(
        js_string!("index"),
        JsValue::from(f64::from(index)),
        false,
        context,
    )?;
    registry.set(
        js_string!(index),
        JsValue::from(entry.clone()),
        false,
        context,
    )?;
    Ok((index, entry))
}

pub(super) fn sheet_entry(this: &JsValue, context: &mut Context) -> JsResult<JsObject> {
    let sheet = this
        .as_object()
        .ok_or_else(|| js_error("stylesheet receiver is not an object"))?;
    let index = sheet
        .get(js_string!(SHEET_SLOT), context)?
        .as_number()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .ok_or_else(|| js_error("stylesheet receiver is not a CSSStyleSheet"))?;
    registry(context)?
        .get(js_string!(index as u32), context)?
        .as_object()
        .ok_or_else(|| js_error("stylesheet entry missing"))
}

pub(super) fn entry_rules(entry: &JsObject, context: &mut Context) -> JsResult<Vec<JsValue>> {
    let rules = entry
        .get(js_string!(RULES), context)?
        .as_object()
        .ok_or_else(|| js_error("stylesheet rules missing"))?;
    let length = rules
        .get(js_string!("length"), context)?
        .to_length(context)?;
    (0..length)
        .map(|index| rules.get(js_string!(index as u32), context))
        .collect()
}

pub(super) fn set_entry_rules(
    entry: &JsObject,
    rules: Vec<JsValue>,
    context: &mut Context,
) -> JsResult<()> {
    let array = JsArray::from_iter(rules, context);
    entry.set(js_string!(RULES), JsValue::from(array), false, context)?;
    Ok(())
}

pub(super) fn rules_text(entry: &JsObject, context: &mut Context) -> JsResult<String> {
    let mut text = String::new();
    for rule in entry_rules(entry, context)? {
        if let Some(rule) = rule.as_object() {
            let css = rule.get(js_string!("cssText"), context)?;
            text.push_str(&css.to_string(context)?.to_std_string_escaped());
            text.push('\n');
        }
    }
    Ok(text)
}

pub(super) fn parse_rules(text: &str) -> Vec<megi_css::Rule> {
    let mut stream = megi_css::parser::TokenStream::from_input(text);
    megi_css::parser::consume_stylesheet_contents(&mut stream)
}

pub(super) fn rule_css_text(rule: &megi_css::Rule) -> String {
    use megi_css::Rule;
    match rule {
        Rule::Style(style) => format!(
            "{} {{ {} }}",
            megi_css::rule::serialize_component_values(&style.prelude),
            declarations_text(&style.declarations)
        ),
        Rule::At(at) => {
            let mut out = format!(
                "@{} {}",
                at.name,
                megi_css::rule::serialize_component_values(&at.prelude)
            );
            if let Some(block) = &at.block {
                out.push_str(" { ");
                out.push_str(&megi_css::rule::serialize_component_values(&block.values));
                out.push_str(" }");
            } else {
                out.push(';');
            }
            out
        }
    }
}

pub(super) fn declarations_text(declarations: &[megi_css::Declaration]) -> String {
    declarations
        .iter()
        .map(|declaration| format!("{}: {};", declaration.name, declaration.raw_value))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn rule_object(rule: &megi_css::Rule, context: &mut Context) -> JsObject {
    let mut init = ObjectInitializer::new(context);
    let (kind, selector) = match rule {
        megi_css::Rule::Style(style) => (
            1.0,
            megi_css::rule::serialize_component_values(&style.prelude),
        ),
        megi_css::Rule::At(_) => (0.0, String::new()),
    };
    init.property(js_string!("type"), JsValue::from(kind), Attribute::all());
    init.property(
        js_string!("selectorText"),
        JsValue::from(js_string!(selector)),
        Attribute::all(),
    );
    init.property(
        js_string!("cssText"),
        JsValue::from(js_string!(rule_css_text(rule))),
        Attribute::all(),
    );
    init.build()
}

pub(super) fn sync_document(context: &mut Context) -> JsResult<()> {
    let adopted = adopted_registry(context)?;
    let length = adopted
        .get(js_string!("length"), context)?
        .to_length(context)?;
    let mut sheets = Vec::new();
    for index in 0..length {
        let entry = adopted
            .get(js_string!(index as u32), context)?
            .as_object()
            .ok_or_else(|| js_error("adopted stylesheet entry missing"))?;
        sheets.push(AdoptedStyleSheet {
            css_text: rules_text(&entry, context)?,
            media: entry
                .get(js_string!("media"), context)?
                .to_string(context)?
                .to_std_string_escaped(),
            disabled: entry.get(js_string!("disabled"), context)?.to_boolean(),
        });
    }
    with_context_host(context, |host| {
        host.document.set_adopted_style_sheets(sheets);
    })
    .ok_or_else(|| js_error("no active JavaScript host"))
}

pub(super) fn uint32_at(args: &[JsValue], position: usize, context: &mut Context) -> u32 {
    let Some(value) = args.get(position) else {
        return 0;
    };
    if value.is_undefined() {
        return 0;
    }
    let Ok(number) = value.to_number(context) else {
        return 0;
    };
    if !number.is_finite() || number == 0.0 {
        return 0;
    }
    number.trunc().rem_euclid(4_294_967_296.0) as u32
}

pub(super) fn dom_exception(context: &mut Context, name: &str, message: &str) -> BoaError {
    let constructor = context
        .global_object()
        .get(js_string!("DOMException"), context)
        .ok()
        .and_then(|value| value.as_constructor());
    let Some(constructor) = constructor else {
        return js_error(format!("{name}: {message}"));
    };
    match constructor.construct(
        &[
            JsValue::from(js_string!(message)),
            JsValue::from(js_string!(name)),
        ],
        Some(&constructor),
        context,
    ) {
        Ok(value) => BoaError::from_opaque(JsValue::from(value)),
        Err(_) => js_error(format!("{name}: {message}")),
    }
}
