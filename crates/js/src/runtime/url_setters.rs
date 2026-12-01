//! State overrides of WHATWG URL §4.4 — the "… state" steps that
//! `HTMLHyperlinkElementUtils` (WHATWG HTML §2.6.5) and `Location` reach when
//! script assigns to `protocol`, `host`, `hostname`, `port`, `pathname`,
//! `username` or `password`.
//!
//! Each setter answers `false` for "the state override rejected the input",
//! which HTML §2.6.5 turns into a silent no-op: the attribute keeps its old
//! value instead of being rewritten. Every successful setter re-applies the
//! "default port" rule of URL §4.4, so a port that equals the scheme's default
//! disappears from the serialisation rather than being stored.

use super::url::{Url, UrlPath, default_port, is_special, split_host_port};

impl Url {
    /// URL §4.4 "scheme start state" as a state override: the scheme is
    /// replaced, then the default-port rule of the new scheme is re-applied.
    pub(crate) fn set_scheme(&mut self, value: &str) -> bool {
        let candidate = value
            .strip_suffix(':')
            .unwrap_or(value)
            .to_ascii_lowercase();
        if !is_valid_scheme(&candidate) {
            return false;
        }
        // A hostless URL cannot become special: `demo:` does not promote to `http:`.
        if is_special(&candidate) && self.hostname.is_empty() {
            return false;
        }
        self.scheme = candidate;
        if self.port == default_port(&self.scheme) {
            self.port = None;
        }
        true
    }

    /// URL §4.4 "host state" as a state override.
    pub(crate) fn set_host(&mut self, value: &str) -> bool {
        if self.scheme == "file" || matches!(self.path, UrlPath::Opaque(_)) {
            return false;
        }
        let Some((host, port)) = split_host_port(value) else {
            return false;
        };
        let port = match port {
            None | Some("") => None,
            Some(port) => match port.parse::<u16>() {
                Ok(port) => Some(port),
                Err(_) => return false,
            },
        };
        self.hostname = host.to_ascii_lowercase();
        self.port = port;
        if self.port == default_port(&self.scheme) {
            self.port = None;
        }
        true
    }

    /// URL §4.4 "host state" as a state override, without a port.
    pub(crate) fn set_hostname(&mut self, value: &str) -> bool {
        if self.scheme == "file" || matches!(self.path, UrlPath::Opaque(_)) {
            return false;
        }
        if value.contains(['/', '?', '#', ':']) && !value.starts_with('[') {
            return false;
        }
        self.hostname = value.to_ascii_lowercase();
        true
    }

    /// URL §4.4 "port state" as a state override: digits only, 0…65535.
    pub(crate) fn set_port(&mut self, value: &str) -> bool {
        if matches!(self.path, UrlPath::Opaque(_)) {
            return false;
        }
        if value.is_empty() {
            self.port = None;
            return true;
        }
        let Ok(port) = value.parse::<u16>() else {
            return false;
        };
        self.port = Some(port);
        if self.port == default_port(&self.scheme) {
            self.port = None;
        }
        true
    }

    /// URL §4.4 "path state" as a state override, for hierarchical URLs only.
    pub(crate) fn set_pathname(&mut self, value: &str) -> bool {
        if matches!(self.path, UrlPath::Opaque(_)) {
            return false;
        }
        self.apply_path(value);
        true
    }

    /// HTML §2.6.5: `search` keeps a bare `?` distinguishable from "no query".
    pub(crate) fn set_search(&mut self, value: &str) {
        if value.is_empty() {
            self.query = None;
        } else {
            self.query = Some(value.strip_prefix('?').unwrap_or(value).to_string());
        }
    }

    /// HTML §2.6.5: `hash` keeps a bare `#` distinguishable from "no fragment".
    pub(crate) fn set_hash(&mut self, value: &str) {
        if value.is_empty() {
            self.fragment = None;
        } else {
            self.fragment = Some(value.strip_prefix('#').unwrap_or(value).to_string());
        }
    }

    /// URL §4.4 "username state" as a state override.
    pub(crate) fn set_username(&mut self, value: &str) -> bool {
        if matches!(self.path, UrlPath::Opaque(_))
            || self.hostname.is_empty()
            || self.scheme == "file"
        {
            return false;
        }
        self.username = value.to_string();
        true
    }

    /// URL §4.4 "password state" as a state override.
    pub(crate) fn set_password(&mut self, value: &str) -> bool {
        if matches!(self.path, UrlPath::Opaque(_))
            || self.hostname.is_empty()
            || self.scheme == "file"
        {
            return false;
        }
        self.password = Some(value.to_string());
        true
    }
}

/// URL §4.4 "scheme start state": `ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`.
fn is_valid_scheme(candidate: &str) -> bool {
    let mut chars = candidate.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
}
