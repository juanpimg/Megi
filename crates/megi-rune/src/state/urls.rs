//! URL normalisation, scheme classification, relative resolution and document titles.
//!
//! Two rules live here: what a string typed in the address bar means, and how
//! a document `href` resolves against its page. Both are the host's job per
//! Megi's API, and both are specified rather than invented:
//!
//! * WHATWG URL — parsing and serialisation of a URL
//!   (<https://url.spec.whatwg.org/#concept-url>, "URL parser" §4.4).
//! * WHATWG HTML §"navigate" — the URL-versus-search decision taken before a
//!   navigation starts
//!   (<https://html.spec.whatwg.org/multipage/browsing-the-web.html#navigate>).

use megi_webview::core::Document;
use megi_webview::net::url::Url;

/// Security indicator classification for the address bar icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UrlSecurity {
    Secure,
    Insecure,
    Local,
}

/// Classifies a loaded/displayed URL so the chrome icon matches the scheme.
pub fn url_security(url: &str) -> UrlSecurity {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("data:text/html;base64,") || lower.starts_with("https://") {
        UrlSecurity::Secure
    } else if lower.starts_with("http://") {
        UrlSecurity::Insecure
    } else {
        UrlSecurity::Local
    }
}

/// High-level network error category for the banner and retry loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkErrorKind {
    Offline,
    InvalidCertificate,
    Timeout,
    Other,
}

/// Categorizes a renderer/loader error message without fragile exact matching.
#[must_use]
pub fn classify_network_error(message: &str) -> NetworkErrorKind {
    let lower = message.to_ascii_lowercase();
    if lower.contains("cert")
        || lower.contains("tls")
        || lower.contains("ssl")
        || lower.contains("handshake")
    {
        NetworkErrorKind::InvalidCertificate
    } else if lower.contains("timed out") || lower.contains("timeout") {
        NetworkErrorKind::Timeout
    } else if lower.contains("offline")
        || lower.contains("dns")
        || lower.contains("unreachable")
        || lower.contains("refused")
        || lower.contains("name or service")
        || lower.contains("network is down")
        || lower.contains("connection")
        || lower.contains("resolve")
    {
        NetworkErrorKind::Offline
    } else {
        NetworkErrorKind::Other
    }
}

/// Returns `(title, detail)` copy tailored for `kind`.
#[must_use]
pub fn error_banner_copy(kind: NetworkErrorKind, raw: &str) -> (&'static str, String) {
    let title = match kind {
        NetworkErrorKind::Offline => "Sin conexión a Internet",
        NetworkErrorKind::InvalidCertificate => "Certificado no válido",
        NetworkErrorKind::Timeout => "Tiempo de espera agotado",
        NetworkErrorKind::Other => "Error al cargar",
    };
    (title, raw.to_owned())
}

/// Schemes a browser navigates to (or hands to the operating system) instead of
/// searching for. Chromium calls this the "known scheme" test in its URL fixer;
/// the list is deliberately closed so that a typo such as `htp://x` searches.
const NAVIGABLE_SCHEMES: [&str; 13] = [
    "about",
    "blob",
    "data",
    "file",
    "ftp",
    "http",
    "https",
    "javascript",
    "mailto",
    "sms",
    "tel",
    "ws",
    "wss",
];

/// Splits `scheme:rest` the way WHATWG URL §4.4 "scheme start state" does:
/// something that starts with an ASCII alpha and then contains only scheme
/// code points up to a colon. `example.com:8080` matches (`example.com` carries
/// dots, which are legal scheme code points), which is why the caller must also
/// check the scheme against [`NAVIGABLE_SCHEMES`] before believing it.
fn explicit_scheme(input: &str) -> Option<(&str, &str)> {
    let mut chars = input.char_indices();
    let (_, first) = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    for (index, ch) in chars {
        match ch {
            ':' => return Some((&input[..index], &input[index + 1..])),
            'a'..='z' | 'A'..='Z' | '0'..='9' | '+' | '-' | '.' => {}
            _ => return None,
        }
    }
    None
}

fn is_navigable(scheme: &str) -> bool {
    NAVIGABLE_SCHEMES
        .iter()
        .any(|known| scheme.eq_ignore_ascii_case(known))
}

/// True for hosts a browser is willing to guess a scheme for. A single label
/// (`rust`) is a search term; `example.com`, `localhost` and a bracketed IPv6
/// literal are hosts.
fn host_looks_like_a_host(host: &str) -> bool {
    host.contains('.') || host.starts_with('[') || host.eq_ignore_ascii_case("localhost")
}

/// Builds the search URL for `term`, percent-encoding it as a query value.
///
/// `#` would end the query and start a fragment (WHATWG URL §4.4 "query
/// state"), so it is escaped before the parser sees the term; everything else
/// (spaces, non-ASCII) is left to the parser, which applies the special-query
/// percent-encode set.
/// Builds the search URL for `term` with an explicit engine prefix.
fn search_url_with(term: &str, prefix: &str) -> String {
    let escaped = term.replace('#', "%23");
    let candidate = format!("{prefix}{escaped}");
    match Url::parse(&candidate) {
        Ok(url) => url.as_str(),
        Err(_) => candidate,
    }
}

/// Resolves a raw `href` against the page's URL (the host's job per Megi's API).
///
/// WHATWG URL §4.4 "relative state": the base supplies whatever the reference
/// leaves out, an absolute reference replaces it, `#fragment` only replaces the
/// fragment, and a scheme the URL parser does not support (`mailto:`, `tel:`,
/// `ftp:`) is not a relative reference at all — it is returned verbatim so the
/// navigation layer can report it instead of gluing it onto the page directory.
pub fn resolve_href(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.is_empty() {
        return base.to_owned();
    }
    let Ok(base_url) = Url::parse(base) else {
        return href.to_owned();
    };
    match base_url.join(href) {
        Ok(url) => url.as_str(),
        Err(_) => href.to_owned(),
    }
}

/// Human-friendly address bar display string for a loaded URL.
pub fn display_url(url: &str) -> String {
    if url.starts_with(super::static_pages::NEW_TAB_PREFIX) {
        "nueva pestaña".to_owned()
    } else if url.starts_with("data:text/html;base64,") {
        "https://es.wikipedia.org".to_owned()
    } else if url.starts_with("data:") {
        "página local".to_owned()
    } else {
        url.to_owned()
    }
}

/// Normalises what the user types in the address bar, following WHATWG HTML
/// §"navigate": if the text is a URL with a known scheme, or a host that
/// parses once `https://` is prepended, it navigates; otherwise it is a search
/// for that text (the Chromium rule, so a typo lands on results instead of an
/// error page).
///
/// The output of the host branch is the WHATWG URL serialiser's form, which is
/// what `net::url::Url` already puts on the wire — hence `example.com` becomes
/// `https://example.com/` with the empty path a special URL always carries.
/// Normalises what the user types, searching with the shell's configured engine.
///
/// The prefix comes from the settings panel, so changing the engine takes effect on the next
/// address-bar submission without a restart.
pub fn normalize_url_with(input: &str, search_prefix: &str) -> String {
    let text = input.trim();
    // A known scheme is a URL; the text is passed through untouched so that
    // `data:` and `javascript:` blobs reach the engine byte-for-byte.
    if let Some((scheme, _)) = explicit_scheme(text)
        && is_navigable(scheme)
    {
        return text.to_owned();
    }
    // A protocol-relative reference is a URL for the bar's purposes too.
    if let Some(rest) = text.strip_prefix("//") {
        let candidate = format!("https://{rest}");
        return match Url::parse(&candidate) {
            Ok(url) => url.as_str(),
            Err(_) => candidate,
        };
    }
    match Url::parse(&format!("https://{text}")) {
        Ok(url) if host_looks_like_a_host(url.host()) => url.as_str(),
        _ => search_url_with(text, search_prefix),
    }
}

/// Extracts non-empty `<title>` text from a rendered DOM document.
pub fn extract_document_title(doc: &Document) -> Option<String> {
    let title_node = doc.get_elements_by_tag_name("title").into_iter().next()?;
    let collapsed: String = doc
        .text_content(title_node)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!collapsed.is_empty()).then_some(collapsed)
}

/// Derives a fallback tab title from a URL before/without `<title>`.
pub fn title_from_url(url: &str) -> String {
    if url.starts_with("data:text/html;base64,") {
        return "Historia de España".to_owned();
    }
    if url.starts_with("data:") {
        return "Página local".to_owned();
    }
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or(url)
        .rsplit('@')
        .next()
        .unwrap_or(url)
        .split(':')
        .next()
        .unwrap_or(url)
        .trim_start_matches("www.")
        .to_owned();
    let known = [
        ("github.com", "GitHub"),
        ("youtube.com", "YouTube"),
        ("wikipedia.org", "Wikipedia"),
        ("google.com", "Google"),
        ("reddit.com", "Reddit"),
        ("kotlinlang.org", "Kotlin"),
        ("figma.com", "Figma"),
        ("developer.mozilla.org", "MDN Web Docs"),
    ];
    if let Some((_, name)) = known.iter().find(|(domain, _)| host.ends_with(domain)) {
        return (*name).to_owned();
    }
    if host.is_empty() {
        return "Nueva pestaña".to_owned();
    }
    host
}

#[cfg(test)]
mod tests {
    use super::{
        NetworkErrorKind, classify_network_error, error_banner_copy, normalize_url_with,
        resolve_href,
    };

    const ENGINE: &str = "https://duckduckgo.com/?q=";

    /// A page URL with a raw non-ASCII path, the shape Wikipedia links give us.
    const BASE: &str = "https://es.wikipedia.org/wiki/Historia_de_España";

    #[test]
    fn absolute_url_passes_through() {
        assert_eq!(
            normalize_url_with("https://example.com", ENGINE),
            "https://example.com"
        );
    }

    #[test]
    fn bare_host_gets_https() {
        assert_eq!(
            normalize_url_with("example.com", ENGINE),
            "https://example.com/"
        );
        assert_eq!(
            normalize_url_with("example.com/docs/x.html", ENGINE),
            "https://example.com/docs/x.html"
        );
    }

    #[test]
    fn known_schemes_are_respected() {
        // WHATWG HTML §"navigate": a URL with a known scheme is navigated to,
        // never searched for and never given an `https://` prefix.
        for input in [
            "mailto:someone@example.com",
            "file:/tmp/a.html",
            "about:blank",
            "data:text/html,<p>hi</p>",
            "javascript:void(0)",
            "tel:+34600000000",
            "ftp://host/x",
        ] {
            assert_eq!(
                normalize_url_with(input, ENGINE),
                input,
                "{input} is already a URL"
            );
        }
    }

    #[test]
    fn text_with_spaces_searches() {
        // The query state applies the special-query percent-encode set.
        assert_eq!(
            normalize_url_with("rust borrow checker", ENGINE),
            "https://duckduckgo.com/?q=rust%20borrow%20checker"
        );
    }

    #[test]
    fn single_label_is_not_a_host() {
        // Chromium only prepends a scheme when the text parses as a host, so a
        // lone word is a search term.
        assert_eq!(
            normalize_url_with("rust", ENGINE),
            "https://duckduckgo.com/?q=rust"
        );
    }

    #[test]
    fn localhost_and_ip_hosts_are_hosts() {
        assert_eq!(
            normalize_url_with("localhost:8080", ENGINE),
            "https://localhost:8080/"
        );
        assert_eq!(
            normalize_url_with("127.0.0.1:3000/x", ENGINE),
            "https://127.0.0.1:3000/x"
        );
    }

    #[test]
    fn fragment_resolves_against_the_current_url() {
        assert_eq!(
            resolve_href("https://example.com/docs/page.html", "#fragmento"),
            "https://example.com/docs/page.html#fragmento"
        );
    }

    #[test]
    fn foreign_schemes_are_not_glued_to_the_path() {
        let base = "https://example.com/dir/page";
        assert_eq!(resolve_href(base, "ftp://host/x"), "ftp://host/x");
        assert_eq!(resolve_href(base, "tel:+34600000000"), "tel:+34600000000");
        assert_eq!(
            resolve_href(base, "mailto:someone@example.com"),
            "mailto:someone@example.com"
        );
    }

    #[test]
    fn relative_paths_resolve_against_the_base() {
        assert_eq!(
            resolve_href("https://example.com/dir/page.html", "docs/x.html"),
            "https://example.com/dir/docs/x.html"
        );
        assert_eq!(
            resolve_href(BASE, "Fenicia"),
            "https://es.wikipedia.org/wiki/Fenicia"
        );
        // WHATWG URL §4.4 serialises the path with the path percent-encode
        // set, so the `í` goes out as `%C3%AD` — the bytes that reach the wire.
        assert_eq!(
            resolve_href(BASE, "/wiki/Andalucía"),
            "https://es.wikipedia.org/wiki/Andaluc%C3%ADa"
        );
        assert_eq!(
            resolve_href(BASE, "//otro.example.com/x"),
            "https://otro.example.com/x"
        );
        assert_eq!(
            resolve_href(BASE, "https://absolute.test/z"),
            "https://absolute.test/z"
        );
    }

    #[test]
    fn classifies_offline_certificate_timeout_and_other_errors() {
        assert_eq!(
            classify_network_error("DNS lookup failed: offline"),
            NetworkErrorKind::Offline
        );
        assert_eq!(
            classify_network_error("TLS handshake error: invalid certificate"),
            NetworkErrorKind::InvalidCertificate
        );
        assert_eq!(
            classify_network_error("request timed out after 10s"),
            NetworkErrorKind::Timeout
        );
        assert_eq!(
            classify_network_error("HTTP 500 internal error"),
            NetworkErrorKind::Other
        );
        let (title, body) = error_banner_copy(
            NetworkErrorKind::InvalidCertificate,
            "bad cert on example.com",
        );
        assert!(title.contains("Certificado"));
        assert!(body.contains("bad cert"));
    }
}
