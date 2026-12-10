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

use megi_core::{Document, NodeId};
use megi_net::csp::ContentSecurityPolicy;
use megi_net::{ResourceLoader, Scheme, Url};

use super::types::ImageLimits;

/// Returns the intrinsic CSS size of every image a script could measure.
///
/// The result is deterministic: documents are walked in order, URLs are resolved against
/// `base_url`, and CSP, `--no-network`, responsive selection and the `max_images` cap are
/// honoured exactly as in the load stage. Failures are silent — a broken image keeps the
/// placeholder box until the resource stage records its final state.
pub(crate) fn probe_image_sizes(
    document: &Document,
    base_url: &Url,
    loader: &mut ResourceLoader,
    media: &megi_css::MediaContext,
    limits: ImageLimits,
    csp: Option<&ContentSecurityPolicy>,
    no_network: bool,
) -> HashMap<NodeId, (f32, f32)> {
    let mut sizes = HashMap::new();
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

    let previous_cap = loader.set_max_response_bytes(limits.max_image_bytes);
    // Fetch all probed images as one bounded batch. The serial loop that preceded this
    // paid one connection round trip per image before scripts could run; the batch uses
    // the loader's existing concurrency and cache semantics, so bytes and sizes do not
    // change.
    let batch: Vec<(&Url, bool, bool)> = requests
        .iter()
        .map(|(_, url, _, use_cors)| (url, *use_cors, false))
        .collect();
    let cache_hits_before = loader.cache_hits();
    let loaded = loader.load_many_checked(&batch);
    if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
        eprintln!(
            "probe: requests={} cache_hits={} -> {}",
            batch.len(),
            cache_hits_before,
            loader.cache_hits()
        );
    }
    for ((node_id, url, density, use_cors), resource) in requests.into_iter().zip(loaded) {
        let Ok(resource) = resource else {
            continue;
        };
        // The image stage runs moments later; hand it these bytes so a `no-cache`
        // response does not force one serial revalidation per image. CORS consumers
        // are excluded because the probe fetched without an `Origin`.
        if !use_cors {
            loader.preload_no_cors(&url, std::sync::Arc::clone(&resource));
        }
        let decoded = match limits.max_image_dim {
            Some(max_dim) => megi_image::decode_scaled(&resource.bytes, max_dim),
            None => megi_image::decode(&resource.bytes),
        };
        let Ok(image) = decoded else {
            // SVG payloads are rasterized only by the resource stage (they need the page
            // font database); their CSS size still comes from width/height attributes.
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
        sizes.insert(node_id, css_size);
    }
    loader.set_max_response_bytes(previous_cap);
    sizes
}
