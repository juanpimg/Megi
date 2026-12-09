//! `XMLHttpRequest` and `ProgressEvent` built on top of `__megi_fetch_native` (#1532).
//!
//! Covers the standard asynchronous `XMLHttpRequest` lifecycle so bundled libraries and scripts
//! that probe or use XHR before `fetch()` work cleanly against the host `FetchProvider`:
//! - States `UNSENT (0)`, `OPENED (1)`, `HEADERS_RECEIVED (2)`, `LOADING (3)`, `DONE (4)` on both
//!   the constructor and prototype
//! - `open(method, url, async?, user?, password?)` (rejects synchronous requests with
//!   `NotSupportedError` `DOMException`; resolves relative URLs against `location.href`)
//! - `setRequestHeader(name, value)` with RFC 9110 validation and forbidden-header filtering
//! - `overrideMimeType`, `withCredentials`, `timeout`, `upload` EventTarget, `abort()`
//! - `send(body?)` dispatching `loadstart`, `readystatechange` (`HEADERS_RECEIVED`, `LOADING`,
//!   `DONE`), `progress`, `load` / `error` / `abort` / `timeout`, and `loadend` asynchronously via
//!   microtask scheduling so `abort()` right after `send()` works deterministically
//! - `responseType` (`""`, `"text"`, `"json"`, `"arraybuffer"`), `response`, `responseText`,
//!   `status`, `statusText`, `responseURL`, `getResponseHeader`, `getAllResponseHeaders`
//!
//! The shim is installed lazily: most pages never touch XHR and it costs ~74 ms (release) to
//! evaluate its 31 KB of JavaScript at realm setup.

use boa_engine::{
    Context, JsResult, JsValue, NativeFunction, Source, js_string, object::FunctionObjectBuilder,
    property::PropertyDescriptor,
};

use crate::error::JsError;

/// XMLHttpRequest JS shim injected verbatim as data files.
const XHR_PRELUDE: &str = concat!(
    include_str!("xhr/prelude_a.js"),
    include_str!("xhr/prelude_b.js"),
);

/// Set while the shim runs so its own feature detection reads as absent.
const INSTALLING: &str = "__megi_xhr_installing";
/// Set once the shim ran successfully.
const INSTALLED: &str = "__megi_xhr_installed";

pub(crate) fn install_xhr(context: &mut Context) -> Result<(), JsError> {
    for (name, getter, setter) in [
        (
            "XMLHttpRequest",
            get_xml_http_request as Accessor,
            set_xml_http_request as Accessor,
        ),
        ("ProgressEvent", get_progress_event, set_progress_event),
        ("XMLHttpRequestUpload", get_upload, set_upload),
        ("DOMException", get_dom_exception, set_dom_exception),
    ] {
        let getter =
            FunctionObjectBuilder::new(context.realm(), NativeFunction::from_fn_ptr(getter))
                .name(js_string!(name))
                .length(0)
                .build();
        let setter =
            FunctionObjectBuilder::new(context.realm(), NativeFunction::from_fn_ptr(setter))
                .name(js_string!(name))
                .length(1)
                .build();
        context
            .global_object()
            .define_property_or_throw(
                js_string!(name),
                PropertyDescriptor::builder()
                    .get(getter)
                    .set(setter)
                    .configurable(true)
                    .enumerable(true),
                context,
            )
            .map_err(|error| JsError::Internal(error.to_string()))?;
    }
    Ok(())
}

type Accessor = fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>;

fn installing(context: &mut Context) -> bool {
    context
        .global_object()
        .get(js_string!(INSTALLING), context)
        .map(|value| value.to_boolean())
        .unwrap_or(false)
}

/// Evaluates the shim once; assignments land in the hidden per-global stores.
fn install_xhr_prelude(context: &mut Context) -> JsResult<()> {
    let global = context.global_object();
    if global.get(js_string!(INSTALLED), context)?.to_boolean() {
        return Ok(());
    }
    global.set(js_string!(INSTALLING), true, false, context)?;
    let result = context.eval(Source::from_bytes(XHR_PRELUDE)).map(|_| ());
    let _ = global.delete_property_or_throw(js_string!(INSTALLING), context);
    if result.is_ok() {
        let _ = global.set(js_string!(INSTALLED), true, false, context);
        seal_prototype(context);
    }
    result
}

/// #1972: native constructors expose a non-writable, non-configurable
/// `prototype`. The eager sealing pass skips lazy globals, so the shim seals
/// its own constructor once installed.
fn seal_prototype(context: &mut Context) {
    let Ok(constructor) = context
        .global_object()
        .get(js_string!("__megi_xhr_value_XMLHttpRequest"), context)
    else {
        return;
    };
    if context
        .global_object()
        .set(js_string!("__megi_seal_ctor"), constructor, false, context)
        .is_err()
    {
        return;
    }
    let _ = context.eval(Source::from_bytes(
        r#"var fn = globalThis.__megi_seal_ctor;
           if (typeof fn === "function" && Object.prototype.hasOwnProperty.call(fn, "prototype")) {
             var d = Object.getOwnPropertyDescriptor(fn, "prototype");
             if (d && d.writable) {
               Object.defineProperty(fn, "prototype", {
                 value: d.value, writable: false, enumerable: false, configurable: false
               });
             }
           }
           delete globalThis.__megi_seal_ctor;"#,
    ));
}

/// One lazy global: the getter evaluates the shim on first use and returns the
/// value stored by the setter (so reading the accessor can never recurse).
macro_rules! lazy_global {
    ($get:ident, $set:ident, $name:literal) => {
        fn $get(_this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
            if installing(context) {
                return Ok(JsValue::undefined());
            }
            install_xhr_prelude(context)?;
            context
                .global_object()
                .get(js_string!(concat!("__megi_xhr_value_", $name)), context)
        }

        fn $set(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
            let value = args.first().cloned().unwrap_or_default();
            context.global_object().set(
                js_string!(concat!("__megi_xhr_value_", $name)),
                value,
                false,
                context,
            )?;
            Ok(JsValue::undefined())
        }
    };
}

lazy_global!(get_xml_http_request, set_xml_http_request, "XMLHttpRequest");
lazy_global!(get_progress_event, set_progress_event, "ProgressEvent");
lazy_global!(get_upload, set_upload, "XMLHttpRequestUpload");
lazy_global!(get_dom_exception, set_dom_exception, "DOMException");
