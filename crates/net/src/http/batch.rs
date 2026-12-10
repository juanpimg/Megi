//! Same-origin HTTP/2 batch fetch for subresource probes.
//!
//! `load_many` opens one connection per resource. For a same-origin group of small
//! subresources that means one TLS handshake per image; multiplexing them over a
//! single HTTP/2 session removes that per-resource cost. This is deliberately a
//! narrow fast path: no cookies, proxy, CORS, ranges, pushes or redirects. Any
//! response outside that subset makes the caller fall back to the regular loader,
//! so headers, cache, and CORS semantics stay in one place.

use crate::error::FetchError;
use crate::proxy::ProxyRoute;
use crate::url::{Scheme, Url};

use super::pool::origin_key;
use super::request::url_basic_authorization;
use super::response::decode_response_body;
use super::transport::open_proxy_or_direct_transport;
use super::{FetchOptions, Headers};

/// One decoded response from the batch: `(status, body, content_type)`.
pub type BatchResource = (u16, Vec<u8>, String);

/// Fetches a same-origin HTTPS group over one HTTP/2 session.
///
/// Returns `None` when the group does not qualify or the server negotiated HTTP/1.1;
/// the caller then uses the regular per-resource loader.
pub fn fetch_h2_same_origin_batch(
    urls: &[Url],
    options: &FetchOptions,
    use_cors: bool,
) -> Option<Vec<Result<BatchResource, FetchError>>> {
    // This path only serves no-CORS requests, so an `Origin` value in the loader
    // options is intentionally ignored (no Origin is sent and no CORS check applies).
    // Server push is left to the regular loader: a speculative image probe may ignore
    // it without changing the render.
    if urls.len() < 2
        || options.cookie_jar.is_some()
        || options.proxy.is_some()
        || options.range.is_some()
    {
        return None;
    }
    let first = urls.first()?;
    if first.scheme() != Scheme::Https {
        return None;
    }
    let origin = origin_key(first);
    if urls
        .iter()
        .any(|url| url.scheme() != Scheme::Https || origin_key(url) != origin)
    {
        return None;
    }
    let host = first.host_for_dns();
    if host.is_empty() {
        return None;
    }
    let port = first.port_or_default()?;
    let host_header = match first.port() {
        Some(port) => format!("{}:{port}", first.host()),
        None => first.host().to_owned(),
    };
    let (mut stream, h2_negotiated, _absolute_form, _proxy_auth) = open_proxy_or_direct_transport(
        &ProxyRoute::Direct,
        first,
        host,
        port,
        &host_header,
        true,
        options,
    )
    .ok()?;
    if !h2_negotiated {
        return None;
    }

    let mut common_headers: Vec<(String, String)> = Vec::new();
    common_headers.push(("User-Agent".to_owned(), options.user_agent.clone()));
    common_headers.push(("Accept".to_owned(), "*/*".to_owned()));
    if let Some(value) = options.accept_encoding.header_value() {
        common_headers.push(("Accept-Encoding".to_owned(), value.to_owned()));
    }

    let origin = use_cors.then_some(options.origin.as_deref()).flatten();
    let mut requests = Vec::with_capacity(urls.len());
    for url in urls {
        let mut headers = common_headers.clone();
        if let Some(origin) = origin {
            headers.push(("Origin".to_owned(), origin.to_owned()));
        }
        if let Some(referrer) = &options.referrer
            && let Some(referer) = referrer.referer_for(url)
        {
            headers.push(("Referer".to_owned(), referer));
        }
        if let Some(auth) = url_basic_authorization(url) {
            headers.push(("Authorization".to_owned(), auth));
        }
        requests.push(crate::h2::client::H2Request::get(
            "https",
            &host_header,
            &url.request_target(),
            &headers,
        ));
    }

    let limits = crate::h2::client::Limits {
        max_frame_size: crate::h2::MAX_FRAME_SIZE,
        max_header_block: options.max_header_bytes,
        max_body: options.max_response_bytes,
        max_concurrent_streams: urls.len().clamp(2, 32),
        ..crate::h2::client::Limits::default()
    };
    let responses = crate::h2::client::request_many_owned(&mut stream, requests, &limits).ok()?;
    let mut out = Vec::with_capacity(urls.len());
    for (url, response) in urls.iter().zip(responses) {
        let response = response.ok()?;
        if (300..400).contains(&response.status) {
            return None;
        }
        if let Some(origin) = origin {
            crate::cors::validate_response(url, origin, &response.headers, false).ok()?;
        }
        let content_type = content_type(&response.headers);
        let body = decode_response_body(&response.headers, response.body, options).ok()?;
        out.push(Ok((response.status, body, content_type)));
    }
    Some(out)
}

/// Resolves the response content type without a `mime` crate dependency.
fn content_type(headers: &Headers) -> String {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.split(';').next().unwrap_or("").trim().to_owned())
        .unwrap_or_default()
}
