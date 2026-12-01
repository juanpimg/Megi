//! `CSSStyleSheet` installation: the global constructor and its prototype.
//!
//! The installer is the layer above the two sheet modules: it wires the
//! prototype methods of [`super::sheet_api`] onto the constructor whose
//! instances [`super::sheet`] registers, so the dependency runs one way,
//! `install → sheet_api → sheet`.

use super::sheet::*;
use super::sheet_api::*;
use super::*;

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
