//! Strict cookie policy for the IPC boundary (F0 isolation, Task 2).
//!
//! RFC 6265 §5.1.3 domain matching, §5.2.5 `HttpOnly`, and PSL eTLD+1 site
//! semantics. The renderer is untrusted: it never sends cookies back to the
//! parent, and only same-site, non-`HttpOnly` cookies are seeded into a child.
//! `http_only` stays a local jar flag and is never granted through IPC.

use megi_webview::net::{CookieJar, registrable_domain};

use super::options::IpcCookie;
use crate::site::SiteKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CookiePolicyError {
    InvalidCookie,

    InvalidDomain,

    DomainMismatch,

    HttpOnlyForbidden,

    SecureForbidden,

    HostOnlyMismatch,
}

impl std::fmt::Display for CookiePolicyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::InvalidCookie => "malformed cookie",
            Self::InvalidDomain => "cookie domain is not a registrable domain",
            Self::DomainMismatch => "cookie domain is not same-site",
            Self::HttpOnlyForbidden => "HttpOnly cannot be set through IPC",
            Self::SecureForbidden => "Secure cannot be asserted by the renderer",
            Self::HostOnlyMismatch => "host-only cookie domain differs from site host",
        };
        f.write_str(text)
    }
}

impl std::error::Error for CookiePolicyError {}

fn site_registrable_domain(site: &SiteKey) -> Option<String> {
    match site {
        SiteKey::Origin { host, .. } => registrable_domain(host),
        SiteKey::Opaque(_) => None,
    }
}

fn domain_matches_site(domain: &str, site: &SiteKey) -> bool {
    let host = match site {
        SiteKey::Origin { host, .. } => host.as_str(),
        SiteKey::Opaque(_) => return false,
    };
    if domain.eq_ignore_ascii_case(host) {
        return true;
    }
    match (registrable_domain(domain), site_registrable_domain(site)) {
        (Some(cookie_reg), Some(site_reg)) => cookie_reg == site_reg,
        _ => false,
    }
}

pub fn validate_cookie_from_renderer(
    cookie: &IpcCookie,
    site: &SiteKey,
) -> Result<(), CookiePolicyError> {
    if cookie.name.is_empty() || cookie.name.contains([';', '=', '\r', '\n']) {
        return Err(CookiePolicyError::InvalidCookie);
    }
    if cookie.value.contains(['\r', '\n']) {
        return Err(CookiePolicyError::InvalidCookie);
    }
    if !cookie.path.starts_with('/') {
        return Err(CookiePolicyError::InvalidCookie);
    }
    if cookie.http_only {
        return Err(CookiePolicyError::HttpOnlyForbidden);
    }
    if cookie.secure {
        return Err(CookiePolicyError::SecureForbidden);
    }
    if cookie.domain.is_empty() || cookie.domain.starts_with('.') {
        return Err(CookiePolicyError::InvalidDomain);
    }
    if cookie.host_only {
        let host = match site {
            SiteKey::Origin { host, .. } => host.as_str(),
            SiteKey::Opaque(_) => return Err(CookiePolicyError::InvalidDomain),
        };
        if !cookie.domain.eq_ignore_ascii_case(host) {
            return Err(CookiePolicyError::HostOnlyMismatch);
        }
    }
    if !domain_matches_site(&cookie.domain, site) {
        return Err(CookiePolicyError::DomainMismatch);
    }
    Ok(())
}

pub fn seeded_cookies_for(site: &SiteKey, jar: &CookieJar) -> Vec<IpcCookie> {
    jar.iter()
        .filter(|cookie| !cookie.http_only)
        .filter(|cookie| domain_matches_site(&cookie.domain, site))
        .map(IpcCookie::from_cookie)
        .collect()
}
