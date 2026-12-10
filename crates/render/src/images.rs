//! # `<img>` discovery, loading, decoding and intrinsic sizes (WP-5.7)
//!
//! `render` resolves every `<img src>` against the document base URL, fetches it
//! with the shared [`megi_net::ResourceLoader`] (HTTP cache, redirects, TLS, caps and
//! `--no-network`) and decodes it with the dependency-free `image` crate.
//!
//! ## Policy (mirrors the stylesheet loader)
//!
//! - Missing/blocked/failed subresources are **non-fatal**: the render yields a
//!   warning, and an `<img>` that cannot be displayed is laid out the way browsers
//!   render a *broken image* (WHATWG HTML §4.8.4.3): its `alt` text takes part in the
//!   surrounding line instead of a guessed replaced box, and no placeholder is
//!   painted. Deferred (outside the viewport band) and budget-capped images are not
//!   broken: they keep the gray placeholder box (painted by
//!   `megi_paint::IMAGE_PLACEHOLDER`) because their size is simply not known yet.
//! - PNG, baseline/progressive JPEG, GIF (first frame), **lossless WebP (VP8L)** and
//!   **lossy WebP (VP8 keyframe)** are decoded with the in-tree `image` crate;
//!   unsupported JPEG variants and corrupt/unsupported WebP payloads produce a
//!   non-fatal warning and a placeholder, never a hard error.
//! - Defensive caps, configurable through [`crate::RenderOptions`]:
//!   [`DEFAULT_MAX_IMAGES`] images, [`DEFAULT_MAX_IMAGE_BYTES`] per image and
//!   [`DEFAULT_MAX_TOTAL_IMAGE_BYTES`] of downloaded image bytes per page.
//! - Only the references a reader can reach are fetched and decoded: the wave keeps the
//!   ones whose laid-out box intersects the viewport grown by [`IMAGE_BAND_SCREENS`]
//!   screens (WHATWG HTML §4.8.4.3.6, CSS 2.2 §9.9), and every other image keeps the
//!   placeholder box. [`crate::RenderOptions::load_offscreen_images`] turns the band off
//!   for routes that rasterize a document which is not one scrolled window (PDF print).
//! - When the image budget has to drop references, it keeps the ones nearest to the
//!   viewport rather than the first ones in document order (WHATWG HTML §4.8.4.3.6,
//!   CSS 2.2 §9.9): the placeholders a reader sees are then the ones farthest from the
//!   reader's eye, and the loaded set stays deterministic for a given document and
//!   viewport.
//! - Remote images require network access: under `--no-network`, `http(s)`
//!   images are skipped with a warning (offline tests use `file:`/`data:`).
//!
//! The decoded RGBA pixels and the intrinsic `(width, height)` sizes are handed
//! to `paint` ([`megi_paint::ImageStore`]) and `layout`
//! (`layout_document_with_measurer_and_replaced_sizes`), respectively.

mod api;
mod load;
mod load_sprite;
mod prerender;
mod priority;
#[cfg(feature = "js")]
mod probe;
mod selection;
mod sources;
#[cfg(test)]
mod tests;
mod types;

pub use api::load_images;
pub use load::load_images_with_context;
pub use priority::IMAGE_BAND_SCREENS;
#[cfg(feature = "js")]
pub(crate) use probe::{ProbeOutcome, collect_probe_requests, probe_requests_with_loader};
pub use selection::{
    is_supported_image_mime, parse_srcset, resolve_sizes, sanitize_dpr, select_image_candidate,
};
pub use sources::{
    ImageReferenceBound, collect_image_sources, collect_responsive_image_sources,
    collect_responsive_image_sources_for_viewport, image_reference_bound,
    resolve_element_image_source, resolve_img_source,
};
pub use types::{
    DEFAULT_MAX_IMAGE_BYTES, DEFAULT_MAX_IMAGES, DEFAULT_MAX_TOTAL_DECODED_PIXELS,
    DEFAULT_MAX_TOTAL_IMAGE_BYTES, ImageLimits, LoadedImages, SrcsetCandidate, SrcsetDescriptor,
};
