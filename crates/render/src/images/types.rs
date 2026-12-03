//! Public data types and defensive budgets for `<img>` loading.

use std::collections::HashMap;

use megi_core::NodeId;

use crate::inline_svg::DEFAULT_MAX_INLINE_SVGS;

/// Default maximum number of `<img>` elements loaded per page.
///
/// #2250: dense real pages (github 86 images, clarin 171) exceeded the old 64 cap
/// and silently dropped below-the-fold content. The byte and decoded-pixel budgets
/// still bound total memory, so the count cap can be generous.
pub const DEFAULT_MAX_IMAGES: usize = 512;
/// Default maximum downloaded size of one image (8 MiB).
pub const DEFAULT_MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// Default maximum total downloaded image bytes per page (32 MiB).
pub const DEFAULT_MAX_TOTAL_IMAGE_BYTES: usize = 32 * 1024 * 1024;
/// Default maximum total decoded pixels across `<img>` and CSS background images (64 Mpx ≈ 256 MiB RGBA).
pub const DEFAULT_MAX_TOTAL_DECODED_PIXELS: u64 = 64 * 1024 * 1024;

/// Defensive caps and display metrics applied while loading images.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageLimits {
    /// Maximum number of `<img>` elements fetched.
    pub max_images: usize,
    /// Maximum number of synthetic inline-SVG replacement `<img>` nodes loaded
    /// (`RenderOptions::max_inline_svgs`). They do not count against [`Self::max_images`].
    pub max_inline_svgs: usize,
    /// Maximum downloaded bytes for a single image.
    pub max_image_bytes: usize,
    /// Maximum total downloaded image bytes for the page.
    pub max_total_bytes: usize,
    /// Maximum total decoded pixels across all distinct `<img>` bitmaps.
    pub max_total_decoded_pixels: u64,
    /// Optional decode downscale cap (`RenderOptions::max_image_dim`).
    pub max_image_dim: Option<u32>,
    /// Device pixel ratio used when selecting `srcset` / `<picture>` candidates (default `1.0`).
    pub device_pixel_ratio: f32,
    /// Decode `<img>` references laid out outside the viewport band as well
    /// (`RenderOptions::load_offscreen_images`).
    ///
    /// `false` is the lazy default: only the references that reach the viewport grown by
    /// [`IMAGE_BAND_SCREENS`](super::priority::IMAGE_BAND_SCREENS) screens are fetched.
    pub load_offscreen_images: bool,
}

impl Default for ImageLimits {
    fn default() -> Self {
        Self {
            max_images: DEFAULT_MAX_IMAGES,
            max_inline_svgs: DEFAULT_MAX_INLINE_SVGS,
            max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
            max_total_bytes: DEFAULT_MAX_TOTAL_IMAGE_BYTES,
            max_total_decoded_pixels: DEFAULT_MAX_TOTAL_DECODED_PIXELS,
            max_image_dim: None,
            device_pixel_ratio: 1.0,
            load_offscreen_images: false,
        }
    }
}

/// Result of the image-loading stage.
pub struct LoadedImages {
    /// Decoded images keyed by their `<img>` DOM node.
    pub store: megi_paint::ImageStore,
    /// Intrinsic `(width, height)` in CSS px, ready for layout's replaced sizes.
    pub sizes: HashMap<NodeId, (f32, f32)>,
    /// Images successfully fetched and decoded.
    pub loaded: usize,
    /// Images that failed (fetch error, too large, unsupported format, ...).
    pub failed: usize,
    /// `<img>` nodes whose image cannot be displayed at all: URL resolution, CSP,
    /// `--no-network`, fetch, byte/pixel budgets, decode, SVG rendering or the format
    /// check rejected it. Browsers render these as *broken images* (their `alt` text
    /// takes part in the flow) instead of a replaced element with a guessed size, so
    /// `render` records [`megi_layout::BROKEN_IMAGE_SIZE`] for each of them in
    /// [`Self::sizes`]. Images skipped only because they are deferred (viewport band)
    /// or capped (image budget) are **not** broken: they keep the placeholder box.
    pub broken: Vec<NodeId>,
    /// Real page `<img>` references discarded solely by the `max_images` cap (#2250).
    /// Synthetic inline-SVG replacements are never counted here: they have their own budget.
    pub capped: usize,
    /// References left undecoded because they are outside the viewport band
    /// ([`super::IMAGE_BAND_SCREENS`]), real page `<img>` elements and synthetic inline-SVG
    /// replacements alike. Deferring is the lazy default, not a cap: these images paint
    /// nothing and cost no round trip.
    pub deferred: usize,
    /// Downloaded (compressed) image bytes actually accepted.
    pub downloaded_bytes: usize,
    /// Total decoded pixels (`width * height`) across distinct decoded bitmaps.
    pub decoded_pixels: u64,
    /// `<img>` images that were SVGs rasterized through the `svg` crate.
    pub svgs_rendered: usize,
    /// Non-fatal warnings produced by this stage.
    pub warnings: Vec<String>,
}

/// Parsed descriptor on a single `srcset` image candidate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SrcsetDescriptor {
    /// Pixel density multiplier (`1x`, `2x`, or default `1x`).
    Density(f32),
    /// Physical width descriptor (`400w`, `800w`, ...).
    Width(u32),
}

/// One parsed candidate entry from an HTML `srcset` attribute.
#[derive(Clone, Debug, PartialEq)]
pub struct SrcsetCandidate {
    /// Raw (unjoined) URL string for the candidate.
    pub url: String,
    /// Parsed `w` or `x` descriptor.
    pub descriptor: SrcsetDescriptor,
}
