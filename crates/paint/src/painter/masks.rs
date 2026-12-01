//! Alpha masks built from computed `mask-image` layers (CSS Masking 1 §6.1, #2332).
//!
//! `mask-image` is a comma-separated list of `<image>` layers. `url()` layers
//! were already decoded by the render crate into the same image cache as
//! `background-image`; gradient layers are rasterized here into an alpha
//! bitmap. Multiple layers are composited with `mask-composite: add` (the
//! initial value), i.e. source-over: the first (top) layer covers the ones below
//! it. The result is an alpha-only mask consumed by the rasterizer's
//! `PushMaskGroup` (`mask-mode: match-source` uses alpha for raster images and
//! CSS gradients).

use super::*;
use megi_css::MaskLayer;

/// Largest mask bitmap edge. Mirrors the budget of the gradient rasterization
/// below so a hostile box cannot allocate an unbounded pixmap.
const MAX_MASK_DIMENSION: u32 = 4096;

/// Builds the composed alpha mask for a box's border box, if it has any usable
/// `mask-image` layer.
///
/// Layer order is top-first, as computed. Single-layer boxes take a fast path
/// that reuses the decoded bitmap or gradient raster verbatim, so documents
/// written before multi-layer support keep their exact pixels. A layer whose
/// `url()` was not fetched/decoded is transparent black per CSS Masking 1 and
/// simply adds no coverage; when no layer yields a bitmap the box paints
/// unmasked, matching the previous fallback.
pub(super) fn mask_bitmap_for_box(
    border: Rect,
    layers: &[MaskLayer],
    backgrounds: &BackgroundImages,
) -> Option<megi_display::MaskImage> {
    match layers {
        [] => None,
        [MaskLayer::Image(url)] => backgrounds
            .get(url)
            .filter(|image| !image.is_empty())
            .map(std::sync::Arc::clone),
        [MaskLayer::Gradient(gradient)] => gradient_mask_bitmap(border, gradient),
        layers => composite_mask_bitmap(border, layers, backgrounds),
    }
}

/// Size of every bitmap generated for a box mask (its border box, capped).
fn mask_dimensions(border: Rect) -> (u32, u32) {
    let width = border.width.ceil().clamp(1.0, MAX_MASK_DIMENSION as f32) as u32;
    let height = border.height.ceil().clamp(1.0, MAX_MASK_DIMENSION as f32) as u32;
    (width, height)
}

/// Rasterizes a `mask-image` gradient into an RGBA alpha mask.
///
/// Gradient alpha is what `mask-mode: alpha` masks with; the colour channels are
/// kept so the bitmap round-trips through the same `MaskImage` type as decoded
/// images.
fn gradient_mask_bitmap(
    border: Rect,
    gradient: &std::sync::Arc<megi_css::Gradient>,
) -> Option<megi_display::MaskImage> {
    let (width, height) = mask_dimensions(border);
    let mut list = DisplayList::new();
    list.items.push(DisplayItem::Gradient {
        rect: Rect::new(0.0, 0.0, width as f32, height as f32),
        gradient: std::sync::Arc::clone(gradient),
    });
    let config = megi_raster::RenderConfig {
        transparent: true,
        ..megi_raster::RenderConfig::default()
    };
    let pixmap = crate::rasterize_display_list_with_config(&list, width, height, config);
    let mut data = Vec::with_capacity((width as usize).saturating_mul(height as usize) * 4);
    for pixel in pixmap.pixels {
        data.extend_from_slice(&[pixel.r, pixel.g, pixel.b, pixel.a]);
    }
    megi_image::RgbaImage::new(width, height, data)
        .ok()
        .map(std::sync::Arc::new)
}

/// Composites every usable layer into one alpha bitmap (`mask-composite: add`).
fn composite_mask_bitmap(
    border: Rect,
    layers: &[MaskLayer],
    backgrounds: &BackgroundImages,
) -> Option<megi_display::MaskImage> {
    let (width, height) = mask_dimensions(border);
    let pixel_count = (width as usize).checked_mul(height as usize)?;
    let mut coverage = vec![0u8; pixel_count];
    let mut has_layer = false;
    // Source-over in list order: paint the bottom layer first, then cover it
    // with the layers above, exactly like the CSS `add` compositing operator.
    for layer in layers.iter().rev() {
        let source = match layer {
            MaskLayer::Image(url) => backgrounds
                .get(url)
                .filter(|image| !image.is_empty())
                .map(std::sync::Arc::clone),
            MaskLayer::Gradient(gradient) => gradient_mask_bitmap(border, gradient),
        };
        let Some(source) = source else {
            continue;
        };
        has_layer = true;
        composite_source_over(&mut coverage, width, height, &source);
    }
    if !has_layer {
        return None;
    }
    let mut data = Vec::with_capacity(pixel_count * 4);
    for alpha in coverage {
        data.extend_from_slice(&[0xFF, 0xFF, 0xFF, alpha]);
    }
    megi_image::RgbaImage::new(width, height, data)
        .ok()
        .map(std::sync::Arc::new)
}

/// Composites `source` over `coverage` with the source-over operator.
///
/// The mask is stretch-fitted to the box using the same pixel mapping as the
/// rasterizer's `paint_mask_group`, so a multi-layer mask samples its bitmaps
/// identically to a single-layer one.
fn composite_source_over(
    coverage: &mut [u8],
    width: u32,
    height: u32,
    source: &megi_image::RgbaImage,
) {
    let (source_width, source_height) = source.dimensions();
    if source_width == 0 || source_height == 0 {
        return;
    }
    let source_width = u64::from(source_width);
    let source_height = u64::from(source_height);
    for y in 0..height {
        let source_y =
            (u64::from(y) * source_height / u64::from(height)).min(source_height - 1) as u32;
        for x in 0..width {
            let source_x =
                (u64::from(x) * source_width / u64::from(width)).min(source_width - 1) as u32;
            let Some(pixel) = source.pixel(source_x, source_y) else {
                continue;
            };
            let source_alpha = u32::from(pixel[3]);
            if source_alpha == 0 {
                continue;
            }
            let index = y as usize * width as usize + x as usize;
            let destination = u32::from(coverage[index]);
            let composited = source_alpha + destination * (255 - source_alpha) / 255;
            coverage[index] = composited.min(255) as u8;
        }
    }
}
