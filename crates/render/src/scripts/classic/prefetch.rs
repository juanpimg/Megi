//! External-script prefetch batching for the classic script loader
//! (split from `classic` for the per-file size cap).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use megi_net::{Resource, ResourceLoader, Scheme, Url};

use super::super::types::{ScriptCandidate, ScriptingLimits};
use super::collect_script_prefetch_batch;

/// Prefetches eligible HTTP(S) external scripts.
///
/// Same-origin HTTPS groups with the same CORS mode share one HTTP/2 session (one
/// TLS handshake for several scripts); the remaining URLs warm the loader cache.
/// The ordered execution loop consumes the returned map before the loader, so cache,
/// SRI, CSP and byte-cap checks stay in one place.
pub(super) fn prefetch_external_scripts(
    candidates: &[ScriptCandidate],
    base_url: &Url,
    loader: &mut ResourceLoader,
    limits: ScriptingLimits,
    no_network: bool,
    csp: Option<&megi_net::csp::ContentSecurityPolicy>,
) -> HashMap<(String, bool), Arc<Resource>> {
    let batch = collect_script_prefetch_batch(candidates, base_url, limits, no_network, csp);
    let mut prefetched: HashMap<(String, bool), Arc<Resource>> = HashMap::new();
    let mut groups: HashMap<(String, bool), Vec<Url>> = HashMap::new();
    for (url, cors) in &batch {
        if url.scheme() == Scheme::Https {
            groups
                .entry((
                    format!("{}:{}", url.host(), url.port_or_default().unwrap_or(0)),
                    *cors,
                ))
                .or_default()
                .push(url.clone());
        }
    }
    let options = loader.fetch_options().clone();
    for ((_origin, cors), urls) in &groups {
        let mut unique = Vec::new();
        let mut seen = HashSet::new();
        for url in urls {
            if seen.insert(url.cache_key()) {
                unique.push(url.clone());
            }
        }
        if unique.len() < 2 {
            continue;
        }
        if let Some(results) = megi_net::http::fetch_h2_same_origin_batch(&unique, &options, *cors)
        {
            for (url, result) in unique.iter().zip(results) {
                if let Ok((status, bytes, content_type)) = result {
                    prefetched.insert(
                        (url.cache_key(), *cors),
                        Arc::new(Resource {
                            status,
                            url: url.clone(),
                            bytes,
                            content_type,
                        }),
                    );
                }
            }
        }
    }
    if batch.len() > 1 {
        let refs: Vec<(&Url, bool, bool)> = batch
            .iter()
            .filter(|(url, cors)| !prefetched.contains_key(&(url.cache_key(), *cors)))
            .map(|(u, cors)| (u, *cors, true))
            .collect();
        if !refs.is_empty() {
            let _ = loader.load_many_checked(&refs);
        }
    }
    prefetched
}
