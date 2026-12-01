//! Native hooks behind the JS `document.fonts` surface (CSS Font Loading §3–§4).
//!
//! Three narrow functions, all synchronous and side-effect free, so the JS set can stay
//! declarative:
//!
//! - `__megi_fonts_parse(font)` → `string[] | null` — §3 step 1 syntax check + family list.
//! - `__megi_fonts_available(family)` → `boolean` — can the engine resolve the family now?
//! - `__megi_fonts_declared()` → `Array<{family, source, weight, style, unicodeRange}>` —
//!   the document's CSS-connected faces in document order (§4.2).
//!
//! The last two read the injected [`FontProvider`]. With no provider installed the answers
//! are the honest ones: nothing is resolvable and no face is declared, so `check()` falls
//! back to the "no swap will occur" answer and `load()` resolves with an empty list.

use super::*;
use crate::providers::FontProvider;

/// The JS surface: `FontFace`, `FontFaceSet`, `FontFaceSetLoadEvent`, `document.fonts`.
const FONTS_API: &str = include_str!("fonts_api.js");

/// Installs the font-loading globals and `document.fonts` into the realm.
///
/// Called from `install_globals` after the gap-API prelude, so `document` and `EventTarget`
/// already exist. The surface depends on neither scripting permissions nor the network:
/// with no [`FontProvider`] the set is simply empty (§3.1 allows a document set with no
/// entries), which keeps `document.fonts.ready` usable in every configuration.
pub(crate) fn install_fonts(context: &mut Context) -> Result<(), JsError> {
    let global = context.global_object();
    for (name, length, function) in [
        ("__megi_fonts_parse", 1, fonts_parse as NativeFn),
        ("__megi_fonts_available", 1, fonts_available as NativeFn),
        ("__megi_fonts_declared", 0, fonts_declared as NativeFn),
    ] {
        let builtin =
            FunctionObjectBuilder::new(context.realm(), NativeFunction::from_fn_ptr(function))
                .name(js_string!(name))
                .length(length)
                .build();
        global
            .set(js_string!(name), JsValue::from(builtin), false, context)
            .map_err(|error| JsError::Internal(error.to_string()))?;
    }
    context
        .eval(Source::from_bytes(FONTS_API))
        .map(|_| ())
        .map_err(|error| JsError::Internal(error.to_string()))
}

/// `__megi_fonts_parse(font)`: family list of a CSS `font` value, or `null` on syntax error.
fn fonts_parse(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(value) = args.first() else {
        return Ok(JsValue::null());
    };
    let font = value.to_string(context)?.to_std_string_escaped();
    let Some(families) = parse_font_families(&font) else {
        return Ok(JsValue::null());
    };
    let list = JsArray::new(context)?;
    for family in families {
        list.push(js_string!(family.as_str()), context)?;
    }
    Ok(list.into())
}

/// `__megi_fonts_available(family)`: whether the engine can resolve `family` without a swap.
fn fonts_available(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(value) = args.first() else {
        return Ok(JsValue::from(false));
    };
    let family = value.to_string(context)?.to_std_string_escaped();
    let available = font_provider(context).is_some_and(|provider| (provider.available)(&family));
    Ok(JsValue::from(available))
}

/// `__megi_fonts_declared()`: the document's CSS-connected `@font-face` faces, in order.
fn fonts_declared(_this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let declared = font_provider(context)
        .map(|provider| (provider.declared)())
        .unwrap_or_default();
    let list = JsArray::new(context)?;
    for face in declared {
        let ranges = JsArray::new(context)?;
        for (start, end) in face.unicode_ranges {
            let range = JsArray::new(context)?;
            range.push(JsValue::from(start), context)?;
            range.push(JsValue::from(end), context)?;
            ranges.push(JsValue::from(range), context)?;
        }
        let entry = ObjectInitializer::new(context)
            .property(
                js_string!("family"),
                js_string!(face.family.as_str()),
                Attribute::all(),
            )
            .property(
                js_string!("source"),
                js_string!(face.source.as_str()),
                Attribute::all(),
            )
            .property(
                js_string!("weight"),
                js_string!(face.weight.as_str()),
                Attribute::all(),
            )
            .property(
                js_string!("style"),
                js_string!(face.style.as_str()),
                Attribute::all(),
            )
            .property(
                js_string!("unicodeRange"),
                JsValue::from(ranges),
                Attribute::all(),
            )
            .build();
        list.push(JsValue::from(entry), context)?;
    }
    Ok(list.into())
}

/// Clones the font provider out of the provider slot, which is the only home of the font
/// pipeline: unlike the older bindings there is no `Host` mirror to fall back to, so a realm
/// built without an injected provider answers "no declared faces, nothing resolvable".
fn font_provider(context: &mut Context) -> Option<FontProvider> {
    crate::providers::providers(context).and_then(|providers| providers.font.clone())
}
