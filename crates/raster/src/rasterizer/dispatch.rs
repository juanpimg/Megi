use super::*;

pub fn rasterize_display_list(dl: &DisplayList, width: u32, height: u32) -> Pixmap {
    rasterize_display_list_with_config(dl, width, height, RenderConfig::default())
}

pub fn rasterize_display_list_with_config(
    dl: &DisplayList,
    width: u32,
    height: u32,
    config: RenderConfig,
) -> Pixmap {
    let (pixmap, _) = rasterize_display_list_with_font_database_and_stats(
        dl,
        width,
        height,
        config,
        bundled_font_database(),
    );
    pixmap
}

pub fn rasterize_display_list_with_font_database(
    dl: &DisplayList,
    width: u32,
    height: u32,
    config: RenderConfig,
    font_database: &FontDatabase,
) -> Pixmap {
    rasterize_display_list_with_font_database_and_stats(dl, width, height, config, font_database).0
}

pub fn rasterize_display_list_with_font_database_and_stats(
    dl: &DisplayList,
    width: u32,
    height: u32,
    config: RenderConfig,
    font_database: &FontDatabase,
) -> (Pixmap, RasterStats) {
    let mut pixmap = if config.transparent {
        Pixmap::new(width, height)
    } else {
        Pixmap::new_with_background(width, height, config.background)
    };
    let mut cache = TextCache::default();
    let mut budget = PaintBudget {
        depth: 0,
        pixels: 0,
        flatten: false,
        flatten_depth: 0,
    };
    paint_items(
        &mut pixmap,
        &dl.items,
        &mut cache,
        font_database,
        0.0,
        0.0,
        &mut budget,
    );
    (pixmap, cache.stats)
}

mod budget;
mod entry;
mod parallel;

pub(crate) use budget::*;
pub(crate) use entry::*;
pub use parallel::{
    DEFAULT_MAX_PARALLEL_WORKERS, default_parallel_threads, rasterize_display_list_parallel,
    rasterize_display_list_with_font_database_parallel,
};
