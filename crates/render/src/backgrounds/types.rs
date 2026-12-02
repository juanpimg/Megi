use megi_core::NodeId;

pub const DEFAULT_MAX_BACKGROUNDS: usize = 32;

pub const DEFAULT_MAX_BACKGROUND_BYTES: usize = 8 * 1024 * 1024;

pub const DEFAULT_MAX_TOTAL_BACKGROUND_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackgroundLimits {
    pub max_backgrounds: usize,

    pub max_background_bytes: usize,

    pub max_total_bytes: usize,

    pub max_total_decoded_pixels: u64,

    pub max_image_dim: Option<u32>,
}

impl Default for BackgroundLimits {
    fn default() -> Self {
        Self {
            max_backgrounds: DEFAULT_MAX_BACKGROUNDS,
            max_background_bytes: DEFAULT_MAX_BACKGROUND_BYTES,
            max_total_bytes: DEFAULT_MAX_TOTAL_BACKGROUND_BYTES,
            max_total_decoded_pixels: crate::images::DEFAULT_MAX_TOTAL_DECODED_PIXELS,
            max_image_dim: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackgroundReference {
    pub node: NodeId,
    /// Raw CSS URL string exactly as stored in [`megi_css::ComputedStyle`] (the paint map key).
    pub raw_url: String,

    pub kind: BackgroundKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundKind {
    Background,

    ListStyleImage,

    MaskImage,
}

pub struct LoadedBackgrounds {
    /// Paint-ready map: raw CSS URL → decoded RGBA bitmap (shared between both kinds).
    pub images: megi_paint::BackgroundImages,

    pub references: usize,

    pub loaded: usize,

    pub failed: usize,

    pub svgs_rendered: usize,

    pub downloaded_bytes: usize,

    pub decoded_pixels: u64,

    pub warnings: Vec<String>,
}

impl LoadedBackgrounds {
    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }
}
