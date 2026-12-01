//! Minimal WHATWG URL parser and serialiser — URL §4.4 (parsing) and §4.5
//! (serialisation), with the "state override" steps of §4.4 used by the DOM
//! setters of `HTMLHyperlinkElementUtils` (WHATWG HTML §2.6.5) and `Location`.
//!
//! ## Scope, declared once and honoured everywhere below
//!
//! * **Schemes.** The ones this engine can load are `http`, `https`, `file`,
//!   `ws`, `wss` and `data`; every other scheme is still parseable and falls
//!   into the generic *opaque path* shape (`mailto:`, `blob:`, `about:`, …),
//!   which is what URL §4.4 "opaque path state" prescribes for non-special
//!   schemes without an authority.
//! * **Default ports** (URL §4.4 "default port") are tabulated only for the
//!   schemes above that have one: `http` and `ws` → 80, `https` and `wss` →
//!   443. `file` and `data` have no default port. Schemes outside that table
//!   (`ftp`, `gopher`, …) are never loaded by the engine, so their explicit
//!   port is kept verbatim instead of being guessed.
//! * **No percent-encoding.** Input is stored and re-serialised as written:
//!   percent-encoded triplets are neither decoded nor re-encoded. The property
//!   this module guarantees is "parse → serialise is idempotent", which is what
//!   `HTMLHyperlinkElementUtils` and `Location` promise to script.
//! * **Dot segments** are handled only where the path is a segment list (URL
//!   §4.4 "single-dot / double-dot path segment"); a trailing `/.` or `/..`
//!   therefore keeps the directory form of its parent instead of adding the
//!   empty segment.
//! * **Backslashes** are never separators: URL §4.4 treats them as `/` only for
//!   the special schemes, and no URL this engine renders relies on it. Likewise
//!   the repeated-slash collapse of "special authority ignore slashes state" is
//!   not emulated: `https:///x` keeps its empty host instead of becoming
//!   `https://x/`.

/// The parsed URL kinds this engine needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Url {
    /// Lowercased scheme, without the trailing `:`.
    pub(crate) scheme: String,
    /// Userinfo before the `@`, empty when absent.
    pub(crate) username: String,
    /// Userinfo after `:`; `None` means "no password", which serialises as
    /// `user@host` instead of `user:@host`.
    pub(crate) password: Option<String>,
    /// Lowercased host, empty for opaque URLs and for `file:` without an authority.
    pub(crate) hostname: String,
    /// Explicit, non-default port.
    pub(crate) port: Option<u16>,
    /// Path, either a segment list (hierarchical URLs) or an opaque string.
    pub(crate) path: UrlPath,
    /// Query without the leading `?`; `Some("")` is the bare `?`.
    pub(crate) query: Option<String>,
    /// Fragment without the leading `#`; `Some("")` is the bare `#`.
    pub(crate) fragment: Option<String>,
}

/// URL §4.4 keeps two incompatible path shapes and so must we: hierarchical
/// URLs have a list of segments, opaque ones (`mailto:`, `data:`) are a string
/// that is never split on `/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UrlPath {
    /// Segments without the leading empty one: `/a/b/c` is `["a", "b", "c"]`.
    Segments(Vec<String>),
    /// Opaque path, serialised verbatim.
    Opaque(String),
}

/// URL §4.4 "default port", limited to the schemes this engine loads.
///
/// `file` and `data` have no default port; every other scheme is deliberately
/// absent (see the module docs) so its explicit port survives serialisation.
pub(crate) fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        _ => None,
    }
}

/// URL §4.4 "special scheme".
pub(crate) fn is_special(scheme: &str) -> bool {
    matches!(scheme, "http" | "https" | "ws" | "wss" | "file" | "ftp")
}

/// Parses `input` against an optional `base` (URL §4.4): a scheme makes the
/// reference absolute, anything else resolves relatively against `base`.
///
/// `None` means "parse failure" — the caller decides what a failure answers
/// (`HTMLHyperlinkElementUtils` falls back to the raw attribute value).
pub(crate) fn parse(input: &str, base: Option<&Url>) -> Option<Url> {
    // URL §4.4 "URL parsing": strip leading/trailing C0 controls and space, then
    // remove every ASCII tab and newline *anywhere* in the input.
    let trimmed = input.trim_matches(|ch: char| ch <= ' ');
    let cleaned: String = trimmed
        .chars()
        .filter(|ch| !matches!(ch, '\t' | '\n' | '\r'))
        .collect();
    match split_scheme(&cleaned) {
        Some((scheme, rest)) => parse_absolute(scheme, rest),
        None => resolve(base?, &cleaned),
    }
}

/// Splits a leading `scheme:` (URL §4.4 "scheme start state").
fn split_scheme(input: &str) -> Option<(&str, &str)> {
    let mut chars = input.char_indices();
    let (_, first) = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    for (index, ch) in chars {
        match ch {
            ':' => return Some((&input[..index], &input[index + 1..])),
            '/' | '?' | '#' => return None,
            _ if ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.') => {}
            _ => return None,
        }
    }
    None
}

fn parse_absolute(scheme: &str, rest: &str) -> Option<Url> {
    let scheme = scheme.to_ascii_lowercase();
    let mut url = Url {
        scheme: scheme.clone(),
        username: String::new(),
        password: None,
        hostname: String::new(),
        port: None,
        path: UrlPath::Segments(Vec::new()),
        query: None,
        fragment: None,
    };
    let special = is_special(&scheme);
    // URL §4.4: `//` starts an authority. A *special* scheme re-interprets
    // `http:/x` and `http:x` as `http://x` (special authority slashes state).
    let authority = if let Some(after) = rest.strip_prefix("//") {
        Some(split_authority(after))
    } else if scheme == "file" && rest.starts_with('/') {
        // URL §4.4 "file slash state": `file:/tmp/x` is `file:///tmp/x`, i.e. an
        // empty host and the path kept intact.
        Some(("", rest))
    } else if special {
        Some(split_authority(rest.trim_start_matches('/')))
    } else {
        None
    };
    match authority {
        Some((authority, remainder)) => {
            parse_authority(&mut url, authority)?;
            let (path, query, fragment) = split_query_fragment(remainder);
            url.apply_path(path);
            url.query = query;
            url.fragment = fragment;
        }
        None => {
            // URL §4.4 "opaque path state": the remainder is the path.
            let (path, query, fragment) = split_query_fragment(rest);
            url.path = UrlPath::Opaque(path.to_string());
            url.query = query;
            url.fragment = fragment;
        }
    }
    Some(url)
}

/// Splits `authority?query#fragment` / `authority/path…` (URL §4.4).
fn split_authority(input: &str) -> (&str, &str) {
    match input.find(['/', '?', '#']) {
        Some(index) => (&input[..index], &input[index..]),
        None => (input, ""),
    }
}

/// Splits `path?query#fragment` into its three pieces.
fn split_query_fragment(rest: &str) -> (&str, Option<String>, Option<String>) {
    let (head, fragment) = match rest.split_once('#') {
        Some((head, tail)) => (head, Some(tail.to_string())),
        None => (rest, None),
    };
    let (path, query) = match head.split_once('?') {
        Some((head, tail)) => (head, Some(tail.to_string())),
        None => (head, None),
    };
    (path, query, fragment)
}

/// Applies URL §4.4 "authority state" / "host state" / "port state" to `url`.
fn parse_authority(url: &mut Url, authority: &str) -> Option<()> {
    let (userinfo, host_port) = match authority.rsplit_once('@') {
        Some((userinfo, host_port)) => (Some(userinfo), host_port),
        None => (None, authority),
    };
    if let Some(userinfo) = userinfo {
        match userinfo.split_once(':') {
            Some((user, password)) => {
                url.username = user.to_string();
                url.password = Some(password.to_string());
            }
            None => url.username = userinfo.to_string(),
        }
    }
    let (host, port) = split_host_port(host_port)?;
    // URL §4.4 "host state": the host is domain-to-ASCII lowercased.
    url.hostname = host.to_ascii_lowercase();
    url.port = match port {
        None | Some("") => None,
        Some(port) => Some(port.parse::<u16>().ok()?),
    };
    if url.port == default_port(&url.scheme) {
        url.port = None;
    }
    Some(())
}

/// Splits `host[:port]`, keeping an IPv6 literal in brackets intact.
pub(crate) fn split_host_port(input: &str) -> Option<(&str, Option<&str>)> {
    if input.starts_with('[') {
        let end = input.find(']')?;
        let (host, rest) = input.split_at(end + 1);
        return match rest.strip_prefix(':') {
            Some(port) => Some((host, Some(port))),
            None => Some((host, None)),
        };
    }
    match input.split_once(':') {
        Some((host, port)) => Some((host, Some(port))),
        None => Some((input, None)),
    }
}

/// URL §4.4 "single-dot path segment" / "double-dot path segment".
fn push_segment(segments: &mut Vec<String>, segment: &str) {
    match segment {
        "." => {}
        ".." => {
            segments.pop();
        }
        other => segments.push(other.to_string()),
    }
}

/// URL §4.4 "relative state": resolves a schemeless reference against `base`.
fn resolve(base: &Url, input: &str) -> Option<Url> {
    if input.is_empty() {
        // RFC 3986 §5.2.2: an empty reference keeps the base path *and* query,
        // while the fragment is not inherited.
        let mut url = base.clone();
        url.fragment = None;
        return Some(url);
    }
    if let Some(after) = input.strip_prefix("//") {
        let mut url = Url {
            scheme: base.scheme.clone(),
            username: String::new(),
            password: None,
            hostname: String::new(),
            port: None,
            path: UrlPath::Segments(Vec::new()),
            query: None,
            fragment: None,
        };
        let (authority, remainder) = split_authority(after);
        parse_authority(&mut url, authority)?;
        let (path, query, fragment) = split_query_fragment(remainder);
        url.apply_path(path);
        url.query = query;
        url.fragment = fragment;
        return Some(url);
    }
    let base_segments = match &base.path {
        UrlPath::Segments(segments) => segments,
        // URL §4.4: a relative reference cannot resolve against an opaque path.
        UrlPath::Opaque(_) => return None,
    };
    let mut url = base.clone();
    url.fragment = None;
    if let Some(fragment) = input.strip_prefix('#') {
        url.fragment = Some(fragment.to_string());
        return Some(url);
    }
    if let Some(query) = input.strip_prefix('?') {
        url.query = Some(query.to_string());
        return Some(url);
    }
    let (path, query, fragment) = split_query_fragment(input);
    let mut segments: Vec<String> = if path.starts_with('/') {
        Vec::new()
    } else {
        let mut merged = base_segments.clone();
        merged.pop();
        merged
    };
    for segment in path.trim_start_matches('/').split('/') {
        push_segment(&mut segments, segment);
    }
    url.path = UrlPath::Segments(segments);
    url.query = query;
    url.fragment = fragment;
    Some(url)
}

impl Url {
    /// URL §4.5 "URL serialiser".
    /// URL §4.4 "path state": replaces the segment list. `/a//b/` keeps its
    /// empty segment and its trailing slash; dot segments are resolved as they
    /// are appended (URL §4.4 "single-dot"/"double-dot path segment").
    pub(crate) fn apply_path(&mut self, path: &str) {
        let stripped = path.strip_prefix('/').unwrap_or(path);
        let mut segments = Vec::new();
        for segment in stripped.split('/') {
            push_segment(&mut segments, segment);
        }
        self.path = UrlPath::Segments(segments);
    }

    pub(crate) fn serialize(&self) -> String {
        let mut out = self.scheme.clone();
        out.push(':');
        match &self.path {
            UrlPath::Segments(segments) => {
                out.push_str("//");
                if !self.username.is_empty() {
                    out.push_str(&self.username);
                    if let Some(password) = &self.password {
                        out.push(':');
                        out.push_str(password);
                    }
                    out.push('@');
                }
                out.push_str(&self.hostname);
                if let Some(port) = self.port {
                    out.push(':');
                    out.push_str(&port.to_string());
                }
                out.push('/');
                out.push_str(&segments.join("/"));
            }
            UrlPath::Opaque(path) => out.push_str(path),
        }
        if let Some(query) = &self.query {
            out.push('?');
            out.push_str(query);
        }
        if let Some(fragment) = &self.fragment {
            out.push('#');
            out.push_str(fragment);
        }
        out
    }

    /// HTML §2.6.5: `protocol` is the scheme plus its delimiter.
    pub(crate) fn protocol(&self) -> String {
        format!("{}:", self.scheme)
    }

    /// HTML §2.6.5: `host` is `hostname` plus `:port` when a port is present.
    pub(crate) fn host(&self) -> String {
        if self.hostname.is_empty() {
            return String::new();
        }
        match self.port {
            Some(port) => format!("{}:{port}", self.hostname),
            None => self.hostname.clone(),
        }
    }

    /// HTML §2.6.5: `pathname` never carries the query or the fragment, and an
    /// opaque path is returned verbatim.
    pub(crate) fn pathname(&self) -> String {
        match &self.path {
            UrlPath::Segments(segments) => format!("/{}", segments.join("/")),
            UrlPath::Opaque(path) => path.clone(),
        }
    }

    /// WHATWG HTML §2.6.5 / URL §4.7 "origin": a tuple origin is serialised for
    /// the schemes this engine loads over the network, opaque everywhere else
    /// (`file:`, `data:`, `mailto:`, …).
    pub(crate) fn origin(&self) -> String {
        if matches!(self.path, UrlPath::Opaque(_)) {
            return "null".to_string();
        }
        if !matches!(self.scheme.as_str(), "http" | "https" | "ws" | "wss") {
            return "null".to_string();
        }
        format!("{}://{}", self.scheme, self.host())
    }
}
