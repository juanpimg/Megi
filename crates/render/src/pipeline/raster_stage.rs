//! Raster pass: full frame or a translated vertical band.

use megi_display::{DisplayList, RasterScale};
use megi_fonts::FontDatabase;
use megi_raster::Pixmap;

use crate::{RenderError, Viewport};

/// Rasterizes `display_list` into a `raster_height_css`-tall canvas, shifted by `band_top`.
///
/// Identity scale and height keep the historical fast paths (parallel or serial) and
/// byte-identical output; a band uses the offset primitive so only the visible rows are
/// painted, without rebuilding the display list.
pub(crate) fn rasterize(
    display_list: &DisplayList,
    viewport: Viewport,
    band_top: f32,
    raster_height_css: u32,
    raster_scale: RasterScale,
    threads: usize,
    database: &FontDatabase,
) -> Result<Pixmap, RenderError> {
    let band_viewport = Viewport::new(viewport.width, raster_height_css)?;
    let (raster_width, raster_height) = band_viewport.raster_dimensions(raster_scale)?;
    let scaled;
    let list: &DisplayList = if raster_scale.is_identity() {
        display_list
    } else {
        scaled = raster_scale.apply(display_list);
        &scaled
    };
    let banded = band_top > 0.0 || raster_height_css != viewport.height;
    Ok(if banded {
        megi_raster::rasterize_display_list_with_font_database_offset(
            list,
            raster_width,
            raster_height,
            megi_paint::RenderConfig::default(),
            database,
            0.0,
            -band_top * raster_scale.factor(),
        )
    } else if threads > 1 {
        megi_raster::rasterize_display_list_with_font_database_parallel(
            list,
            raster_width,
            raster_height,
            megi_paint::RenderConfig::default(),
            database,
            threads,
        )
        .0
    } else {
        megi_raster::rasterize_display_list_with_font_database(
            list,
            raster_width,
            raster_height,
            megi_paint::RenderConfig::default(),
            database,
        )
    })
}
