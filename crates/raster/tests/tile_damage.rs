//! Tile-based damage tracking: byte identity, reuse, invalidation and eviction.
//!
//! The tile path is an additive layer over the reference rasterizer: a frame is
//! split into tiles, each tile is content-addressed and cached, and only tiles
//! whose key changed are painted again. These tests pin the three properties the
//! design promises: identical pixels, zero work for an unchanged list, and
//! damage limited to the tiles an edit intersects.

mod support;

use std::sync::Arc;

use megi_display::{
    ClipNode, Color, DisplayItem, DisplayList, FilterFunction, Rect, RgbaImage, SpatialNode,
};
use megi_raster::{
    TILE_HEIGHT, TILE_WIDTH, TileCache, TileGrid, TileKey, rasterize_display_list,
    rasterize_with_tiles,
};
use support::{CANVAS_H, CANVAS_W, assert_tiles_match_reference, rich_list, solid, text};
#[test]
fn tile_rasterization_is_byte_identical_to_full_raster() {
    let list = rich_list();
    assert_tiles_match_reference(&list, CANVAS_W, CANVAS_H);
    // Degenerate canvases stay on the reference path and must match too.
    assert_tiles_match_reference(&DisplayList::new(), 4, 4);
    assert_tiles_match_reference(&list, 0, 10);
}

#[test]
fn tile_rasterization_is_byte_identical_on_odd_canvas_sizes() {
    let list = rich_list();
    // 513x257: a 1-px remainder in both axes and a prime width.
    assert_tiles_match_reference(&list, 513, 257);
    assert_tiles_match_reference(&list, 1, 1);
}

#[test]
fn tile_grid_covers_the_canvas_exactly_once() {
    let grid = TileGrid::new(700, 520);
    assert_eq!(grid.columns(), 3);
    assert_eq!(grid.rows(), 3);
    assert_eq!(grid.len(), 9);
    let mut covered = 0u64;
    for tile in grid.iter() {
        assert!(tile.width > 0 && tile.height > 0);
        assert!(tile.width <= TILE_WIDTH && tile.height <= TILE_HEIGHT);
        covered += u64::from(tile.width) * u64::from(tile.height);
    }
    assert_eq!(covered, 700 * 520);
}

#[test]
fn unchanged_display_list_rasterizes_zero_tiles() {
    let list = rich_list();
    let mut cache = TileCache::new(8 * 1024 * 1024);
    let first = rasterize_with_tiles(&list, CANVAS_W, CANVAS_H, &mut cache);
    let after_first = cache.stats();
    assert_eq!(after_first.tiles, 9);
    assert_eq!(after_first.rasterized, 9);
    assert_eq!(after_first.reused, 0);

    cache.reset_stats();
    let second = rasterize_with_tiles(&list, CANVAS_W, CANVAS_H, &mut cache);
    let after_second = cache.stats();
    assert_eq!(after_second.tiles, 9);
    assert_eq!(
        after_second.rasterized, 0,
        "unchanged frame repainted tiles"
    );
    assert_eq!(after_second.reused, 9);
    assert_eq!(after_second.evicted, 0);
    assert_eq!(first.pixels, second.pixels);
}

#[test]
fn changed_item_rerasterizes_only_intersecting_tiles() {
    let mut list = rich_list();
    let mut cache = TileCache::new(8 * 1024 * 1024);
    let _ = rasterize_with_tiles(&list, CANVAS_W, CANVAS_H, &mut cache);
    cache.reset_stats();

    // Item 1 is the 20x20 probe fully inside tile 0.
    list.items[1] = solid(Rect::new(10.0, 10.0, 20.0, 20.0), Color::BLUE);
    let tiled = rasterize_with_tiles(&list, CANVAS_W, CANVAS_H, &mut cache);
    let stats = cache.stats();
    assert_eq!(stats.tiles, 9);
    assert_eq!(stats.rasterized, 1, "only the intersecting tile repaints");
    assert_eq!(stats.reused, 8);
    let reference = rasterize_display_list(&list, CANVAS_W, CANVAS_H);
    assert_eq!(reference.pixels, tiled.pixels);
}

#[test]
fn item_spanning_a_tile_boundary_invalidates_every_touched_tile() {
    let mut list = rich_list();
    let mut cache = TileCache::new(8 * 1024 * 1024);
    let _ = rasterize_with_tiles(&list, CANVAS_W, CANVAS_H, &mut cache);
    cache.reset_stats();

    // A rect crossing both the x = 256 and y = 256 boundaries touches 4 tiles.
    list.items.push(solid(
        Rect::new(250.0, 250.0, 12.0, 12.0),
        Color::new(1, 2, 3, 255),
    ));
    let _ = rasterize_with_tiles(&list, CANVAS_W, CANVAS_H, &mut cache);
    assert_eq!(cache.stats().rasterized, 4);
}

#[test]
fn tile_cache_evicts_least_recently_used_under_byte_budget() {
    let mut list = DisplayList::new();
    for (x, y) in [(0.0, 0.0), (256.0, 0.0), (0.0, 256.0), (256.0, 256.0)] {
        list.push(solid(
            Rect::new(x + 8.0, y + 8.0, 32.0, 32.0),
            Color::new((x / 8.0) as u8, (y / 8.0) as u8, 40, 255),
        ));
    }
    let tile_bytes = (TILE_WIDTH as usize) * (TILE_HEIGHT as usize) * 4;
    let mut cache = TileCache::new(tile_bytes);
    assert_eq!(cache.byte_budget(), tile_bytes);

    // Paint only tile 0 so the LRU holds exactly it.
    let _ = rasterize_with_tiles(&list, TILE_WIDTH, TILE_HEIGHT, &mut cache);
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.stats().evicted, 0);
    cache.reset_stats();

    // The full 2x2 frame hits tile 0 first, then misses and evicts.
    let _ = rasterize_with_tiles(&list, TILE_WIDTH * 2, TILE_HEIGHT * 2, &mut cache);
    let stats = cache.stats();
    assert_eq!(stats.tiles, 4);
    assert_eq!(stats.reused, 1, "the LRU-most-recent tile is reused");
    assert_eq!(stats.rasterized, 3);
    assert_eq!(stats.evicted, 3);
    assert_eq!(cache.len(), 1);
}

#[test]
fn tile_cache_below_one_tile_budget_stores_nothing() {
    let list = rich_list();
    let mut cache = TileCache::new(1);
    let reference = rasterize_display_list(&list, CANVAS_W, CANVAS_H);
    let tiled = rasterize_with_tiles(&list, CANVAS_W, CANVAS_H, &mut cache);
    assert_eq!(reference.pixels, tiled.pixels);
    assert_eq!(cache.len(), 0);
    assert_eq!(cache.bytes(), 0);
    let stats = cache.stats();
    assert_eq!(stats.rasterized, 9);
    assert_eq!(stats.reused, 0);
    assert_eq!(stats.evicted, 0);
}

#[test]
fn spatial_and_clip_node_payload_changes_invalidate_the_tile() {
    let mut list = DisplayList::new();
    let spatial = list
        .try_intern_spatial(SpatialNode::scroll(0.0, 0.0))
        .expect("spatial");
    let clip = list
        .try_intern_clip(ClipNode::rect(Rect::new(0.0, 0.0, 64.0, 64.0)))
        .expect("clip");
    list.push(DisplayItem::PushSpatial { id: spatial });
    list.push(DisplayItem::PushClipNode { id: clip });
    list.push(solid(Rect::new(4.0, 4.0, 32.0, 32.0), Color::RED));
    list.push(DisplayItem::PopClipNode);
    list.push(DisplayItem::PopSpatial);

    let mut cache = TileCache::new(8 * 1024 * 1024);
    let _ = rasterize_with_tiles(&list, 300, 300, &mut cache);
    cache.reset_stats();

    // Same ids, different node payload: the key must follow the resolved value.
    list.spatial_nodes[0] = SpatialNode::scroll(16.0, 0.0);
    let tiled = rasterize_with_tiles(&list, 300, 300, &mut cache);
    assert!(
        cache.stats().rasterized >= 1,
        "node change must damage tiles"
    );
    let reference = rasterize_display_list(&list, 300, 300);
    assert_eq!(reference.pixels, tiled.pixels);

    cache.reset_stats();
    list.clip_nodes[0] = ClipNode::rect(Rect::new(0.0, 0.0, 16.0, 16.0));
    let tiled = rasterize_with_tiles(&list, 300, 300, &mut cache);
    assert!(
        cache.stats().rasterized >= 1,
        "clip change must damage tiles"
    );
    let reference = rasterize_display_list(&list, 300, 300);
    assert_eq!(reference.pixels, tiled.pixels);
}

#[test]
fn image_payload_changes_invalidate_the_tile() {
    let red = RgbaImage::new(2, 2, vec![255; 16]).expect("rgba length");
    let blue = RgbaImage::new(2, 2, vec![7; 16]).expect("rgba length");
    let mut list = DisplayList::new();
    list.push(DisplayItem::Image {
        rect: Rect::new(8.0, 8.0, 40.0, 40.0),
        image: Arc::new(red),
    });
    let mut cache = TileCache::new(8 * 1024 * 1024);
    let _ = rasterize_with_tiles(&list, 300, 300, &mut cache);
    cache.reset_stats();

    // Same dimensions, different pixels: a size-only hash would wrongly reuse.
    list.items[0] = DisplayItem::Image {
        rect: Rect::new(8.0, 8.0, 40.0, 40.0),
        image: Arc::new(blue),
    };
    let tiled = rasterize_with_tiles(&list, 300, 300, &mut cache);
    assert_eq!(cache.stats().rasterized, 1);
    let reference = rasterize_display_list(&list, 300, 300);
    assert_eq!(reference.pixels, tiled.pixels);
}

#[test]
fn oversized_bleed_falls_back_to_the_reference_path() {
    let mut list = DisplayList::new();
    list.push(solid(Rect::new(0.0, 0.0, 64.0, 64.0), Color::RED));
    list.push(DisplayItem::BackdropFilter {
        rect: Rect::new(8.0, 8.0, 48.0, 48.0),
        filters: vec![FilterFunction::DropShadow {
            offset_x: 10_000.0,
            offset_y: 0.0,
            blur: 1.0,
            color: Color::BLACK,
        }],
    });
    let mut cache = TileCache::new(8 * 1024 * 1024);
    let reference = rasterize_display_list(&list, 300, 300);
    let tiled = rasterize_with_tiles(&list, 300, 300, &mut cache);
    assert_eq!(reference.pixels, tiled.pixels);
    let stats = cache.stats();
    assert_eq!(stats.fallbacks, 1);
    assert_eq!(stats.tiles, 0);
    assert_eq!(cache.len(), 0);
}

#[test]
fn items_spanning_tile_boundaries_have_no_seams() {
    let mut list = DisplayList::new();
    list.push(solid(Rect::new(0.0, 0.0, 513.0, 300.0), Color::WHITE));
    // Fractional edges and a width that crosses x = 256 by a lot.
    list.push(solid(
        Rect::new(TILE_WIDTH as f32 - 7.5, 20.0, 40.25, 200.0),
        Color::new(20, 40, 200, 255),
    ));
    list.push(text(
        "crossing boundary glyphs",
        Rect::new(TILE_WIDTH as f32 - 40.0, 240.0, 140.0, 18.0),
    ));
    let tiled = assert_tiles_match_reference(&list, 513, 300);
    for x in [TILE_WIDTH - 1, TILE_WIDTH] {
        assert_ne!(
            tiled.pixel(x, 50),
            Color::WHITE,
            "seam at column {x}: the spanning rect must paint on both sides"
        );
    }
}

#[test]
fn damage_follows_the_scrolled_position_of_an_item() {
    let mut list = DisplayList::new();
    let spatial = list
        .try_intern_spatial(SpatialNode::scroll(300.0, 0.0))
        .expect("spatial");
    list.push(DisplayItem::PushSpatial { id: spatial });
    list.push(solid(Rect::new(8.0, 8.0, 32.0, 32.0), Color::RED));
    list.push(DisplayItem::PopSpatial);

    let mut cache = TileCache::new(8 * 1024 * 1024);
    let _ = rasterize_with_tiles(&list, 600, 300, &mut cache);
    cache.reset_stats();

    // The item paints at x = 308 (tile 1) after the scroll; changing it must
    // only repaint that tile, not the tile where its raw rect lives.
    list.items[1] = solid(Rect::new(8.0, 8.0, 32.0, 32.0), Color::BLUE);
    let tiled = rasterize_with_tiles(&list, 600, 300, &mut cache);
    assert_eq!(cache.stats().rasterized, 1);
    let reference = rasterize_display_list(&list, 600, 300);
    assert_eq!(reference.pixels, tiled.pixels);
}

#[test]
fn tile_keys_are_stable_across_equal_lists() {
    let first = rich_list();
    let second = rich_list();
    let grid = TileGrid::new(CANVAS_W, CANVAS_H);
    for tile in grid.iter() {
        assert_eq!(
            TileKey::of(&first, tile),
            TileKey::of(&second, tile),
            "equal lists must produce equal keys for {tile:?}"
        );
    }
    // A cache warmed by one list fully serves its equal twin.
    let mut cache = TileCache::new(8 * 1024 * 1024);
    let _ = rasterize_with_tiles(&first, CANVAS_W, CANVAS_H, &mut cache);
    cache.reset_stats();
    let _ = rasterize_with_tiles(&second, CANVAS_W, CANVAS_H, &mut cache);
    assert_eq!(cache.stats().rasterized, 0);
    assert_eq!(cache.stats().reused, 9);
}
