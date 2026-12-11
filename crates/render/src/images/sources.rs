//! DOM traversal that resolves the chosen `<img>`/`<picture>` source URLs.

use std::collections::HashMap;

use megi_core::{Document, ElementData, NodeId};
use megi_layout::Rect;

use super::priority;
use super::selection::{is_supported_image_mime, select_image_candidate};
use super::types::DEFAULT_MAX_IMAGES;
use crate::inline_svg::{DEFAULT_MAX_INLINE_SVGS, INLINE_SVG_MARKER};

/// Data-URL prefix of every synthetic inline-SVG replacement image.
const INLINE_SVG_DATA_PREFIX: &str = "data:image/svg+xml;base64,";

/// Resolves the selected `(url, effective_density)` for an `<img>` element, taking into
/// account any enclosing `<picture>` container's `<source media/type/srcset/sizes>` children.
pub fn resolve_element_image_source(
    document: &Document,
    img_node: NodeId,
    media: &megi_css::MediaContext,
    dpr: f32,
) -> Option<(String, f32)> {
    let img_el = document.node(img_node).as_element()?;
    let img_sizes = img_el.get_attribute("sizes");

    // Check enclosing `<picture>` for preceding matching `<source>` siblings.
    if let Some(parent_id) = document.node(img_node).parent
        && let Some(parent_el) = document.node(parent_id).as_element()
        && parent_el.local_name.eq_ignore_ascii_case("picture")
    {
        for sibling_id in document.children(parent_id) {
            if sibling_id == img_node {
                break;
            }
            let Some(source_el) = document.node(sibling_id).as_element() else {
                continue;
            };
            if !source_el.local_name.eq_ignore_ascii_case("source") {
                continue;
            }
            if let Some(media_attr) = source_el
                .get_attribute("media")
                .map(|v| v.trim().to_owned())
                && !media_attr.is_empty()
            {
                let list = megi_css::media::parse_media_query_list(&media_attr);
                if !megi_css::media::evaluate(&list, media) {
                    continue;
                }
            }
            if let Some(type_attr) = source_el.get_attribute("type").map(|v| v.trim().to_owned())
                && !type_attr.is_empty()
                && !is_supported_image_mime(&type_attr)
            {
                continue;
            }
            let Some(source_srcset) = source_el
                .get_attribute("srcset")
                .map(|v| v.trim().to_owned())
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let sizes = source_el
                .get_attribute("sizes")
                .or_else(|| img_sizes.clone());
            if let Some(chosen) =
                select_image_candidate(Some(&source_srcset), None, sizes.as_deref(), media, dpr)
            {
                return Some(chosen);
            }
        }
    }

    select_image_candidate(
        img_el.get_attribute("srcset").as_deref(),
        img_el.get_attribute("src").as_deref(),
        img_sizes.as_deref(),
        media,
        dpr,
    )
}

/// Resolves only the chosen URL string for an `<img>` element (shared with shell callers).
pub fn resolve_img_source(
    document: &Document,
    img_node: NodeId,
    media: &megi_css::MediaContext,
    dpr: f32,
) -> Option<String> {
    resolve_element_image_source(document, img_node, media, dpr).map(|(url, _)| url)
}

/// Collects `(NodeId, src, effective_density)` triples for every `<img>` using responsive
/// selection (`<picture>` / `<source>`, `srcset`, `sizes`, `dpr`).
pub fn collect_responsive_image_sources(
    document: &Document,
    media: &megi_css::MediaContext,
    dpr: f32,
) -> Vec<(NodeId, String, f32)> {
    collect_responsive_image_sources_with_limit(
        document,
        media,
        dpr,
        DEFAULT_MAX_IMAGES,
        DEFAULT_MAX_INLINE_SVGS,
    )
    .sources
}

/// Sources selected within their budgets plus the counts of references dropped by them.
pub struct CollectedImageSources {
    /// Real page `<img>` sources and synthetic inline-SVG replacement `<img>` sources, in
    /// the order they must be loaded: nearest to the viewport first when the caller supplied
    /// a layout, document order otherwise. Byte and decoded-pixel budgets are consumed in
    /// this order, so an exhausted budget also costs the images farthest from the reader.
    pub sources: Vec<(NodeId, String, f32)>,
    /// Real page `<img>` references dropped by the `max_images` budget.
    pub discarded: usize,
    /// Synthetic inline-SVG replacement images included in `sources`.
    pub synthetic: usize,
    /// Synthetic inline-SVG replacement images dropped by the `max_inline_svgs` budget
    /// (defensive: the inline-SVG pass caps itself to the same value, so the pipeline should
    /// never reach this; only spoofed marker attributes or direct callers can).
    pub synthetic_discarded: usize,
    /// References left undecoded because their box is outside the viewport band, real page
    /// `<img>` elements and synthetic inline-SVG replacements alike. Deferring them is not a
    /// budget drop: they paint nothing (CSS 2.2 §9.9), so they are neither loaded nor
    /// reported as capped.
    pub deferred: usize,
}

/// An `<img>` element that resolves to a loadable source, remembered until the budget
/// decides whether it is kept. The URL is deliberately not stored: resolving it again for
/// the handful of kept candidates costs less than keeping every URL of an image-heavy page.
struct ImageCandidate {
    node: NodeId,
    /// Position in document order; the final tie-break of the visibility ranking.
    doc_index: u32,
    /// Synthetic inline-SVG replacement: charged to `max_inline_svgs`, not `max_images`.
    synthetic: bool,
}

/// Whether an `<img>` element is the synthetic replacement for an inline `<svg>`.
///
/// Requires both the marker the inline-SVG pass sets and the SVG data-URL shape, so page
/// authors cannot spoof the marker on a real image to escape the `max_images` budget (#2250).
fn is_inline_svg_replacement(element: &ElementData, src: &str) -> bool {
    element.get_attribute(INLINE_SVG_MARKER).is_some() && src.starts_with(INLINE_SVG_DATA_PREFIX)
}

/// Real and synthetic image-reference counts for one document.
///
/// Real page `<img>` references spend [`ImageLimits::max_images`](super::ImageLimits);
/// synthetic replacements for inline `<svg>` spend `max_inline_svgs`. Keeping them apart is
/// what lets the provisional layout be skipped when only the inline-SVG pass is near its
/// own cap: the replacement pass already bounded those nodes, and they must not make the
/// real-image budget look exhausted (#2250).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageReferenceBound {
    /// `<img>` references authored by the page.
    pub real: usize,
    /// Synthetic `<img src="data:image/svg+xml;base64,…">` replacements (marker + prefix).
    pub synthetic: usize,
}

impl ImageReferenceBound {
    /// Total `<img>` nodes that can reach the loader.
    pub const fn total(self) -> usize {
        self.real + self.synthetic
    }

    /// Whether a budget is exhausted and the visibility geometry pass is worth paying.
    ///
    /// The inline-SVG pass already caps synthetic nodes to `max_inline_svgs`, so a page with
    /// 300 inline SVGs and two real images has `synthetic == 256`, `real == 2` and needs no
    /// provisional layout. A synthetic count above its own cap (only reachable through
    /// spoofed markers or a direct caller) still asks for geometry, because then the wave
    /// must choose which synthetic replacements to keep.
    pub const fn needs_geometry(self, max_images: usize, max_inline_svgs: usize) -> bool {
        self.real > max_images || self.synthetic > max_inline_svgs
    }
}

/// Upper bound of the image references a document can load, split by budget owner.
///
/// Counts `<img>` elements that declare `src`/`srcset` or that sit inside a `<picture>`
/// (their `<source>` supplies the URL). Every reference the resolver can return is declared
/// in one of those places, so a document whose bound fits the budget cannot lose an image.
/// Callers use it to skip the geometry pass the ranking needs when nothing is going to be
/// dropped. Iterative; allocates only the traversal stack.
pub fn image_reference_bound(document: &Document) -> ImageReferenceBound {
    let mut bound = ImageReferenceBound::default();
    let mut stack = vec![document.root()];
    while let Some(node_id) = stack.pop() {
        if let Some(element) = document.node(node_id).as_element()
            && element.local_name.eq_ignore_ascii_case("img")
            && (element.get_attribute("src").is_some()
                || element.get_attribute("srcset").is_some()
                || document
                    .node(node_id)
                    .parent
                    .and_then(|parent| document.node(parent).as_element())
                    .is_some_and(|parent| parent.local_name.eq_ignore_ascii_case("picture")))
        {
            let synthetic = element
                .get_attribute("src")
                .is_some_and(|src| is_inline_svg_replacement(element, &src));
            if synthetic {
                bound.synthetic += 1;
            } else {
                bound.real += 1;
            }
        }
        // Push children reversed so the stack pops them in document order.
        let children: Vec<NodeId> = document.children(node_id).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    bound
}

/// Like [`collect_responsive_image_sources`], but bounded by the caller's configured
/// `max_images` and `max_inline_svgs` budgets instead of fixed internal literals (#2379).
/// Real `<img>` references beyond `max_images` are counted in `discarded` (for
/// `images_capped` telemetry) without being stored; synthetic inline-SVG replacements are
/// counted against `max_inline_svgs` instead, so they never consume the real-image budget
/// (#2250).
pub fn collect_responsive_image_sources_with_limit(
    document: &Document,
    media: &megi_css::MediaContext,
    dpr: f32,
    max_images: usize,
    max_inline_svgs: usize,
) -> CollectedImageSources {
    let candidates = collect_image_candidates(document, media, dpr);
    select_image_sources(
        document,
        media,
        dpr,
        &candidates,
        None,
        Rect::ZERO,
        None,
        max_images,
        max_inline_svgs,
    )
}

/// Like the limit-aware collector, but spends the budget on the
/// images nearest to the reader instead of the ones closest to the top of the document.
///
/// `layout` is the box tree used to locate each `<img>` (a provisional layout, computed
/// before any image is fetched); `None` keeps document order, which is what a caller with
/// no geometry can do. `band` is the width, in CSS pixels, of the band around `viewport`
/// inside which a reference is worth decoding: `Some(margin)` defers everything outside it
/// to the placeholder, and `None` — or a `layout` of `None`, which has no geometry to judge
/// with — keeps every reference of the page. The selection stays deterministic for a given
/// document, layout, viewport and band, and never exceeds the budgets.
#[allow(clippy::too_many_arguments)]
pub fn collect_responsive_image_sources_for_viewport(
    document: &Document,
    media: &megi_css::MediaContext,
    dpr: f32,
    layout: Option<&megi_layout::LayoutBox>,
    viewport: Rect,
    band: Option<f32>,
    max_images: usize,
    max_inline_svgs: usize,
) -> CollectedImageSources {
    let candidates = collect_image_candidates(document, media, dpr);
    let rects = layout.map(|root| {
        let wanted = candidates.iter().map(|candidate| candidate.node).collect();
        priority::laid_out_rects(root, &wanted)
    });
    select_image_sources(
        document,
        media,
        dpr,
        &candidates,
        rects.as_ref(),
        viewport,
        band,
        max_images,
        max_inline_svgs,
    )
}

/// Walks the document in tree order and remembers every `<img>` that resolves to a source.
fn collect_image_candidates(
    document: &Document,
    media: &megi_css::MediaContext,
    dpr: f32,
) -> Vec<ImageCandidate> {
    let mut candidates = Vec::new();
    let mut stack = vec![document.root()];
    while let Some(node_id) = stack.pop() {
        let node = document.node(node_id);
        if let Some(element) = node.as_element()
            && element.local_name.eq_ignore_ascii_case("img")
            && let Some((src, _)) = resolve_element_image_source(document, node_id, media, dpr)
        {
            candidates.push(ImageCandidate {
                node: node_id,
                doc_index: candidates.len() as u32,
                synthetic: is_inline_svg_replacement(element, &src),
            });
        }
        // Push children reversed so the stack pops them in document order.
        let children: Vec<NodeId> = document.children(node_id).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    candidates
}

/// Keeps the candidates the budgets allow, resolving the URLs of the survivors.
///
/// With `rects` the survivors are the ones nearest to `viewport`; without it they are the
/// first ones in document order. `band` defers a candidate whose box is outside the band of
/// that width around `viewport` (WHATWG HTML §4.8.4.3.6): it never spends a budget slot and
/// its URL is never resolved, so nothing is fetched for an image the reader cannot reach.
/// Both paths agree on the budgets and on what counts as a discarded reference.
#[allow(clippy::too_many_arguments)]
fn select_image_sources(
    document: &Document,
    media: &megi_css::MediaContext,
    dpr: f32,
    candidates: &[ImageCandidate],
    rects: Option<&HashMap<NodeId, Rect>>,
    viewport: Rect,
    band: Option<f32>,
    max_images: usize,
    max_inline_svgs: usize,
) -> CollectedImageSources {
    let mut ranked: Vec<(priority::RankKey, usize)> = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| {
            let rect = rects.and_then(|rects| rects.get(&candidate.node).copied());
            (priority::rank(candidate.doc_index, rect, viewport), index)
        })
        .collect();
    // `RankKey` ends in the document index, so no two entries compare equal and the
    // unstable sort is still a deterministic total order.
    ranked.sort_unstable_by_key(|(key, _)| *key);

    let mut collected = CollectedImageSources {
        sources: Vec::new(),
        discarded: 0,
        synthetic: 0,
        synthetic_discarded: 0,
        deferred: 0,
    };
    let mut real = 0usize;
    let mut synthetic = 0usize;
    for (_, index) in ranked {
        let candidate = &candidates[index];
        let rect = rects.and_then(|rects| rects.get(&candidate.node).copied());
        if band.is_some_and(|margin| !priority::within_band(rect, viewport, margin)) {
            // Deferring is the laziness of a browser, not the budget: the reference costs
            // nothing and paints nothing, so it is counted apart from `discarded`.
            collected.deferred += 1;
            continue;
        }
        if candidate.synthetic {
            if synthetic == max_inline_svgs {
                collected.synthetic_discarded += 1;
                continue;
            }
            synthetic += 1;
        } else {
            if real == max_images {
                collected.discarded += 1;
                continue;
            }
            real += 1;
        }
        if let Some((src, density)) =
            resolve_element_image_source(document, candidate.node, media, dpr)
        {
            if candidate.synthetic {
                collected.synthetic += 1;
            }
            collected.sources.push((candidate.node, src, density));
        }
    }
    collected
}

/// Collects `(NodeId, src)` pairs for every `<img>` element (including `srcset`/`<picture>`),
/// in tree order, evaluated with default media context and `1.0` DPR.
pub fn collect_image_sources(document: &Document) -> Vec<(NodeId, String)> {
    collect_responsive_image_sources(document, &megi_css::MediaContext::default(), 1.0)
        .into_iter()
        .map(|(id, src, _)| (id, src))
        .collect()
}

#[cfg(test)]
mod reference_bound_tests {
    use super::*;

    #[test]
    fn real_images_and_inline_svg_replacements_count_against_different_budgets() {
        let marker = crate::inline_svg::INLINE_SVG_MARKER;
        let html = format!(
            "<body>\
               <img src=\"a.png\">\
               <img src=\"data:image/svg+xml;base64,PHN2Zy8+\" {marker}=\"1\">\
               <img srcset=\"b.png 1x\">\
               <picture><source srcset=\"c.png\"><img alt=\"\"></picture>\
             </body>"
        );
        let document = megi_html::parse_document(&html, false);
        let bound = image_reference_bound(&document);
        assert_eq!(bound.real, 3, "a.png, b.png and the <picture> fallback");
        assert_eq!(bound.synthetic, 1, "the marked data: SVG replacement");
        assert_eq!(bound.total(), 4);

        assert!(!bound.needs_geometry(256, 256));
        assert!(bound.needs_geometry(2, 256), "real budget exhausted");
        assert!(bound.needs_geometry(256, 0), "synthetic budget exhausted");
    }
}
