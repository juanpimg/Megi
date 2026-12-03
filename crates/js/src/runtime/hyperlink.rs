//! `HTMLHyperlinkElementUtils` — WHATWG HTML §2.6.5, mixed into `<a>` and
//! `<area>` only.
//!
//! `href` is not plain attribute reflection: it is the *parsed* URL (WHATWG URL
//! §4.4) resolved against the document's URL. The other ten members are
//! projections of that same URL, and each setter performs the "basic URL parse
//! … with state override" of its part, re-serialises the whole URL (URL §4.5)
//! and writes the result back into the `href` content attribute. Consequences
//! that script can observe and that the tests pin:
//!
//! * `getAttribute('href')` sees the rewrite a setter performs;
//! * a port equal to the scheme's default port never survives (URL §4.4
//!   "default port"), so `a.port = '443'` on an `https:` URL removes the port
//!   from the serialisation instead of adding `:443`;
//! * a missing `href` attribute makes every member answer `""`, and an
//!   unparsable `href` makes `href` answer the raw attribute while the rest
//!   answer `""` (HTML §2.6.5).
//!
//! SVG's `<a>` is deliberately excluded: it exposes an `SVGAnimatedString`
//! `href`, so it keeps the plain attribute reflection of the shared wrapper
//! table.

use super::*;
use crate::runtime::url::{self, Url};

/// `<a>`/`<area>` members beyond `href`, in interface order. `origin` is
/// readonly, hence the `None` setter for it.
const MEMBERS: [(&str, NativeFn, Option<NativeFn>); 10] = [
    ("origin", hyperlink_origin_get, None),
    (
        "protocol",
        hyperlink_protocol_get,
        Some(hyperlink_protocol_set),
    ),
    (
        "username",
        hyperlink_username_get,
        Some(hyperlink_username_set),
    ),
    (
        "password",
        hyperlink_password_get,
        Some(hyperlink_password_set),
    ),
    ("host", hyperlink_host_get, Some(hyperlink_host_set)),
    (
        "hostname",
        hyperlink_hostname_get,
        Some(hyperlink_hostname_set),
    ),
    ("port", hyperlink_port_get, Some(hyperlink_port_set)),
    (
        "pathname",
        hyperlink_pathname_get,
        Some(hyperlink_pathname_set),
    ),
    ("search", hyperlink_search_get, Some(hyperlink_search_set)),
    ("hash", hyperlink_hash_get, Some(hyperlink_hash_set)),
];

/// Installs the URL members on one `<a>`/`<area>` wrapper.
///
/// `href` itself is *not* redefined here: the shared wrapper table already
/// installed it, and Boa caches accessor lookups per shape, so redefining an
/// accessor in place would poison that cache. The table entry dispatches to
/// [`hyperlink_href_get`]/[`hyperlink_href_set`] instead.
pub(crate) fn install(context: &mut Context, wrapper: &JsObject) -> JsResult<()> {
    for (name, getter, setter) in MEMBERS {
        define_accessor(context, wrapper, name, getter, setter)
            .map_err(|error| js_error(error.to_string()))?;
    }
    Ok(())
}

/// The `href` attribute plus its parsed form, i.e. the state HTML §2.6.5 calls
/// "url" after reinitialising it.
struct Href {
    node_id: NodeId,
    attribute: String,
    parsed: Option<Url>,
}

/// HTML §2.6.5 "reinitialize url": `None` when `this` is not an `<a>`/`<area>`.
fn reinitialize(this: &JsValue, context: &mut Context) -> JsResult<Option<Href>> {
    let Some(node_id) = hyperlink_node(this, context)? else {
        return Ok(None);
    };
    let Some(attribute) = href_attribute(context, node_id) else {
        // "If the `href` attribute is not present, then return the empty string."
        return Ok(None);
    };
    let base = document_url(context).and_then(|base| url::parse(&base, None));
    let parsed = url::parse(&attribute, base.as_ref());
    Ok(Some(Href {
        node_id,
        attribute,
        parsed,
    }))
}

/// `<a>`/`<area>` in the HTML namespace; `None` for every other receiver.
fn hyperlink_node(this: &JsValue, context: &mut Context) -> JsResult<Option<NodeId>> {
    let node_id = this_node(this, context)?;
    Ok(is_hyperlink(context, node_id).then_some(node_id))
}

/// Whether `node_id` is an `<a>`/`<area>` in the HTML namespace — the only two
/// elements HTML §2.6.5 mixes `HTMLHyperlinkElementUtils` into. SVG's `<a>`
/// answers `false`: it exposes an `SVGAnimatedString` `href`.
pub(crate) fn is_hyperlink(context: &mut Context, node_id: NodeId) -> bool {
    with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .is_some_and(|element| {
                matches!(element.namespace, Namespace::Html)
                    && matches!(element.local_name.as_str(), "a" | "area")
            })
    })
    .unwrap_or(false)
}

fn href_attribute(context: &mut Context, node_id: NodeId) -> Option<String> {
    with_context_host(context, |host| {
        host.document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .and_then(|element| element.get_attribute("href").map(str::to_owned))
    })
    .flatten()
}

fn document_url(context: &mut Context) -> Option<String> {
    with_context_host(context, |host| host.url.clone())
}

fn string_value(value: String) -> JsValue {
    JsValue::from(js_string!(value))
}

/// Projects the reinitialised URL through `project`, answering `""` for every
/// "no url" case (HTML §2.6.5 getters).
fn project(
    this: &JsValue,
    context: &mut Context,
    project: impl FnOnce(&Url) -> String,
) -> JsResult<JsValue> {
    let value = match reinitialize(this, context)? {
        Some(Href {
            parsed: Some(parsed),
            ..
        }) => project(&parsed),
        _ => String::new(),
    };
    Ok(string_value(value))
}

/// Applies a URL §4.4 state override, then mirrors the serialised URL back into
/// the `href` attribute. `update` returning `false` means "parse failed, leave
/// the URL untouched", which HTML §2.6.5 defines as a silent no-op.
fn mirror(
    this: &JsValue,
    context: &mut Context,
    update: impl FnOnce(&mut Url) -> bool,
) -> JsResult<JsValue> {
    let Some(Href {
        node_id,
        parsed: Some(mut parsed),
        ..
    }) = reinitialize(this, context)?
    else {
        return Ok(JsValue::undefined());
    };
    if !update(&mut parsed) {
        return Ok(JsValue::undefined());
    }
    let serialized = parsed.serialize();
    with_context_host(context, |host| {
        if let Some(element) = host
            .document
            .try_node_mut(node_id)
            .and_then(|node| node.as_element_mut())
        {
            element.set_attribute(DomAttribute::new("href".to_string(), serialized), true);
        }
    });
    Ok(JsValue::undefined())
}

/// WHATWG HTML §2.6.5: resolves a `USVString` URL attribute (`src`) against the document URL.
pub(crate) fn resolved_src_get(this: &JsValue, context: &mut Context) -> JsResult<JsValue> {
    let node_id = this_node(this, context)?;
    let (raw, doc_url) = with_context_host(context, |host| {
        let attr = host
            .document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .and_then(|element| element.get_attribute("src").map(str::to_owned));
        (attr, host.url.clone())
    })
    .unwrap_or((None, String::new()));
    let Some(raw) = raw else {
        return Ok(string_value(String::new()));
    };
    if raw.is_empty() {
        return Ok(string_value(String::new()));
    }
    let resolved = url::parse(&doc_url, None)
        .and_then(|base| url::parse(&raw, Some(&base)))
        .or_else(|| url::parse(&raw, None))
        .map(|parsed| parsed.serialize())
        .unwrap_or(raw);
    Ok(string_value(resolved))
}

pub(crate) fn hyperlink_href_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    if hyperlink_node(this, context)?.is_none() {
        // `<link>`, `<image>`, … keep the plain attribute reflection.
        return string_attribute_get(this, "href", context);
    }
    let Some(href) = reinitialize(this, context)? else {
        return Ok(string_value(String::new()));
    };
    Ok(match href.parsed {
        Some(parsed) => string_value(parsed.serialize()),
        // HTML §2.6.5: "if url is null, then return the href content
        // attribute's value".
        None => string_value(href.attribute),
    })
}

/// HTML §2.6.5: the setter writes the given value into the attribute verbatim;
/// no parsing happens here (the getter parses lazily).
pub(crate) fn hyperlink_href_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    string_attribute_set(this, "href", args, context)
}

fn hyperlink_origin_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    project(this, context, Url::origin)
}

fn hyperlink_protocol_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    project(this, context, Url::protocol)
}

fn hyperlink_protocol_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let value = arg_string(args, 0, context)?;
    mirror(this, context, |url| url.set_scheme(&value))
}

fn hyperlink_username_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    project(this, context, |url| url.username.clone())
}

fn hyperlink_username_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let value = arg_string(args, 0, context)?;
    mirror(this, context, |url| url.set_username(&value))
}

fn hyperlink_password_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    project(this, context, |url| {
        url.password.clone().unwrap_or_default()
    })
}

fn hyperlink_password_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let value = arg_string(args, 0, context)?;
    mirror(this, context, |url| url.set_password(&value))
}

fn hyperlink_host_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    project(this, context, Url::host)
}

fn hyperlink_host_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let value = arg_string(args, 0, context)?;
    mirror(this, context, |url| url.set_host(&value))
}

fn hyperlink_hostname_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    project(this, context, |url| url.hostname.clone())
}

fn hyperlink_hostname_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let value = arg_string(args, 0, context)?;
    mirror(this, context, |url| url.set_hostname(&value))
}

fn hyperlink_port_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    project(this, context, |url| {
        url.port.map(|port| port.to_string()).unwrap_or_default()
    })
}

fn hyperlink_port_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let value = arg_string(args, 0, context)?;
    mirror(this, context, |url| url.set_port(&value))
}

fn hyperlink_pathname_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    project(this, context, Url::pathname)
}

fn hyperlink_pathname_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let value = arg_string(args, 0, context)?;
    mirror(this, context, |url| url.set_pathname(&value))
}

fn hyperlink_search_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    project(this, context, |url| {
        url.query
            .as_ref()
            .map(|query| format!("?{query}"))
            .unwrap_or_default()
    })
}

fn hyperlink_search_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let value = arg_string(args, 0, context)?;
    mirror(this, context, |url| {
        url.set_search(&value);
        true
    })
}

fn hyperlink_hash_get(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    project(this, context, |url| {
        url.fragment
            .as_ref()
            .map(|fragment| format!("#{fragment}"))
            .unwrap_or_default()
    })
}

fn hyperlink_hash_set(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let value = arg_string(args, 0, context)?;
    mirror(this, context, |url| {
        url.set_hash(&value);
        true
    })
}
