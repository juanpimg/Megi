//! Content-addressed tile keys and the bleed (context margin) analysis.
//!
//! A tile's key is a 128-bit stable hash of everything that can change its
//! pixels: the tile geometry, every draw item whose effective (transformed)
//! bounds can reach it, every spatial/clip state change, and the resolved
//! payload of the node tables. Item order is preserved so overlapping paint
//! order is part of the key.

use megi_display::{DisplayItem, DisplayList, FilterFunction, MAX_SHADOW_BLUR, Rect, SpatialNode};

use crate::rasterizer::{compose_transform, shadow_padding};

use super::MAX_TILE_BLEED;
use super::Tile;
use super::grid::rect_overlaps;
use super::hash::{PayloadMemo, StableHasher, hash_item};

/// Content key of one tile: a 128-bit stable hash.
///
/// Two tiles with equal keys are assumed to have identical pixels; the cache
/// additionally checks the stored tile dimensions so a collision can never
/// splice a different-sized tile. Payloads are hashed by content, never by
/// address, so an equal list rebuilt from scratch produces equal keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    high: u64,
    low: u64,
}

impl TileKey {
    /// Computes the key of `tile` for `list`.
    ///
    /// Uses the list's required bleed (see [`tile_bleed`]) so the key covers
    /// every item that may influence the tile; when the list needs more
    /// context than [`MAX_TILE_BLEED`] the maximum is used (rasterization falls
    /// back to the reference path in that case, so keys are diagnostics only).
    pub fn of(list: &DisplayList, tile: Tile) -> Self {
        let bleed = tile_bleed(list).unwrap_or(MAX_TILE_BLEED);
        TileKeyBuilder::new(list, bleed).key(tile)
    }
}

/// Reusable key builder: one instance per frame keeps the payload memo warm
/// across all tiles.
pub(crate) struct TileKeyBuilder<'a> {
    list: &'a DisplayList,
    bleed: u32,
    memo: PayloadMemo,
}

impl<'a> TileKeyBuilder<'a> {
    /// Builds keys for `list` using `bleed` pixels of context margin.
    pub(crate) fn new(list: &'a DisplayList, bleed: u32) -> Self {
        Self {
            list,
            bleed,
            memo: PayloadMemo::default(),
        }
    }

    /// Key of one tile.
    pub(crate) fn key(&mut self, tile: Tile) -> TileKey {
        let expanded = tile.expanded_rect(self.bleed);
        let mut hasher = StableHasher::new();
        hasher.write_u32(tile.x);
        hasher.write_u32(tile.y);
        hasher.write_u32(tile.width);
        hasher.write_u32(tile.height);

        // Mirror the paint loop's coordinate state so an item is attributed to
        // the tile it actually paints into (a scroll offset may move it far
        // from its untransformed rectangle).
        let mut transform: Vec<[f32; 6]> = Vec::new();
        let mut group_depth = 0usize;
        let mut saved_depths: Vec<usize> = Vec::new();
        for item in &self.list.items {
            match item {
                DisplayItem::PushTransform { matrix } => {
                    hash_item(&mut hasher, item, self.list, &mut self.memo);
                    let composed = compose_transform(&current(&transform), matrix);
                    transform.push(composed);
                    continue;
                }
                DisplayItem::PopTransform => {
                    hash_item(&mut hasher, item, self.list, &mut self.memo);
                    transform.pop();
                    continue;
                }
                DisplayItem::PushSpatial { id } => {
                    hash_item(&mut hasher, item, self.list, &mut self.memo);
                    let matrix = self
                        .list
                        .spatial_node(*id)
                        .map(SpatialNode::matrix)
                        .unwrap_or(SpatialNode::IDENTITY);
                    let composed = compose_transform(&current(&transform), &matrix);
                    transform.push(composed);
                    continue;
                }
                DisplayItem::PopSpatial => {
                    hash_item(&mut hasher, item, self.list, &mut self.memo);
                    transform.pop();
                    continue;
                }
                // Flat offscreen groups paint their contents into a fresh buffer:
                // include everything inside conservatively and restore the outer
                // transform state at the matching pop.
                DisplayItem::PushRoundedGroup { .. }
                | DisplayItem::PushTextMaskGroup { .. }
                | DisplayItem::PushMaskGroup { .. } => {
                    hash_item(&mut hasher, item, self.list, &mut self.memo);
                    group_depth += 1;
                    saved_depths.push(transform.len());
                    continue;
                }
                DisplayItem::PopRoundedGroup
                | DisplayItem::PopTextMaskGroup
                | DisplayItem::PopMaskGroup => {
                    hash_item(&mut hasher, item, self.list, &mut self.memo);
                    group_depth = group_depth.saturating_sub(1);
                    if let Some(depth) = saved_depths.pop() {
                        transform.truncate(depth);
                    }
                    continue;
                }
                // Clip state changes never move geometry, but they always
                // change the interpretation of later items.
                DisplayItem::PushClip { .. }
                | DisplayItem::PopClip
                | DisplayItem::PushClipNode { .. }
                | DisplayItem::PopClipNode => {
                    hash_item(&mut hasher, item, self.list, &mut self.memo);
                    continue;
                }
                _ => {}
            }

            let include = if group_depth > 0 {
                true
            } else if let Some(bounds) = item.bounds() {
                // Group rects are consumed untransformed by the paint loop (the
                // buffer origin uses the raw rect); everything else paints
                // through the current transform.
                let reachable = match item {
                    DisplayItem::EffectGroup { rect, .. }
                    | DisplayItem::OpacityGroup { rect, .. } => *rect,
                    _ => transformed_rect(bounds, &current(&transform)),
                };
                rect_overlaps(reachable, expanded)
            } else {
                true
            };
            if include {
                hash_item(&mut hasher, item, self.list, &mut self.memo);
            }
        }
        let (high, low) = hasher.finish();
        TileKey { high, low }
    }
}

/// Current composed transform (identity when the stack is empty).
fn current(stack: &[[f32; 6]]) -> [f32; 6] {
    stack.last().copied().unwrap_or(SpatialNode::IDENTITY)
}

/// Axis-aligned bounds of `rect` after `matrix` (same corner formula as the
/// rasterizer's `Pixmap::transform_rect`).
fn transformed_rect(rect: Rect, matrix: &[f32; 6]) -> Rect {
    let [a, b, c, d, e, f] = *matrix;
    if [a, b, c, d, e, f] == SpatialNode::IDENTITY {
        return rect;
    }
    let corners = [
        (a * rect.x + c * rect.y + e, b * rect.x + d * rect.y + f),
        (
            a * (rect.x + rect.width) + c * rect.y + e,
            b * (rect.x + rect.width) + d * rect.y + f,
        ),
        (
            a * rect.x + c * (rect.y + rect.height) + e,
            b * rect.x + d * (rect.y + rect.height) + f,
        ),
        (
            a * (rect.x + rect.width) + c * (rect.y + rect.height) + e,
            b * (rect.x + rect.width) + d * (rect.y + rect.height) + f,
        ),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (x, y) in corners {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

/// Context margin a tile needs for its interior to be exact.
///
/// The margin covers, over the whole list:
/// - text ink overhang beyond the fragment rectangle (2 em per text item),
/// - `box-shadow`/`text-shadow` blur tails (the mask pad),
/// - blur/drop-shadow reach inside effect groups and backdrop filters, whose
///   offscreen buffers are clamped to the tile canvas.
///
/// Returns `None` when a required margin exceeds [`MAX_TILE_BLEED`]: the tile
/// path then falls back to the reference rasterizer rather than paint an
/// inexact frame.
pub(crate) fn tile_bleed(list: &DisplayList) -> Option<u32> {
    let mut bleed: u32 = 1; // antialiasing/rounding safety on tile edges
    let mut overflow = false;
    bleed_items(&list.items, &mut bleed, &mut overflow);
    (!overflow && bleed <= MAX_TILE_BLEED).then_some(bleed)
}

/// Recursively accumulates one item's required bleed.
fn bleed_items(items: &[DisplayItem], bleed: &mut u32, overflow: &mut bool) {
    for item in items {
        match item {
            DisplayItem::Text { font_size, .. }
            | DisplayItem::RotatedText { font_size, .. }
            | DisplayItem::RotatedText180 { font_size, .. } => {
                bump(bleed, text_bleed(*font_size), overflow);
            }
            DisplayItem::TextShadow {
                font_size, blur, ..
            } => {
                bump(bleed, text_bleed(*font_size), overflow);
                bump(
                    bleed,
                    shadow_padding(blur.clamp(0.0, MAX_SHADOW_BLUR)) as u32,
                    overflow,
                );
            }
            DisplayItem::BoxShadow { shadow, .. } => {
                bump(
                    bleed,
                    shadow_padding(shadow.blur.clamp(0.0, MAX_SHADOW_BLUR)) as u32,
                    overflow,
                );
            }
            DisplayItem::BackdropFilter { filters, .. } => {
                for filter in filters {
                    bump(bleed, filter_bleed(filter), overflow);
                }
            }
            DisplayItem::EffectGroup { filters, items, .. } => {
                for filter in filters {
                    bump(bleed, filter_bleed(filter), overflow);
                }
                bleed_items(items, bleed, overflow);
            }
            DisplayItem::OpacityGroup { items, .. } => bleed_items(items, bleed, overflow),
            DisplayItem::PushTextMaskGroup { runs, .. } => {
                for run in runs.iter() {
                    bump(bleed, text_bleed(run.font_size), overflow);
                }
            }
            _ => {}
        }
    }
}

/// Saturating max-accumulate; flags values that would exceed any cap.
fn bump(bleed: &mut u32, value: u32, overflow: &mut bool) {
    let next = bleed.saturating_add(value);
    if next == u32::MAX {
        *overflow = true;
    }
    *bleed = next;
}

/// Glyph ink can leave the fragment rectangle by up to about one em
/// (italic overhang, ascenders/descenders outside a tight line box); two em is
/// the conservative bound used here.
fn text_bleed(font_size: f32) -> u32 {
    if !font_size.is_finite() || font_size < 0.0 {
        return u32::MAX;
    }
    (font_size * 2.0).ceil() as u32
}

/// Blur support of the deterministic three-pass box blur used by the
/// rasterizer: radius `round(blur/2)` capped at 64, three passes, plus one
/// pixel of slack.
fn blur_support(blur: f32) -> u32 {
    if !blur.is_finite() {
        return u32::MAX;
    }
    let radius = ((blur.max(0.0) * 0.5).round() as i64).min(64) as u32;
    3 * radius + 1
}

/// Reach of one filter inside an offscreen buffer.
fn filter_bleed(filter: &FilterFunction) -> u32 {
    match filter {
        FilterFunction::Blur(blur) => blur_support(*blur),
        FilterFunction::DropShadow {
            offset_x,
            offset_y,
            blur,
            ..
        } => {
            let offset = offset_x.abs().max(offset_y.abs());
            if !offset.is_finite() {
                return u32::MAX;
            }
            blur_support(*blur)
                .saturating_add(offset.ceil() as u32)
                .saturating_add(1)
        }
        _ => 0,
    }
}
