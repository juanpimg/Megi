//! Pre-script intrinsic-size probe for `<img>` elements (CSSOM View §3.3).
//!
//! Scripts can measure an image before the resource stage has decoded it. Without a probe
//! `layout` reserves the HTML default 300x150 box (WHATWG HTML §4.8.4.3), so every geometry
//! read during scripting disagrees with the size a browser reports. This module fetches a
//! bounded set of image bytes through the *same* loader the resource stage will use — its
//! HTTP cache makes the later load a hit — and records only the decoded intrinsic size in
//! a map shared with the forced-layout provider. No pixels are stored and no image budget
//! counter is consumed: the resource stage remains the single owner of decoded bitmaps.

use std::collections::HashMap;
use std::sync::Arc;

use megi_core::{Document, NodeId};
use megi_net::csp::ContentSecurityPolicy;
use megi_net::{FetchOptions, Resource, ResourceLoader, Scheme, Url};

use super::types::ImageLimits;

/// Result of fetching a probe batch on its own loader.
#[derive(Default)]
pub(crate) struct ProbeOutcome {
    pub(crate) sizes: HashMap<NodeId, (f32, f32)>,
    /// No-CORS resources ready to be handed to the main loader's image stage.
    pub(crate) resources: Vec<(Url, Arc<Resource>)>,
    /// Wall time spent fetching/decoding the batch.
    pub(crate) elapsed: std::time::Duration,
}

/// Collects the image requests the pre-script probe would fetch.
///
/// Exposed separately so the script stage can put scripts and images in the same
/// network wave; the later probe reuses the loader cache. `(NodeId, url, density,
/// use_cors)`.
pub(crate) fn collect_probe_requests(
    document: &Document,
    base_url: &Url,
    media: &megi_css::MediaContext,
    limits: ImageLimits,
    csp: Option<&ContentSecurityPolicy>,
    no_network: bool,
) -> Vec<(NodeId, Url, f32, bool)> {
    let mut requests: Vec<(NodeId, Url, f32, bool)> = Vec::new();
    for (node_id, source, density) in
        super::sources::collect_responsive_image_sources(document, media, limits.device_pixel_ratio)
    {
        let Ok(url) = base_url.join(&source) else {
            continue;
        };
        if no_network && matches!(url.scheme(), Scheme::Http | Scheme::Https) {
            continue;
        }
        if csp.is_some_and(|policy| !policy.allows_image(&url, base_url)) {
            continue;
        }
        let use_cors = document
            .try_node(node_id)
            .and_then(|node| node.as_element())
            .is_some_and(|element| element.has_attribute("crossorigin"));
        requests.push((node_id, url, density, use_cors));
    }
    requests.truncate(limits.max_images);
    requests
}

/// Fetches and decodes a probe batch on a loader of its own.
///
/// Running on a separate loader lets the caller overlap the image wave with the script
/// wave; the no-CORS resources are returned so the main loader can hand them to the
/// image stage. Sizes are the same deterministic `(intrinsic / density)` values the
/// in-place probe produced.
pub(crate) fn probe_requests_with_loader(
    requests: Vec<(NodeId, Url, f32, bool)>,
    options: FetchOptions,
    mixed_content_context: Option<Scheme>,
    allow_file: bool,
    limits: ImageLimits,
) -> ProbeOutcome {
    let mut outcome = ProbeOutcome::default();
    if requests.is_empty() {
        return outcome;
    }
    let started = std::time::Instant::now();
    // Same-origin HTTPS images can share one HTTP/2 session, avoiding one TLS
    // handshake per image. CORS requests, data URLs and other schemes stay on the
    // regular loader path.
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, (_, url, _, use_cors)) in requests.iter().enumerate() {
        if !*use_cors && url.scheme() == Scheme::Https {
            groups
                .entry(format!(
                    "{}:{}",
                    url.host(),
                    url.port_or_default().unwrap_or(0)
                ))
                .or_default()
                .push(index);
        }
    }
    let mut batch_results: HashMap<usize, Result<Arc<Resource>, megi_net::LoadError>> =
        HashMap::new();
    for indices in groups.values() {
        if indices.len() < 2 {
            continue;
        }
        // One stream per distinct URL, like `load_many`: image-heavy pages repeat the
        // same icon many times and must not pay a stream per DOM node.
        let mut unique: Vec<Url> = Vec::new();
        let mut unique_indices: Vec<Vec<usize>> = Vec::new();
        let mut seen: HashMap<String, usize> = HashMap::new();
        for &index in indices {
            let url = &requests[index].1;
            let key = url.cache_key();
            if let Some(&position) = seen.get(&key) {
                unique_indices[position].push(index);
            } else {
                seen.insert(key, unique.len());
                unique.push(url.clone());
                unique_indices.push(vec![index]);
            }
        }
        if unique.len() < 2 {
            continue;
        }
        if let Some(results) = megi_net::http::fetch_h2_same_origin_batch(&unique, &options, false)
        {
            for (position, result) in results.into_iter().enumerate() {
                // A failed stream falls back to the regular loader for those indices.
                let Ok((status, bytes, content_type)) = result else {
                    continue;
                };
                let resource = Arc::new(Resource {
                    status,
                    url: unique[position].clone(),
                    bytes,
                    content_type,
                });
                for &index in &unique_indices[position] {
                    batch_results.insert(index, Ok(Arc::clone(&resource)));
                }
            }
        }
    }
    let mut loader = ResourceLoader::with_options(options);
    loader.set_allow_file(allow_file);
    loader.set_mixed_content_context(mixed_content_context);
    let previous_cap = loader.set_max_response_bytes(limits.max_image_bytes);
    let fallback_indices: Vec<usize> = (0..requests.len())
        .filter(|index| !batch_results.contains_key(index))
        .collect();
    let fallback_refs: Vec<(&Url, bool, bool)> = fallback_indices
        .iter()
        .map(|&index| (&requests[index].1, requests[index].3, false))
        .collect();
    let cache_hits_before = loader.cache_hits();
    let fallback_loaded = loader.load_many_checked(&fallback_refs);
    if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
        eprintln!(
            "probe: requests={} h2={} fallback={} cache_hits={} -> {}",
            requests.len(),
            batch_results.len(),
            fallback_refs.len(),
            cache_hits_before,
            loader.cache_hits()
        );
    }
    let mut loaded: Vec<Result<Arc<Resource>, megi_net::LoadError>> =
        Vec::with_capacity(requests.len());
    let mut fallback_iter = fallback_loaded.into_iter();
    for index in 0..requests.len() {
        if let Some(result) = batch_results.remove(&index) {
            loaded.push(result);
        } else {
            loaded.push(fallback_iter.next().expect("fallback result"));
        }
    }
    for ((node_id, url, density, use_cors), resource) in requests.into_iter().zip(loaded) {
        let Ok(resource) = resource else {
            continue;
        };
        // The image stage runs moments later; hand it these bytes so a `no-cache`
        // response does not force one serial revalidation per image. CORS consumers
        // are excluded because the probe fetched without an `Origin`.
        if !use_cors {
            outcome
                .resources
                .push((url, std::sync::Arc::clone(&resource)));
        }
        let decoded = match limits.max_image_dim {
            Some(max_dim) => megi_image::decode_scaled(&resource.bytes, max_dim),
            None => megi_image::decode(&resource.bytes),
        };
        let Ok(image) = decoded else {
            // SVG payloads are rasterized only by the resource stage (they need the page
            // font database), but the intrinsic size is available from the same header
            // parse the image stage uses. Record it so the provisional layout can use
            // real sizes instead of the 300x150 default.
            if crate::svg_assets::looks_like_svg(&resource.content_type, &resource.bytes)
                && let Ok(intrinsic) = megi_svg::intrinsic_size_with_limits(
                    &resource.bytes,
                    &megi_svg::Limits::default(),
                )
            {
                outcome.sizes.insert(node_id, intrinsic);
            }
            continue;
        };
        let (width, height) = image.dimensions();
        let css_size = if density.is_finite() && density > 0.0 {
            (
                (width as f32 / density).max(1.0),
                (height as f32 / density).max(1.0),
            )
        } else {
            (width as f32, height as f32)
        };
        outcome.sizes.insert(node_id, css_size);
    }
    loader.set_max_response_bytes(previous_cap);
    outcome.elapsed = started.elapsed();
    outcome
}
