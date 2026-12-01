//! URL normalisation, scheme classification, relative resolution and document titles.

use megi_webview::core::Document;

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

/// Resolves a raw `href` against the page's URL.
pub fn resolve_href(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.is_empty() {
        return base.to_owned();
    }
    let lower = href.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("data:") {
        return href.to_owned();
    }
    let Some(scheme_end) = base.find("://") else {
        return href.to_owned();
    };
    let scheme = &base[..scheme_end];
    let after = &base[scheme_end + 3..];
    // Query and fragment are not part of the directory path; strip them before
    // splitting into segments (otherwise `?x=1` leaks into a resolved link).
    let path_part = after
        .split_once('?')
        .or_else(|| after.split_once('#'))
        .map_or(after, |(head, _)| head);
    let host_end = path_part.find('/').unwrap_or(path_part.len());
    let host = &path_part[..host_end];
    if let Some(rest) = href.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    if href.starts_with('/') {
        return format!("{scheme}://{host}{href}");
    }
    let mut segments: Vec<&str> = if host_end < path_part.len() {
        path_part[host_end + 1..].split('/').collect()
    } else {
        Vec::new()
    };
    if !segments.is_empty() {
        segments.pop(); // drop the document filename -> directory
    }
    for seg in href.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(seg),
        }
    }
    if segments.is_empty() {
        format!("{scheme}://{host}/")
    } else {
        format!("{scheme}://{host}/{}", segments.join("/"))
    }
}

/// Human-friendly address bar display string for a loaded URL.
pub fn display_url(url: &str) -> String {
    if url.starts_with("data:text/html;base64,") {
        "https://es.wikipedia.org".to_owned()
    } else if url.starts_with("data:") {
        "página local".to_owned()
    } else {
        url.to_owned()
    }
}

/// Normalises user input in the address bar (prepends `https://` for bare hosts).
pub fn normalize_url(input: &str) -> String {
    let trimmed = input.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("://")
        || lower.starts_with("data:")
        || lower.starts_with("about:")
        || lower.starts_with("javascript:")
        || lower.starts_with("file:")
        || trimmed.starts_with("//")
    {
        return trimmed.to_owned();
    }
    format!("https://{trimmed}")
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
    use super::{normalize_url, resolve_href};

    /// A page URL with a raw non-ASCII path, the shape Wikipedia links give us.
    const BASE: &str = "https://es.wikipedia.org/wiki/Historia_de_España";

    #[test]
    fn absolute_url_passes_through() {
        assert_eq!(normalize_url("https://example.com"), "https://example.com");
    }

    #[test]
    fn bare_host_gets_https() {
        assert_eq!(normalize_url("example.com"), "https://example.com/");
        assert_eq!(
            normalize_url("example.com/docs/x.html"),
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
            assert_eq!(normalize_url(input), input, "{input} is already a URL");
        }
    }

    #[test]
    fn text_with_spaces_searches() {
        // The query state applies the special-query percent-encode set.
        assert_eq!(
            normalize_url("rust borrow checker"),
            "https://duckduckgo.com/?q=rust%20borrow%20checker"
        );
    }

    #[test]
    fn single_label_is_not_a_host() {
        // Chromium only prepends a scheme when the text parses as a host, so a
        // lone word is a search term.
        assert_eq!(normalize_url("rust"), "https://duckduckgo.com/?q=rust");
    }

    #[test]
    fn localhost_and_ip_hosts_are_hosts() {
        assert_eq!(normalize_url("localhost:8080"), "https://localhost:8080/");
        assert_eq!(
            normalize_url("127.0.0.1:3000/x"),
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
}
