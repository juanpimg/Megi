//! Convenience image-loading entry point with a default media context.

use megi_core::Document;
use megi_net::{ResourceLoader, Url};

use super::load::load_images_with_context;
use super::types::{ImageLimits, LoadedImages};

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
