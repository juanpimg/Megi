use std::fmt;
use std::sync::Arc;
use std::time::SystemTime;

use crate::psl;

pub type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

/// `SameSite` cookie attribute (RFC 6265bis §4.1.2.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SameSite {
    Strict,

    #[default]
    Lax,

    None,
}

impl SameSite {
    /// Parses a `SameSite` attribute value (ASCII case-insensitive).
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "strict" => Some(Self::Strict),
            "lax" => Some(Self::Lax),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "Strict",
            Self::Lax => "Lax",
            Self::None => "None",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RequestSite {
    #[default]
    SameSite,

    CrossSiteNavigation,

    CrossSiteSubresource,
}

impl RequestSite {
    /// Classifies a request from `initiator` (the document URL) to `target`.
    ///
    /// `top_level_navigation` should be `true` only for user-initiated top-level
    /// navigations with a safe method (GET); everything else is a subresource request.
    pub fn classify(
        initiator: &crate::url::Url,
        target: &crate::url::Url,
        top_level_navigation: bool,
    ) -> Self {
        if psl::same_site(initiator, target) {
            Self::SameSite
        } else if top_level_navigation {
            Self::CrossSiteNavigation
        } else {
            Self::CrossSiteSubresource
        }
    }

    pub const fn is_cross_site(self) -> bool {
        !matches!(self, Self::SameSite)
    }
}

pub const MAX_COOKIES: usize = 4096;

pub const MAX_COOKIES_PER_DOMAIN: usize = 180;

pub const MAX_COOKIE_BYTES: usize = 4096;

/// A stored cookie (RFC 6265 §5.3 state).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cookie {
    pub name: String,
    /// Cookie value (opaque byte sequence stored as UTF-8 text).
    pub value: String,

    pub domain: String,

    pub host_only: bool,

    pub path: String,

    pub secure: bool,

    pub same_site: SameSite,

    pub http_only: bool,

    pub expires: Option<SystemTime>,
    /// JAR-relative creation sequence for §5.4 ordering.
    pub created: u64,
}

impl Cookie {
    pub fn is_expired(&self, now: SystemTime) -> bool {
        self.expires.is_some_and(|expires| expires <= now)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetCookieError {
    Empty,

    EmptyName,
    /// The name contains characters outside the RFC 6265 token set.
    InvalidName(String),

    InvalidValue,

    InvalidDomain(String),

    SameSiteNoneRequiresSecure,

    PublicSuffixDomain(String),
}

impl fmt::Display for SetCookieError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("empty Set-Cookie header"),
            Self::EmptyName => f.write_str("Set-Cookie has an empty cookie name"),
            Self::InvalidName(name) => write!(f, "invalid cookie name `{name}`"),
            Self::InvalidValue => f.write_str("cookie value contains a control character"),
            Self::InvalidDomain(domain) => write!(f, "invalid cookie domain `{domain}`"),
            Self::SameSiteNoneRequiresSecure => {
                f.write_str("SameSite=None requires the Secure attribute")
            }
            Self::PublicSuffixDomain(domain) => {
                write!(f, "cookie Domain `{domain}` is a public suffix")
            }
        }
    }
}

impl std::error::Error for SetCookieError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedSetCookie {
    pub name: String,

    pub value: String,

    pub domain: Option<String>,

    pub path: Option<String>,

    pub secure: bool,

    pub same_site: SameSite,

    pub http_only: bool,

    pub expires: Option<SystemTime>,
}
