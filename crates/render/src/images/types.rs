use std::collections::HashMap;

use megi_core::NodeId;

use crate::inline_svg::DEFAULT_MAX_INLINE_SVGS;

pub const DEFAULT_MAX_IMAGES: usize = 512;

pub const DEFAULT_MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;

pub const DEFAULT_MAX_TOTAL_IMAGE_BYTES: usize = 32 * 1024 * 1024;
/// Default maximum total decoded pixels across `<img>` and CSS background images (64 Mpx ≈ 256 MiB RGBA).
pub const DEFAULT_MAX_TOTAL_DECODED_PIXELS: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageLimits {
    pub max_images: usize,
    /// Maximum number of synthetic inline-SVG replacement `<img>` nodes loaded
    /// (`RenderOptions::max_inline_svgs`). They do not count against [`Self::max_images`].
    pub max_inline_svgs: usize,

    pub max_image_bytes: usize,

    pub max_total_bytes: usize,

    pub max_total_decoded_pixels: u64,

    pub max_image_dim: Option<u32>,

    pub device_pixel_ratio: f32,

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

pub struct LoadedImages {
    /// Decoded images keyed by their `<img>` DOM node.
    pub store: megi_paint::ImageStore,
    /// Intrinsic `(width, height)` in CSS px, ready for layout's replaced sizes.
    pub sizes: HashMap<NodeId, (f32, f32)>,

    pub loaded: usize,

    pub failed: usize,
    /// Real page `<img>` references discarded solely by the `max_images` cap (#2250).
    /// Synthetic inline-SVG replacements are never counted here: they have their own budget.
    pub capped: usize,
    /// References left undecoded because they are outside the viewport band
    /// ([`super::IMAGE_BAND_SCREENS`]), real page `<img>` elements and synthetic inline-SVG
    /// replacements alike. Deferring is the lazy default, not a cap: these images paint
    /// nothing and cost no round trip.
    pub deferred: usize,

    pub downloaded_bytes: usize,

    pub decoded_pixels: u64,

    pub svgs_rendered: usize,

    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SrcsetDescriptor {
    Density(f32),

    Width(u32),
}

/// One parsed candidate entry from an HTML `srcset` attribute.
#[derive(Clone, Debug, PartialEq)]
pub struct SrcsetCandidate {
    /// Raw (unjoined) URL string for the candidate.
    pub url: String,

    pub descriptor: SrcsetDescriptor,
}
