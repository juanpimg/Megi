//! Fetching, decoding and measuring every `<img>` (the load stage).

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use megi_core::Document;
use megi_net::{ResourceLoader, Scheme, Url};

use crate::svg_assets;

use super::sources::collect_responsive_image_sources_for_viewport;
use super::types::{ImageLimits, LoadedImages};

/// Content-addressed key for the per-batch image cache.
fn payload_cache_key(content_type: &str, bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .hash(&mut hasher);
    hasher.finish()
}

/// A pre-rendered SVG and the CPU time spent rendering it.
type PreRenderedSvg = (
    Result<svg_assets::RenderedSvg, megi_svg::SvgError>,
    std::time::Duration,
);

/// Rasterizes the selected SVG payloads in parallel.
///
/// Returns a resource-index → task-slot map and the results in task order. The
/// caller applies them sequentially, so decoded-pixel budgets, cache hits and
/// warnings keep the exact document order of the single-threaded loop; only the
/// rasterization itself runs concurrently.
fn pre_render_svgs<E>(
    resources: &[Result<Arc<megi_net::Resource>, E>],
    fonts: Option<&megi_fonts::FontDatabase>,
) -> (Vec<Option<usize>>, Vec<Option<PreRenderedSvg>>) {
    let mut slots: Vec<Option<usize>> = (0..resources.len()).map(|_| None).collect();
    let mut tasks: Vec<(usize, &[u8])> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (index, resource) in resources.iter().enumerate() {
        if let Ok(resource) = resource
            && svg_assets::looks_like_svg(&resource.content_type, &resource.bytes)
            && seen.insert(payload_cache_key(&resource.content_type, &resource.bytes))
        {
            slots[index] = Some(tasks.len());
            tasks.push((index, resource.bytes.as_slice()));
        }
    }
    let threads = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .min(4)
        .min(tasks.len());
    let mut results: Vec<Option<PreRenderedSvg>> = (0..tasks.len()).map(|_| None).collect();
    if threads <= 1 {
        return (slots, results);
    }
    let started = std::time::Instant::now();
    let chunk = tasks.len().div_ceil(threads);
    std::thread::scope(|scope| {
        for (task_chunk, result_chunk) in tasks.chunks(chunk).zip(results.chunks_mut(chunk)) {
            scope.spawn(move || {
                for ((_, bytes), result) in task_chunk.iter().zip(result_chunk.iter_mut()) {
                    let started = std::time::Instant::now();
                    *result = Some((svg_assets::render(bytes, fonts), started.elapsed()));
                }
            });
        }
    });
    if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
        eprintln!(
            "svg pre-render: tasks={} threads={} wall={:?}",
            tasks.len(),
            threads,
            started.elapsed()
        );
    }
    (slots, results)
}

/// Loads, decodes and measures every `<img>` of the document with default media context.
///
/// Never fails as a whole: individual problems become warnings/placeholders. SVG payloads
/// are rasterized with the bundled font database; [`load_images_with_context`] is the entry
/// point that can pass the page database (webfonts plus system fonts).
pub fn load_images(
    document: &Document,
    base_url: &Url,
    loader: &mut ResourceLoader,
    no_network: bool,
    limits: ImageLimits,
    warnings: &mut Vec<String>,
) -> LoadedImages {
    load_images_with_context(
        document,
        base_url,
        loader,
        no_network,
        &megi_css::MediaContext::default(),
        None,
        megi_layout::Rect::ZERO,
        limits,
        None,
        warnings,
        None,
    )
}

/// Like [`load_images`] but enforces CSP (`img-src`, #1526) and resolves responsive images
/// (`<picture>` / `srcset` / `sizes`) using `media` and `limits.device_pixel_ratio` (#1543).
///
/// `layout` is a provisional box tree used to spend the `max_images` budget on the images
/// nearest to `viewport` instead of the first ones in document order (see
/// the priority policy); `None` falls back to document order when the caller has no
/// geometry. Either way the loaded set is deterministic and bounded by the budgets.
///
/// `fonts` is the page font database (bundled faces plus `@font-face` webfonts and, when
/// enabled, system fonts), used to rasterize SVG payloads so their `<text>` resolves
/// `font-family` like the rest of the document (SVG 1.1 §10.9, #2314). `None` keeps the
/// bundled deterministic set (#1665).
#[allow(clippy::too_many_arguments)]
pub fn load_images_with_context(
    document: &Document,
    base_url: &Url,
    loader: &mut ResourceLoader,
    no_network: bool,
    media: &megi_css::MediaContext,
    layout: Option<&megi_layout::LayoutBox>,
    viewport: megi_layout::Rect,
    limits: ImageLimits,
    csp: Option<&megi_net::csp::ContentSecurityPolicy>,
    warnings: &mut Vec<String>,
    fonts: Option<&megi_fonts::FontDatabase>,
) -> LoadedImages {
    let mut result = LoadedImages {
        store: megi_paint::ImageStore::new(),
        sizes: HashMap::new(),
        loaded: 0,
        failed: 0,
        broken: Vec::new(),
        capped: 0,
        deferred: 0,
        downloaded_bytes: 0,
        decoded_pixels: 0,
        svgs_rendered: 0,
        warnings: Vec::new(),
    };
    // A broken `<img>` is recorded twice: in the diagnostic list and in the replaced-size
    // map, where `layout` recognises `BROKEN_IMAGE_SIZE` and flows the `alt` text instead
    // of reserving a guessed box (WHATWG HTML §4.8.4.3).
    fn mark_broken(result: &mut LoadedImages, node_id: megi_core::NodeId) {
        result.broken.push(node_id);
        result.sizes.insert(node_id, megi_layout::BROKEN_IMAGE_SIZE);
    }

    // Identical URLs are fetched once (the loader coalesces requests). The decoded bitmap is
    // shared through an `Arc` across every `<img>` whose response has the same bytes and
    // content type — cache-busted CDN aliases therefore pay for only one decode. The raw
    // `(intrinsic_size, scale_with_density)` tuple lets each `<img srcset>` apply its own
    // selected density divisor while still sharing the bitmap buffer.
    // The `Arc<Resource>` is kept only to verify the hash hit byte-for-byte, so a
    // collision can never substitute another image's bitmap.
    type CachedImageEntry = (
        Arc<megi_net::Resource>,
        (f32, f32),
        bool,
        Arc<megi_image::RgbaImage>,
    );
    let mut cache: HashMap<u64, CachedImageEntry> = HashMap::new();
    // `MEGI_TRACE_SCRIPTS=1`: how much of the image phase is decoding versus fetching.
    let trace = std::env::var_os("MEGI_TRACE_SCRIPTS").is_some();
    let mut decode_time = std::time::Duration::ZERO;
    let mut decode_count = 0usize;
    let mut svg_time = std::time::Duration::ZERO;
    let mut svg_count = 0usize;
    // Lazy images, the way a browser fetches them: a reference is worth a round trip only
    // when its box reaches the band the viewport opens around the reader (WHATWG HTML
    // §4.8.4.3.6). Everything past it paints nothing (CSS 2.2 §9.9) and keeps the
    // placeholder, which is where the `--screenshot` budget of a long page is spent today.
    let band = if limits.load_offscreen_images {
        None
    } else {
        Some(super::priority::band_margin(viewport))
    };
    let collect_started = std::time::Instant::now();
    let collected = collect_responsive_image_sources_for_viewport(
        document,
        media,
        limits.device_pixel_ratio,
        layout,
        viewport,
        band,
        limits.max_images,
        limits.max_inline_svgs,
    );
    result.deferred = collected.deferred;
    let sources = collected.sources;
    if collected.discarded > 0 {
        result.capped = collected.discarded;
        // Count only real page references: synthetic inline-SVG replacements are internal
        // nodes with their own budget and must not inflate the reported total (#2250).
        let referenced = collected.discarded + sources.len() - collected.synthetic;
        let rule = if layout.is_some() {
            "nearest to the viewport"
        } else {
            "first in document order"
        };
        warnings.push(format!(
            "page references {referenced} images; loading only the {} {rule} (cap)",
            limits.max_images
        ));
    }
    if collected.synthetic_discarded > 0 {
        warnings.push(format!(
            "page has more than {} synthetic inline-SVG replacement images (cap); the remaining ones are skipped",
            limits.max_inline_svgs
        ));
    }

    let mut resolved = Vec::new();
    for (node_id, src, density) in sources {
        let url = match base_url.join(&src) {
            Ok(url) => url,
            Err(error) => {
                result.failed += 1;
                mark_broken(&mut result, node_id);
                result
                    .warnings
                    .push(format!("skipping image {src:?}: invalid URL ({error})"));
                continue;
            }
        };
        if let Some(policy) = csp
            && !policy.allows_image(&url, base_url)
        {
            result.failed += 1;
            mark_broken(&mut result, node_id);
            result.warnings.push(format!(
                "skipping image {url}: blocked by Content-Security-Policy"
            ));
            continue;
        }
        if no_network && matches!(url.scheme(), Scheme::Http | Scheme::Https) {
            result.failed += 1;
            mark_broken(&mut result, node_id);
            result
                .warnings
                .push(format!("skipping image {url} (--no-network is set)"));
            continue;
        }
        let element = document.node(node_id).as_element();
        // WHATWG HTML §4.8.4.3 presentational hints: a zero-area `<img>` without `alt`
        // can paint no pixels and exposes no text. Skip it instead of paying a fresh
        // same-origin connection for an invisible spacer (HN's `width=0` `s.gif`).
        // Synthetic inline-SVG images are exempt: their data URL costs no connection and
        // skipping them would hide a corrupt-SVG decode failure (WP-5.11).
        let zero_area_spacer = element.is_some_and(|el| {
            el.get_attribute(crate::inline_svg::INLINE_SVG_MARKER)
                .is_none()
                && {
                    let zero_hint = |name: &str| {
                        el.get_attribute(name)
                            .and_then(|value| value.trim().parse::<f32>().ok())
                            .is_some_and(|value| value == 0.0)
                    };
                    (zero_hint("width") || zero_hint("height"))
                        && el
                            .get_attribute("alt")
                            .is_none_or(|alt| alt.trim().is_empty())
                }
        });
        if zero_area_spacer {
            continue;
        }
        let use_cors =
            element.is_some_and(|element| element.get_attribute("crossorigin").is_some());
        resolved.push((node_id, url, use_cors, density));
    }

    let requests: Vec<(&Url, bool, bool)> = resolved
        .iter()
        .map(|(_, url, use_cors, _)| (url, *use_cors, false))
        .collect();
    // Enforce the image byte cap while fetching, not after every response has been
    // buffered (#1213). Restore the caller's cap afterwards so unrelated later fetches
    // keep their original limit.
    let collect_time = collect_started.elapsed();
    let previous_cap = loader.set_max_response_bytes(limits.max_image_bytes);
    let cache_hits_before = loader.cache_hits();
    let fetch_started = std::time::Instant::now();
    let loaded_resources = loader.load_many_checked(&requests);
    let fetch_time = fetch_started.elapsed();
    if std::env::var_os("MEGI_TRACE_PHASES").is_some() {
        eprintln!(
            "images: requests={} cache_hits={} -> {}",
            requests.len(),
            cache_hits_before,
            loader.cache_hits()
        );
    }
    loader.set_max_response_bytes(previous_cap);
    let process_started = std::time::Instant::now();
    let (svg_slots, mut svg_results) = pre_render_svgs(&loaded_resources, fonts);

    let css_size = |raw: (f32, f32), scale_density: bool, density: f32| -> (f32, f32) {
        if scale_density && density.is_finite() && density > 0.0 {
            ((raw.0 / density).max(1.0), (raw.1 / density).max(1.0))
        } else {
            raw
        }
    };

    for (index, ((node_id, url, _use_cors, density), loaded_res)) in
        resolved.into_iter().zip(loaded_resources).enumerate()
    {
        let resource = match loaded_res {
            Ok(resource) => resource,
            Err(error) => {
                result.failed += 1;
                mark_broken(&mut result, node_id);
                result
                    .warnings
                    .push(format!("skipping image {url}: {error}"));
                continue;
            }
        };
        if resource.bytes.len() > limits.max_image_bytes {
            result.failed += 1;
            mark_broken(&mut result, node_id);
            result.warnings.push(format!(
                "skipping image {url}: {} bytes exceeds max_image_bytes ({})",
                resource.bytes.len(),
                limits.max_image_bytes
            ));
            continue;
        }
        // Content-addressed decode cache: the media type participates in the key because
        // SVG sniffing depends on it, while two URLs with identical bytes share one bitmap.
        let cache_key = payload_cache_key(&resource.content_type, &resource.bytes);
        if let Some((cached_resource, raw_size, scale_density, bitmap)) = cache.get(&cache_key)
            && cached_resource.bytes == resource.bytes
        {
            result
                .sizes
                .insert(node_id, css_size(*raw_size, *scale_density, density));
            result.store.insert(node_id, Arc::clone(bitmap));
            result.loaded += 1;
            continue;
        }
        if result.downloaded_bytes + resource.bytes.len() > limits.max_total_bytes {
            // #1666: count every skipped image as failed instead of abandoning the loop, so
            // telemetry reflects all images the page referenced.
            result.failed += 1;
            mark_broken(&mut result, node_id);
            result.warnings.push(format!(
                "image byte budget exhausted at {url} ({} bytes total, max {})",
                result.downloaded_bytes + resource.bytes.len(),
                limits.max_total_bytes
            ));
            continue;
        }
        if matches!(
            megi_image::detect_format(&resource.bytes),
            megi_image::ImageFormat::Png
                | megi_image::ImageFormat::Jpeg
                | megi_image::ImageFormat::Gif
                | megi_image::ImageFormat::WebP
                | megi_image::ImageFormat::Avif
                | megi_image::ImageFormat::Jxl
                | megi_image::ImageFormat::Bmp
                | megi_image::ImageFormat::Ico
        ) {
            let decode_started = std::time::Instant::now();
            let decoded = match limits.max_image_dim {
                Some(max_dim) => megi_image::decode_scaled(&resource.bytes, max_dim),
                None => megi_image::decode(&resource.bytes),
            };
            decode_time += decode_started.elapsed();
            decode_count += 1;
            match decoded {
                Ok(decoded) => {
                    let (width, height) = decoded.dimensions();
                    let pixels = u64::from(width).saturating_mul(u64::from(height));
                    if result.decoded_pixels.saturating_add(pixels)
                        > limits.max_total_decoded_pixels
                    {
                        result.failed += 1;
                        mark_broken(&mut result, node_id);
                        result.warnings.push(format!(
                            "skipping image {url}: decoded pixel budget exhausted ({} + {} > {} pixels)",
                            result.decoded_pixels, pixels, limits.max_total_decoded_pixels
                        ));
                        continue;
                    }
                    result.decoded_pixels = result.decoded_pixels.saturating_add(pixels);
                    result.downloaded_bytes += resource.bytes.len();
                    let size = (width as f32, height as f32);
                    let bitmap = Arc::new(decoded);
                    result.sizes.insert(node_id, css_size(size, true, density));
                    result.store.insert(node_id, Arc::clone(&bitmap));
                    cache.insert(cache_key, (Arc::clone(&resource), size, true, bitmap));
                    result.loaded += 1;
                }
                Err(_) if is_empty_sprite(&resource.bytes) => {
                    // A symbol bank renders nothing; it still counts as loaded so the page is
                    // not reported as having a broken image. No bitmap is stored, so paint
                    // draws the replaced element as empty.
                    result.loaded += 1;
                    result.sizes.insert(node_id, (0.0, 0.0));
                }
                Err(error) => {
                    result.failed += 1;
                    mark_broken(&mut result, node_id);
                    let message = format!("skipping image {url}: {error}");
                    // Broken/unsupported VP8 lossy payloads (e.g. VP8X containers or a
                    // truncated keyframe) keep an explicit WebP-lossy warning.
                    if matches!(
                        megi_image::detect_format(&resource.bytes),
                        megi_image::ImageFormat::WebP
                    ) && error.to_string().contains("VP8")
                    {
                        result.warnings.push(format!(
                            "skipping image {url}: invalid WebP VP8 lossy payload ({error})"
                        ));
                    } else {
                        result.warnings.push(message);
                    }
                }
            }
        } else if svg_assets::looks_like_svg(&resource.content_type, &resource.bytes) {
            let rendered = match svg_slots[index].and_then(|slot| svg_results[slot].take()) {
                Some((rendered, elapsed)) => {
                    svg_time += elapsed;
                    rendered
                }
                None => {
                    let svg_started = std::time::Instant::now();
                    let rendered = svg_assets::render(&resource.bytes, fonts);
                    svg_time += svg_started.elapsed();
                    rendered
                }
            };
            svg_count += 1;
            match rendered {
                Ok(rendered) => {
                    let (width, height) = rendered.raster.dimensions();
                    let pixels = u64::from(width).saturating_mul(u64::from(height));
                    if result.decoded_pixels.saturating_add(pixels)
                        > limits.max_total_decoded_pixels
                    {
                        result.failed += 1;
                        mark_broken(&mut result, node_id);
                        result.warnings.push(format!(
                            "skipping image {url}: decoded pixel budget exhausted ({} + {} > {} pixels)",
                            result.decoded_pixels, pixels, limits.max_total_decoded_pixels
                        ));
                        continue;
                    }
                    result.decoded_pixels = result.decoded_pixels.saturating_add(pixels);
                    result.downloaded_bytes += resource.bytes.len();
                    let bitmap = Arc::new(rendered.raster);
                    result.sizes.insert(node_id, rendered.intrinsic);
                    result.store.insert(node_id, Arc::clone(&bitmap));
                    cache.insert(
                        cache_key,
                        (Arc::clone(&resource), rendered.intrinsic, false, bitmap),
                    );
                    result.loaded += 1;
                    result.svgs_rendered += 1;
                }
                Err(_) if is_empty_sprite(&resource.bytes) => {
                    // A symbol bank renders nothing (SVG 2 §7.2); count it as loaded so the
                    // page is not reported as having a broken image. No bitmap is stored.
                    result.loaded += 1;
                    result.sizes.insert(node_id, (0.0, 0.0));
                }
                Err(error) => {
                    result.failed += 1;
                    mark_broken(&mut result, node_id);
                    result
                        .warnings
                        .push(format!("skipping image {url}: SVG render failed ({error})"));
                }
            }
        } else {
            let format = megi_image::detect_format(&resource.bytes);
            result.failed += 1;
            mark_broken(&mut result, node_id);
            result.warnings.push(format!(
                "skipping image {url}: unsupported format {format:?} (PNG, JPEG, GIF, WebP, AVIF and SVG are decoded)"
            ));
        }
    }

    if trace {
        eprintln!(
            "trace: images collect={:?} fetch={:?} process={:?}; decode {decode_count} raster in {} ms, {svg_count} svg in {} ms",
            collect_time,
            fetch_time,
            process_started.elapsed(),
            decode_time.as_millis(),
            svg_time.as_millis()
        );
    }
    warnings.append(&mut result.warnings);
    result
}

/// True for the `<svg width="0" height="0">` sprites sites inline as symbol banks.
///
/// SVG 2 §7.2: an outermost `svg` with a zero width or height establishes no viewport and
/// renders nothing, so it is not a broken image. Bootstrap Icons ships exactly this shape in
/// `data:image/svg+xml;base64,…` (erlang.org), and counting it as a failure both warned and
/// made `real_site_check` report the whole page as degraded.
fn is_empty_sprite(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
    let Some(start) = head.find("<svg") else {
        return false;
    };
    let root = &head[start..];
    let Some(end) = root.find('>') else {
        return false;
    };
    let tag = &root[..end];
    let declares_zero = |name: &str| {
        tag.find(name)
            .map(|at| &tag[at + name.len()..])
            .and_then(|rest| rest.trim_start().strip_prefix('='))
            .map(|rest| {
                rest.trim_start()
                    .trim_start_matches(['"', '\''])
                    .starts_with('0')
            })
            .unwrap_or(false)
    };
    // A symbol bank is `<svg width="0" height="0">` where every shape lives inside
    // `<symbol>` and is drawn through `<use>` (SVG 2 §7.2): the root paints nothing by
    // design. A root that is only zero along one axis still has a size to report, so it
    // stays a real (failing) render.
    declares_zero("width") && declares_zero("height")
}

#[cfg(test)]
mod empty_sprite_tests {
    use super::is_empty_sprite;

    #[test]
    fn a_symbol_bank_is_not_a_broken_image() {
        // The exact shape erlang.org inlines: a symbols-only sprite.
        let sprite = br##"<svg color="#202020" xmlns="http://www.w3.org/2000/svg" width="0" height="0"><symbol id="a"/></svg>"##;
        assert!(is_empty_sprite(sprite));
    }

    #[test]
    fn one_zero_axis_is_not_a_symbol_bank() {
        // `<svg width="0" height="24">` still has a size to report, so it stays a real
        // render rather than a silently skipped sprite.
        let skewed = br#"<svg width="0" height="24"><symbol id="a"/></svg>"#;
        assert!(!is_empty_sprite(skewed));
        let tall = br#"<svg width="24" height="0"><symbol id="a"/></svg>"#;
        assert!(!is_empty_sprite(tall));
    }

    #[test]
    fn a_zero_width_painted_svg_is_a_broken_image() {
        let corrupt = br#"<svg width="0" height="10"><rect width="10" height="10"/></svg>"#;
        assert!(!is_empty_sprite(corrupt));
    }

    #[test]
    fn a_painted_svg_is_a_real_image() {
        let logo = br#"<svg viewBox="0 0 1594 1397"><path d="M0 0"/></svg>"#;
        assert!(!is_empty_sprite(logo));
        let sized = br#"<svg width="60" height="52"><path d="M0 0"/></svg>"#;
        assert!(!is_empty_sprite(sized));
    }

    #[test]
    fn a_non_svg_payload_is_never_a_sprite() {
        assert!(!is_empty_sprite(b"\x89PNG\r\n\x1a\n"));
    }
}
