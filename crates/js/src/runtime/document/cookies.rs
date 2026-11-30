//! Fallback cookie jar for `document.cookie` when no `CookieProvider` is installed.
//!
//! Implements the storage model of RFC 6265 §5.3 (set) and §5.4 (get): `Path`,
//! `Domain`, `Expires`, `Max-Age`, `Secure`, `SameSite` are parsed and enforced,
//! so a `Path=/admin` cookie is not exposed to the whole document (#2341).

use crate::host::FallbackCookie;

/// Request/document scope derived from the current document URL.
pub(crate) struct CookieScope {
    pub secure: bool,
    pub host: String,
    pub path: String,
}

pub(crate) fn scope(url: &str) -> CookieScope {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = authority
        .split(':')
        .next()
        .unwrap_or(authority)
        .to_ascii_lowercase();
    let path = rest[authority_end..]
        .split(['?', '#'])
        .next()
        .unwrap_or("/");
    CookieScope {
        secure: scheme.eq_ignore_ascii_case("https"),
        host,
        path: if path.starts_with('/') {
            path.to_owned()
        } else {
            "/".to_owned()
        },
    }
}

/// RFC 6265 §5.1.4: the default path is the document path up to (excluding) its last `/`.
fn default_path(document_path: &str) -> String {
    match document_path.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(index) => document_path[..index].to_owned(),
    }
}

fn domain_matches(host: &str, domain: &str) -> bool {
    host == domain
        || (host.ends_with(domain)
            && host.as_bytes().get(host.len() - domain.len() - 1) == Some(&b'.'))
}

/// RFC 6265 §5.1.4 path-match.
fn path_matches(request_path: &str, cookie_path: &str) -> bool {
    request_path == cookie_path
        || (request_path.starts_with(cookie_path)
            && (cookie_path.ends_with('/')
                || request_path.as_bytes().get(cookie_path.len()) == Some(&b'/')))
}

/// Stores (or deletes) one `Set-Cookie`-style string received from `document.cookie`.
pub(crate) fn set_cookie(cookies: &mut Vec<FallbackCookie>, now_ms: u64, url: &str, header: &str) {
    let scope = scope(url);
    let mut attributes = header.split(';');
    let pair = attributes.next().unwrap_or("").trim();
    let Some((name, value)) = pair.split_once('=') else {
        return;
    };
    let (name, value) = (name.trim(), value.trim());
    if name.is_empty() {
        return;
    }
    let mut cookie = FallbackCookie {
        name: name.to_owned(),
        value: value.to_owned(),
        path: default_path(&scope.path),
        domain: None,
        secure: false,
        http_only: false,
        same_site: None,
        expires_at_ms: None,
        created_ms: now_ms,
    };
    for attribute in attributes {
        let attribute = attribute.trim();
        if attribute.is_empty() {
            continue;
        }
        let (key, value) = attribute.split_once('=').unwrap_or((attribute, ""));
        match key.trim().to_ascii_lowercase().as_str() {
            "path" => {
                let path = value.trim();
                if path.starts_with('/') {
                    cookie.path = path.to_owned();
                }
            }
            "domain" => {
                let domain = value.trim().trim_start_matches('.').to_ascii_lowercase();
                if !domain.is_empty() {
                    // RFC 6265 §5.3 step 6: a non-matching Domain rejects the cookie
                    // instead of silently falling back to the document host.
                    if !domain_matches(&scope.host, &domain) {
                        return;
                    }
                    cookie.domain = Some(domain);
                }
            }
            "expires" => {
                if let Some(ms) = parse_http_date_ms(value.trim()) {
                    cookie.expires_at_ms = Some(ms);
                }
            }
            "max-age" => {
                if let Ok(seconds) = value.trim().parse::<i64>() {
                    cookie.expires_at_ms = Some(if seconds <= 0 {
                        0
                    } else {
                        now_ms.saturating_add((seconds as u64).saturating_mul(1000))
                    });
                }
            }
            "secure" => cookie.secure = true,
            "httponly" => cookie.http_only = true,
            "samesite" => cookie.same_site = Some(value.trim().to_ascii_lowercase()),
            _ => {}
        }
    }
    // Common browsers reject `Secure` cookies set by an insecure origin.
    if cookie.secure && !scope.secure {
        return;
    }
    // Scripts can never create `HttpOnly` cookies.
    if cookie.http_only {
        return;
    }
    if cookie.domain.is_none() {
        cookie.domain = Some(scope.host);
    }
    cookies.retain(|existing| {
        !(existing.name == cookie.name
            && existing.path == cookie.path
            && existing.domain == cookie.domain)
    });
    if cookie
        .expires_at_ms
        .is_some_and(|expires| expires <= now_ms)
    {
        return;
    }
    cookies.push(cookie);
}

/// Builds the `Cookie` header for the document URL (RFC 6265 §5.4).
pub(crate) fn cookie_header(cookies: &[FallbackCookie], now_ms: u64, url: &str) -> String {
    let scope = scope(url);
    let mut matching: Vec<&FallbackCookie> = cookies
        .iter()
        .filter(|cookie| {
            let domain = cookie.domain.as_deref().unwrap_or_default();
            !cookie.http_only
                && (!cookie.secure || scope.secure)
                && domain_matches(&scope.host, domain)
                && path_matches(&scope.path, &cookie.path)
                && cookie.expires_at_ms.is_none_or(|expires| expires > now_ms)
        })
        .collect();
    // Longer paths first, then oldest cookies first.
    matching.sort_by(|left, right| {
        right
            .path
            .len()
            .cmp(&left.path.len())
            .then(left.created_ms.cmp(&right.created_ms))
    });
    matching
        .iter()
        .map(|cookie| format!("{}={}", cookie.name, cookie.value))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Parses the RFC 1123 date form (`Wdy, DD Mon YYYY HH:MM:SS GMT`) to epoch ms.
fn parse_http_date_ms(value: &str) -> Option<u64> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    if parts.len() != 6 {
        return None;
    }
    let day: i64 = parts[1].parse().ok()?;
    let month = match parts[2].to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[3].parse().ok()?;
    let time: Vec<&str> = parts[4].split(':').collect();
    if time.len() != 3 {
        return None;
    }
    let hour: i64 = time[0].parse().ok()?;
    let minute: i64 = time[1].parse().ok()?;
    let second: i64 = time[2].parse().ok()?;
    if !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second;
    u64::try_from(seconds.saturating_mul(1000)).ok()
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}
