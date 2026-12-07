//! Tile grid geometry for damage-tracked rasterization.

use megi_display::Rect;

/// Width of one damage tile in device pixels.
///
/// Tiles bound the unit of cache reuse and invalidation: editing one display
/// item repaints only the tiles its (transformed) bounds may touch. 256 px
/// keeps a full tile's RGBA storage at 256 KiB, so a 32 MiB cache keeps 128
/// tiles (a 2048x4096 frame) while the per-tile paint stays cache-friendly.
pub const TILE_WIDTH: u32 = 256;

/// Height of one damage tile in device pixels.
pub const TILE_HEIGHT: u32 = 256;

/// One tile of the frame, clamped to the canvas edges.
///
/// `x`/`y` is the tile origin in device pixels and `width`/`height` its size:
/// full [`TILE_WIDTH`]x[`TILE_HEIGHT`] except in the last column/row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    /// Left edge in device pixels.
    pub x: u32,
    /// Top edge in device pixels.
    pub y: u32,
    /// Visible width in device pixels (>= 1).
    pub width: u32,
    /// Visible height in device pixels (>= 1).
    pub height: u32,
}

impl Tile {
    /// The tile as a device-space rectangle.
    pub fn rect(self) -> Rect {
        Rect::new(
            self.x as f32,
            self.y as f32,
            self.width as f32,
            self.height as f32,
        )
    }

    /// The tile grown by `bleed` pixels on every side.
    ///
    /// The grown rectangle is not clamped to the canvas: painting a tile uses
    /// it as the region where neighbouring content can still influence the
    /// tile's interior (antialiasing context, blur tails, backdrop filters).
    pub fn expanded_rect(self, bleed: u32) -> Rect {
        let bleed = bleed as f32;
        Rect::new(
            self.x as f32 - bleed,
            self.y as f32 - bleed,
            self.width as f32 + 2.0 * bleed,
            self.height as f32 + 2.0 * bleed,
        )
    }

    /// True when the tile overlaps `rect` (half-open edges, matching paint's
    /// culling comparisons). Non-finite rectangles are treated as overlapping:
    /// the conservative answer keeps them in the damage key.
    pub fn intersects(self, rect: Rect) -> bool {
        rect_overlaps(rect, self.rect())
    }
}

/// The regular grid covering a `width`x`height` canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileGrid {
    width: u32,
    height: u32,
    columns: u32,
    rows: u32,
}

impl TileGrid {
    /// Builds the grid for a canvas. Zero-sized canvases have no tiles.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            columns: width.div_ceil(TILE_WIDTH),
            rows: height.div_ceil(TILE_HEIGHT),
        }
    }

    /// Canvas width the grid covers.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Canvas height the grid covers.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Number of tile columns.
    pub const fn columns(&self) -> u32 {
        self.columns
    }

    /// Number of tile rows.
    pub const fn rows(&self) -> u32 {
        self.rows
    }

    /// Total number of tiles.
    pub fn len(&self) -> usize {
        (u64::from(self.columns) * u64::from(self.rows)) as usize
    }

    /// True when the canvas has no tiles (zero-sized).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The tile at row-major `index`, or `None` when out of range.
    pub fn tile(&self, index: usize) -> Option<Tile> {
        if index >= self.len() {
            return None;
        }
        let index = index as u32;
        let column = index % self.columns;
        let row = index / self.columns;
        Some(self.tile_at(column, row))
    }

    /// The tile at column `column`, row `row` (in range by construction).
    fn tile_at(&self, column: u32, row: u32) -> Tile {
        let x = column * TILE_WIDTH;
        let y = row * TILE_HEIGHT;
        Tile {
            x,
            y,
            width: TILE_WIDTH.min(self.width - x),
            height: TILE_HEIGHT.min(self.height - y),
        }
    }

    /// Row-major iterator over every tile.
    pub fn iter(&self) -> impl Iterator<Item = Tile> + '_ {
        (0..self.len()).filter_map(move |index| self.tile(index))
    }

    /// Iterator over the tiles overlapping `rect`.
    pub fn tiles_intersecting(&self, rect: Rect) -> impl Iterator<Item = Tile> + '_ {
        self.iter().filter(move |tile| tile.intersects(rect))
    }
}

/// True when `a` and `b` overlap with half-open edges.
///
/// Mirrors the rasterizer's culling test (`bounds.x >= clip.x + clip.width`
/// means "outside"); non-finite geometry counts as overlapping so callers that
/// use this for damage keys stay conservative.
pub(crate) fn rect_overlaps(a: Rect, b: Rect) -> bool {
    if !(a.x.is_finite()
        && a.y.is_finite()
        && a.width.is_finite()
        && a.height.is_finite()
        && b.x.is_finite()
        && b.y.is_finite()
        && b.width.is_finite()
        && b.height.is_finite())
    {
        return true;
    }
    a.x < b.x + b.width && a.x + a.width > b.x && a.y < b.y + b.height && a.y + a.height > b.y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_column_and_row_are_clamped() {
        let grid = TileGrid::new(300, 100);
        let tiles: Vec<Tile> = grid.iter().collect();
        assert_eq!(tiles.len(), 2);
        assert_eq!(tiles[0].width, TILE_WIDTH);
        assert_eq!(tiles[1].width, 300 - TILE_WIDTH);
        assert_eq!(tiles[0].height, 100);
    }

    #[test]
    fn zero_sized_canvas_has_no_tiles() {
        let grid = TileGrid::new(0, 10);
        assert!(grid.is_empty());
        assert_eq!(grid.iter().count(), 0);
    }

    #[test]
    fn intersecting_tiles_are_reported() {
        let grid = TileGrid::new(600, 600);
        let hits: Vec<Tile> = grid
            .tiles_intersecting(Rect::new(250.0, 250.0, 12.0, 12.0))
            .collect();
        assert_eq!(hits.len(), 4);
        let edge: Vec<Tile> = grid
            .tiles_intersecting(Rect::new(0.0, 0.0, 1.0, 1.0))
            .collect();
        assert_eq!(edge.len(), 1);
    }

    #[test]
    fn non_finite_rects_are_conservative() {
        assert!(rect_overlaps(
            Rect::new(f32::NAN, 0.0, 1.0, 1.0),
            Rect::new(0.0, 0.0, 1.0, 1.0)
        ));
    }
}
