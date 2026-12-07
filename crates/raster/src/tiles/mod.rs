//! Tile-based damage tracking.
//!
//! An additive layer over the reference rasterizer: the frame is split into a
//! [`TileGrid`], every tile gets a content [`TileKey`], and a [`TileCache`]
//! keeps the rasterized interiors so an unchanged tile is memcpy'd instead of
//! repainted. [`rasterize_with_tiles`] paints only the tiles whose key missed,
//! with a context margin (bleed) around each tile so antialiasing, blur tails
//! and backdrop filters see the same neighbourhood as the full-frame raster.
//!
//! The reference path ([`rasterize_display_list`]) is untouched: the tile path
//! falls back to it whenever exactness cannot be guaranteed (oversized canvas,
//! or a list requiring more than [`MAX_TILE_BLEED`] pixels of context).
//!
//! ## Cost model
//!
//! Key building scans the item list once per tile and a miss paints the list
//! into the tile canvas without bounds culling (a transform may displace an
//! item into the tile). Work is therefore O(items x tiles) per frame on the
//! first frame, while every later frame only pays the scan for unchanged tiles
//! and the paint for damaged ones. The cache stores tile interiors only; the
//! bleed border is transient.

mod cache;
mod grid;
mod hash;
mod key;

use megi_display::{Color, DisplayList, Rect};

use crate::rasterizer::{
    NodeTables, PaintBudget, Pixmap, TextCache, bundled_font_database, paint_items, pixel_count,
    rasterize_display_list, with_culling_disabled,
};

pub use cache::{DEFAULT_TILE_CACHE_BYTES, TileCache, TileStats};
pub use grid::{TILE_HEIGHT, TILE_WIDTH, Tile, TileGrid};
pub use key::TileKey;

use key::tile_bleed;

/// Upper bound on the context margin around a tile.
///
/// Painting a tile allocates `(tile + 2 * bleed)` square pixels, so a larger
/// margin costs memory and hash work per tile. Lists that need more (giant
/// text, far-reaching drop shadows inside backdrop filters) take the reference
/// path instead of painting an inexact frame.
pub const MAX_TILE_BLEED: u32 = 512;

/// Rasterizes `list` into a `width`x`height` frame, reusing cached tiles.
///
/// Tiles whose [`TileKey`] is cached are copied verbatim; misses are painted
/// into a canvas grown by the list's required bleed and only their interior is
/// stored and composited. The returned pixels are byte-identical to
/// [`rasterize_display_list`] for every list the tile path accepts.
pub fn rasterize_with_tiles(
    list: &DisplayList,
    width: u32,
    height: u32,
    cache: &mut TileCache,
) -> Pixmap {
    if width == 0 || height == 0 || pixel_count(width, height).is_none() {
        cache.record_fallback();
        return rasterize_display_list(list, width, height);
    }
    let Some(bleed) = tile_bleed(list) else {
        cache.record_fallback();
        return rasterize_display_list(list, width, height);
    };
    let grid = TileGrid::new(width, height);
    let mut output = Pixmap::new_with_background(width, height, Color::WHITE);
    let mut text_cache = TextCache::default();
    text_cache.begin_pass();
    let database = bundled_font_database();
    let mut keys = key::TileKeyBuilder::new(list, bleed);
    for tile in grid.iter() {
        let tile_key = keys.key(tile);
        if cache.copy_into(tile_key, tile, &mut output) {
            continue;
        }
        let canvas_width = tile.width + 2 * bleed;
        let canvas_height = tile.height + 2 * bleed;
        let mut canvas = Pixmap::new_with_background(canvas_width, canvas_height, Color::WHITE);
        let dx = bleed as f32 - tile.x as f32;
        let dy = bleed as f32 - tile.y as f32;
        // The reference canvas *is* the page: it clips shadows, backdrop
        // filters and offscreen groups at the page edge. A tile canvas extends
        // past that edge, so clip it back to the page rect (in tile-local
        // coordinates) or blur tails at the edge would see more context than
        // the reference and differ.
        canvas.push_clip(Rect::new(dx, dy, width as f32, height as f32));
        let mut budget = PaintBudget {
            depth: 0,
            pixels: 0,
            flatten: false,
            flatten_depth: 0,
        };
        // The reference path may cull items by their untransformed bounds; a
        // tile cannot, or transformed content painting into it would vanish.
        with_culling_disabled(|| {
            paint_items(
                &mut canvas,
                &list.items,
                &mut text_cache,
                database,
                dx,
                dy,
                NodeTables::new(list),
                &mut budget,
            );
        });
        let row = tile.width as usize;
        let mut pixels = Vec::with_capacity(row * tile.height as usize);
        for y in 0..tile.height {
            let src = ((y + bleed) * canvas_width + bleed) as usize;
            let slice = &canvas.pixels[src..src + row];
            pixels.extend_from_slice(slice);
            let dst = ((tile.y + y) * width + tile.x) as usize;
            output.pixels[dst..dst + row].copy_from_slice(slice);
        }
        cache.store(tile_key, tile, pixels);
    }
    output
}
