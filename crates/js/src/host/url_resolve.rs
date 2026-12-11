//! WHATWG URL §4.3 relative resolution shared by the host realm and the
//! native VM's fetch bridge. Kept separate so host.rs keeps its baseline
//! line numbers (the architecture ledger records pre-existing patterns there).

/// Resolves `url` against `base` (WHATWG URL §4.3). Shared by the host realm
/// and the native VM's fetch bridge so relative URLs resolve identically in
/// both engines: `fetch('data.json')` must use the document's directory, not
/// be passed to the loader as a scheme-less URL.
pub(crate) fn resolve_url_against(base: &str, url: &str) -> String {
    if url.contains("://") || url.starts_with("data:") || url.starts_with("file:") {
        return url.to_owned();
    }
    if url.starts_with('#') {
        let without_hash = base.split('#').next().unwrap_or(base);
        return format!("{without_hash}{url}");
    }
    // #2151: scheme-relative URLs (`//host/path`) inherit the base scheme.
    if let Some(rest) = url.strip_prefix("//") {
        if let Some(scheme) = base.find("://") {
            return format!("{}://{rest}", &base[..scheme]);
        }
        return format!("https://{rest}");
    }
    if let Some(path) = url.strip_prefix('/') {
        if let Some(scheme) = base.find("://") {
            let rest = &base[scheme + 3..];
            let authority = rest.split('/').next().unwrap_or(rest);
            return format!("{}://{authority}/{path}", &base[..scheme]);
        }
        return url.to_owned();
    }
    let (base_without_fragment, _) = base.split_once('#').unwrap_or((base, ""));
    if let Some(query) = url.strip_prefix('?') {
        let path = base_without_fragment
            .split('?')
            .next()
            .unwrap_or(base_without_fragment);
        return format!("{path}?{query}");
    }
    match base_without_fragment.rsplit_once('/') {
        Some((prefix, _)) => format!("{prefix}/{url}"),
        None => format!("{base_without_fragment}/{url}"),
    }
}

#[cfg(test)]
mod resolve_url_tests {
    use super::resolve_url_against;

    #[test]
    fn document_relative_url_uses_the_document_directory() {
        let base = "file:///tmp/fixtures/render/js_fetch_json.html";
        assert_eq!(
            resolve_url_against(base, "fetch_data.json"),
            "file:///tmp/fixtures/render/fetch_data.json"
        );
    }

    #[test]
    fn root_relative_url_uses_the_document_origin() {
        assert_eq!(
            resolve_url_against("https://example.com/a/b.html", "/c.json"),
            "https://example.com/c.json"
        );
    }
}
