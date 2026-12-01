//! Bounded prefetch of direct `@import` stylesheets.
//!
//! The serial walk owns cascade order, media/CSP decisions and warning order; this helper
//! only warms the loader for imports the walk is allowed to request, so a sheet with
//! several imports pays one wave instead of one TTFB per import.

use std::collections::HashSet;

use megi_css::{MediaContext, Stylesheet};
use megi_net::csp::ContentSecurityPolicy;
use megi_net::{ResourceLoader, Scheme, Url};

/// Warms `loader` for the direct HTTP(S) imports of `sheet` that pass scheme, CSP and media.
///
/// The walk remains authoritative for visited URLs, caps, warnings and byte budgets; this
/// filter only avoids requesting what would be skipped for a stable reason. A single
/// import is left to the serial path because a one-element batch has no transfer to overlap.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prefetch_direct_imports(
    sheet: &Stylesheet,
    sheet_url: &Url,
    loader: &mut ResourceLoader,
    csp: Option<&ContentSecurityPolicy>,
    base_url: &Url,
    media: &MediaContext,
    visited: &HashSet<String>,
    use_cors: bool,
) {
    let mut wave: Vec<Url> = Vec::new();
    for import in &sheet.imports {
        if wave.len() >= megi_net::MAX_BATCH_CONCURRENCY {
            break;
        }
        let Ok(url) = sheet_url.join(&import.url) else {
            continue;
        };
        if !matches!(url.scheme(), Scheme::Http | Scheme::Https)
            || csp.is_some_and(|policy| !policy.allows_external_style(&url, base_url))
            || !megi_css::evaluate_media(&import.media, media)
            || visited.contains(&url.cache_key())
        {
            continue;
        }
        wave.push(url);
    }
    if wave.len() > 1 {
        let requests: Vec<(&Url, bool, bool)> =
            wave.iter().map(|url| (url, use_cors, true)).collect();
        let _ = loader.load_many_checked(&requests);
    }
}
