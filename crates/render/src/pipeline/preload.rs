//! Speculative subresource preloading for the main document.
//!
//! The HTML preload scanner ([`megi_html::PreloadScanner`], WHATWG HTML §13.2.7) walks the
//! token stream and reports `<script src>`, `<link rel=stylesheet href>` and `<img src>`
//! before the tree builder reaches them. This stage runs it over the decoded document,
//! resolves every URL against the `<base href>` in effect (or the document base URL), and
//! warms the shared [`megi_net::ResourceLoader`] HTTP cache with one batched fetch per
//! kind. The later resource stages then turn their loads into cache hits instead of
//! paying one network round trip after another.
//!
//! ## Deliberate limitations
//!
//! * Only `http(s)` subresources of an `http(s)` document are preloaded: `file:` and
//!   `data:` payloads cost no network round trip.
//! * Only same-origin URLs are preloaded. Classic no-CORS scripts are speculated; CORS
//!   and module scripts are left to the script stage, which fetches them in the same
//!   wave as the image probe (a speculative `no-cors` copy would miss that cache
//!   variant). Stylesheets and images are preloaded `no-cors` (a `<link crossorigin>`
//!   stylesheet can still be downloaded a second time, with unchanged output).
//! * The fetch is `no-cors` and uses the same active/passive mixed-content mode as the
//!   later consumers: images are passive, scripts and stylesheets are active
//!   (Mixed Content §3). The loader's installed mixed-content context applies.
//! * Only the header Content-Security-Policy is available before parsing. A
//!   `<meta http-equiv>` policy is enforced by the later stages, which still skip the
//!   resource; the speculative request is the only cost.
//! * The scanner does not report a `media` attribute: a `<link rel=stylesheet media=print>`
//!   is preloaded even though the cascade later skips it. The bytes stay cached and unused.
//! * Per-response byte caps match the consuming stage (image, CSS and script caps), but
//!   the aggregate budgets (total image/CSS/script bytes) are only applied when the later
//!   stages decode or accept the resources, so a preloaded response beyond a total budget
//!   stays in the cache unused.
//! * `no_network` disables the whole stage.

use std::collections::HashSet;

use megi_html::{PreloadResourceKind, PreloadScanner};
use megi_net::{Origin, ResourceLoader, Scheme, Url};

use crate::RenderOptions;

/// Resolved, deduplicated preload candidates grouped by their later consumer.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct PreloadBatches {
    /// `(url, crossorigin)`: the CORS mode selects a different HTTP cache variant.
    pub(crate) scripts: Vec<(Url, bool)>,
    pub(crate) stylesheets: Vec<Url>,
    pub(crate) images: Vec<Url>,
}

/// Scans `html` and groups the discovered subresources by kind.
///
/// Each URL is resolved against the `<base href>` in effect when it was discovered
/// (relative base values resolve against `join_base`), falling back to `join_base`
/// itself. Only same-origin `http(s)` URLs are kept, deduplicated by cache key, bounded
/// by the render caps, and filtered through `csp` when the document sent one.
pub(crate) fn collect_batches(
    html: &str,
    document_url: &Url,
    join_base: &Url,
    csp: Option<&megi_net::csp::ContentSecurityPolicy>,
    scripting: bool,
    options: &RenderOptions,
) -> PreloadBatches {
    let Some(document_origin) = Origin::from_url(document_url) else {
        return PreloadBatches::default();
    };
    let mut batches = PreloadBatches::default();
    let mut seen: HashSet<String> = HashSet::new();
    for resource in PreloadScanner::new(html) {
        let base = match resource.base_href.as_deref() {
            Some(href) => join_base.join(href).unwrap_or_else(|_| join_base.clone()),
            None => join_base.clone(),
        };
        let Ok(url) = base.join(&resource.url) else {
            continue;
        };
        if !matches!(url.scheme(), Scheme::Http | Scheme::Https)
            || Origin::from_url(&url).as_ref() != Some(&document_origin)
        {
            continue;
        }
        if let Some(policy) = csp {
            let allowed = match resource.kind {
                PreloadResourceKind::Script => policy.allows_external(&url, document_url),
                PreloadResourceKind::Stylesheet => policy.allows_external_style(&url, document_url),
                PreloadResourceKind::Image => policy.allows_image(&url, document_url),
            };
            if !allowed {
                continue;
            }
        }
        match resource.kind {
            PreloadResourceKind::Script if scripting => {
                let limit = options.scripting_limits.max_scripts;
                let key = format!("{}:{}", url.cache_key(), resource.crossorigin);
                if batches.scripts.len() < limit && seen.insert(key) {
                    batches.scripts.push((url, resource.crossorigin));
                }
            }
            PreloadResourceKind::Stylesheet => {
                if batches.stylesheets.len() < options.max_stylesheets
                    && seen.insert(url.cache_key())
                {
                    batches.stylesheets.push(url);
                }
            }
            PreloadResourceKind::Image => {
                if batches.images.len() < options.max_images && seen.insert(url.cache_key()) {
                    batches.images.push(url);
                }
            }
            // Scripts are not fetched when the document does not run them.
            PreloadResourceKind::Script => {}
        }
    }
    batches
}

/// Runs the speculative scan and warms the loader's HTTP cache, one batch per kind.
///
/// `skip_scripts` mirrors the frame context: documents that do not execute scripts do
/// not preload them either.
pub(crate) fn preload_subresources(
    html: &str,
    document_url: &Url,
    headers: &[(String, String)],
    loader: &mut ResourceLoader,
    options: &RenderOptions,
    skip_scripts: bool,
) {
    if !options.speculative_preload || options.no_network {
        return;
    }
    if Origin::from_url(document_url).is_none() {
        return;
    }
    // `RenderOptions::base_override` replaces the document URL as the fallback base when
    // the document has no `<base href>` (same rule as the script stage).
    let override_base = options
        .base_override
        .as_ref()
        .and_then(|base| document_url.join(base).ok());
    let join_base = override_base.as_ref().unwrap_or(document_url);
    let csp = megi_net::csp::ContentSecurityPolicy::from_headers(headers);
    let batches = collect_batches(
        html,
        document_url,
        join_base,
        csp.as_ref(),
        options.scripting_enabled() && !skip_scripts,
        options,
    );
    fetch_script_batch(
        loader,
        &batches.scripts,
        true,
        options.scripting_limits.max_script_bytes,
    );
    fetch_batch(
        loader,
        &batches.stylesheets,
        true,
        options.max_css_bytes_per_sheet,
    );
    // Images are not needed before parsing and the viewport band can still defer most
    // of them after layout; fetching them here blocks the critical path on transfers
    // the render may never consume. The image stage batches them on demand instead.
    // `MEGI_PRELOAD_IMAGES=1` restores the old eager batch for A/B measurement.
    if std::env::var_os("MEGI_PRELOAD_IMAGES").is_some_and(|value| value == "1") {
        fetch_batch(loader, &batches.images, false, options.max_image_bytes);
    }
}

/// Fetches scripts as one batch, preserving each element's CORS mode so the later
/// script loader finds the same HTTP cache variant.
fn fetch_script_batch(
    loader: &mut ResourceLoader,
    urls: &[(Url, bool)],
    active: bool,
    max_response_bytes: usize,
) {
    if urls.is_empty() {
        return;
    }
    let requests: Vec<(&Url, bool, bool)> = urls
        .iter()
        // A CORS script is fetched by the script stage in the wave it shares with
        // the image probe. Speculating it here would add a second, cache-missing
        // transfer on the critical path.
        .filter(|(url, crossorigin)| !*crossorigin && !loader.cache_key_is_preloaded(url))
        .map(|(url, crossorigin)| (url, *crossorigin, active))
        .collect();
    let previous = loader.set_max_response_bytes(max_response_bytes);
    let _ = loader.load_many_checked(&requests);
    loader.set_max_response_bytes(previous);
}

/// Fetches one kind as a single batch, under the same per-response byte cap the
/// consuming stage will use, and restores the loader's previous cap afterwards.
fn fetch_batch(loader: &mut ResourceLoader, urls: &[Url], active: bool, max_response_bytes: usize) {
    if urls.is_empty() {
        return;
    }
    let requests: Vec<(&Url, bool, bool)> = urls
        .iter()
        // A server-pushed resource is consumed by its later stage from the push cache;
        // preloading it here would consume the push and drop the bytes (the push path
        // does not populate the HTTP cache), forcing a second request.
        .filter(|url| !loader.cache_key_is_preloaded(url))
        .map(|url| (url, false, active))
        .collect();
    let previous = loader.set_max_response_bytes(max_response_bytes);
    let _ = loader.load_many_checked(&requests);
    loader.set_max_response_bytes(previous);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> RenderOptions {
        RenderOptions::default()
    }

    fn document() -> Url {
        Url::parse("http://example.test/dir/page.html").expect("document url")
    }

    fn collect(html: &str) -> PreloadBatches {
        let document = document();
        collect_batches(html, &document, &document, None, true, &options())
    }

    #[test]
    fn every_kind_is_resolved_against_the_document_url() {
        let batches = collect(
            r#"<script src="app.js"></script><link rel="stylesheet" href="s.css"><img src="i.png">"#,
        );
        assert_eq!(
            batches.scripts,
            [(
                Url::parse("http://example.test/dir/app.js").expect("url"),
                false
            )]
        );
        assert_eq!(
            batches.stylesheets,
            [Url::parse("http://example.test/dir/s.css").expect("url")]
        );
        assert_eq!(
            batches.images,
            [Url::parse("http://example.test/dir/i.png").expect("url")]
        );
    }

    #[test]
    fn base_href_wins_over_the_document_url() {
        let batches = collect(r#"<base href="/assets/"><img src="i.png">"#);
        assert_eq!(
            batches.images,
            [Url::parse("http://example.test/assets/i.png").expect("url")]
        );
    }

    #[test]
    fn resolved_duplicates_are_preloaded_once() {
        let batches =
            collect(r#"<img src="a.png"><img src="./a.png"><base href="/dir/"><img src="a.png">"#);
        assert_eq!(
            batches.images,
            [Url::parse("http://example.test/dir/a.png").expect("url")]
        );
    }

    #[test]
    fn cross_origin_and_non_network_urls_are_skipped() {
        let batches = collect(
            r#"<img src="http://cdn.test/i.png"><img src="data:image/png;base64,AA"><img src="/local.png">"#,
        );
        assert_eq!(
            batches.images,
            [Url::parse("http://example.test/local.png").expect("url")]
        );
    }

    #[test]
    fn script_cors_mode_is_part_of_the_preload_identity() {
        let batches = collect(
            r#"<script src="app.js"></script><script src="app.js" crossorigin="anonymous"></script>"#,
        );
        assert_eq!(
            batches.scripts,
            [
                (
                    Url::parse("http://example.test/dir/app.js").expect("url"),
                    false
                ),
                (
                    Url::parse("http://example.test/dir/app.js").expect("url"),
                    true
                ),
            ]
        );
    }

    #[test]
    fn scripts_are_skipped_when_the_document_does_not_run_them() {
        let document = document();
        let batches = collect_batches(
            r#"<script src="app.js"></script>"#,
            &document,
            &document,
            None,
            false,
            &options(),
        );
        assert!(batches.scripts.is_empty());
    }

    #[test]
    fn the_render_caps_bound_each_kind() {
        let mut options = options();
        options.max_images = 1;
        let document = document();
        let batches = collect_batches(
            r#"<img src="a.png"><img src="b.png">"#,
            &document,
            &document,
            None,
            true,
            &options,
        );
        assert_eq!(batches.images.len(), 1);
    }
}
