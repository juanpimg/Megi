//! Fetch header validation (split from `dom_fetch` for the per-file
//! size cap): token grammar, forbidden value bytes, forbidden names.

/// HTTP token characters allowed in a header name (RFC 9110 §5.6.2).
#[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
pub(super) fn is_valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

/// Header values may not contain NUL/CR/LF or other controls (HTAB excepted)
/// or DEL (Fetch §3.2.2 forbidden header value bytes).
#[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
pub(super) fn is_valid_header_value(value: &str) -> bool {
    value
        .chars()
        .all(|c| c == '\t' || (!c.is_control() && c != '\u{7f}'))
}

/// Forbidden request-header names (Fetch §3.2.3): fixed list plus the
/// `Proxy-`/`Sec-` prefixes, matched case-insensitively.
#[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
pub(super) fn is_forbidden_request_header(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("proxy-")
        || lower.starts_with("sec-")
        || matches!(
            lower.as_str(),
            "accept-charset"
                | "accept-encoding"
                | "access-control-request-headers"
                | "access-control-request-method"
                | "connection"
                | "content-length"
                | "cookie"
                | "date"
                | "host"
                | "keep-alive"
                | "origin"
                | "referer"
                | "te"
                | "trailer"
                | "transfer-encoding"
                | "upgrade"
                | "via"
        )
}
