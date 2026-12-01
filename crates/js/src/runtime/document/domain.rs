//! `document.domain` — WHATWG HTML §7.1.1.2 "Relaxing the same-origin restriction".
//!
//! Libraries read the value at module scope to derive a cookie `Domain` (github.com's
//! `TV` helper throws `Error("Unable to get document domain")` when it is nullish, which
//! rejects the whole bundle), so the accessor must exist and be a string.
//!
//! The getter serializes the origin's *effective domain*: the host of a tuple origin,
//! the empty string for an opaque origin (HTML §7.1.1.1 defines both). The setter only
//! widens the origin to a parent domain, per the normative steps: an opaque origin or a
//! value that is neither equal to nor a domain suffix of the current effective domain
//! throws a `SecurityError` DOMException.

use super::*;

/// Serializes the effective domain of the document's origin.
///
/// An opaque origin has no effective domain (HTML §7.1.1.1 returns null, which the
/// getter serializes as `""`). Otherwise the effective domain is the origin host, which
/// is the authority of the document URL without a default port.
fn effective_domain(url: &str, opaque: bool) -> String {
    if opaque {
        return String::new();
    }
    let origin = crate::host::origin_for_url(url, opaque);
    match origin.split_once("://") {
        Some((_, authority)) => authority.to_owned(),
        None => String::new(),
    }
}

/// `document.domain` getter: the effective domain, or the value installed by the setter.
pub(crate) fn document_domain_get(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let domain = with_context_host(context, |host| {
        host.domain_override
            .clone()
            .unwrap_or_else(|| effective_domain(&host.url, host.opaque_origin))
    })
    .unwrap_or_default();
    Ok(JsValue::from(js_string!(domain)))
}

/// `document.domain` setter: only a parent-domain relaxation is allowed.
pub(crate) fn document_domain_set(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let requested = arg_string(args, 0, context)?.trim().to_ascii_lowercase();
    let Some((opaque, current)) = with_context_host(context, |host| {
        (
            host.opaque_origin,
            host.domain_override
                .clone()
                .unwrap_or_else(|| effective_domain(&host.url, host.opaque_origin)),
        )
    }) else {
        return Err(js_error("SecurityError: no active JavaScript host"));
    };
    // HTML §7.1.1.2 setter steps 1-3: an opaque origin (or a document whose effective
    // domain is null) cannot relax anything.
    if opaque || current.is_empty() {
        return Err(js_error(
            "SecurityError: document.domain cannot be set on an opaque origin",
        ));
    }
    // Step 5: the new value must be a domain suffix of the effective domain.
    let is_parent = requested == current
        || (current.len() > requested.len()
            && current.ends_with(&requested)
            && current.as_bytes()[current.len() - requested.len() - 1] == b'.');
    if !is_parent {
        return Err(js_error(
            "SecurityError: document.domain must be a parent domain of the current one",
        ));
    }
    let _ = with_context_host(context, |host| host.domain_override = Some(requested));
    Ok(JsValue::undefined())
}

#[cfg(test)]
mod domain_tests {
    use super::*;

    #[test]
    fn effective_domain_serializes_the_origin_host() {
        assert_eq!(
            effective_domain("https://github.com/a?b", false),
            "github.com"
        );
        assert_eq!(
            effective_domain("http://example.com:8080/a", false),
            "example.com:8080"
        );
        assert_eq!(
            effective_domain("https://example.com:443/a", false),
            "example.com"
        );
        assert_eq!(effective_domain("file:///tmp/x.html", true), "");
        assert_eq!(effective_domain("", false), "");
    }
}
