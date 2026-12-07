//! Byte-budgeted LRU cache of rasterized tiles.
//!
//! Entries are keyed by [`TileKey`] and hold the tile's interior pixels (the
//! bleed border is painted but never stored: it belongs to neighbouring
//! tiles). Eviction is strict LRU on a monotonic use counter, so an unchanged
//! tile survives a frame that touches the rest of the cache.

use std::collections::HashMap;

use megi_display::Color;

use crate::rasterizer::Pixmap;

use super::{Tile, TileKey};

/// Default byte budget of a [`TileCache`]: 32 MiB.
///
/// One full 256x256 RGBA tile is 256 KiB, so the default keeps 128 tiles - a
/// 2048x4096 device-pixel frame - while leaving room for other frame buffers.
pub const DEFAULT_TILE_CACHE_BYTES: usize = 32 * 1024 * 1024;

/// Counters describing the work done through a [`TileCache`].
///
/// Pure telemetry: the same inputs always produce the same pixels regardless
/// of the counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileStats {
    /// Tiles requested from the cache.
    pub tiles: u64,
    /// Tiles served from the cache without rasterizing.
    pub reused: u64,
    /// Tiles that missed and were rasterized.
    pub rasterized: u64,
    /// Cached tiles dropped to stay within the byte budget.
    pub evicted: u64,
    /// Frames that used the reference path because the tile path could not
    /// guarantee exact output (oversized canvas or required bleed).
    pub fallbacks: u64,
}

/// One cached tile interior.
#[derive(Clone, Debug)]
struct CacheEntry {
    width: u32,
    height: u32,
    pixels: Vec<Color>,
    last_used: u64,
}

impl CacheEntry {
    /// Bytes held by this entry (straight RGBA8).
    fn bytes(&self) -> usize {
        self.pixels
            .len()
            .saturating_mul(std::mem::size_of::<Color>())
    }
}

/// Byte-budgeted LRU cache of rasterized tile interiors.
#[derive(Debug)]
pub struct TileCache {
    budget: usize,
    bytes: usize,
    tick: u64,
    entries: HashMap<TileKey, CacheEntry>,
    stats: TileStats,
}

impl Default for TileCache {
    fn default() -> Self {
        Self::new(DEFAULT_TILE_CACHE_BYTES)
    }
}

impl TileCache {
    /// Creates an empty cache with a byte budget.
    ///
    /// The budget counts stored tile interiors only; a tile larger than the
    /// whole budget is rasterized but never stored.
    pub fn new(byte_budget: usize) -> Self {
        Self {
            budget: byte_budget,
            bytes: 0,
            tick: 0,
            entries: HashMap::new(),
            stats: TileStats::default(),
        }
    }

    /// Configured byte budget.
    pub fn byte_budget(&self) -> usize {
        self.budget
    }

    /// Number of cached tiles.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when nothing is cached.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Bytes currently held by cached tiles.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Counters accumulated since construction or the last [`Self::reset_stats`].
    pub fn stats(&self) -> TileStats {
        self.stats
    }

    /// Zeroes the counters (the cached tiles are kept).
    pub fn reset_stats(&mut self) {
        self.stats = TileStats::default();
    }

    /// Drops every cached tile and the counters.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
        self.stats = TileStats::default();
    }

    /// Records that a frame took the reference path.
    pub(crate) fn record_fallback(&mut self) {
        self.stats.fallbacks += 1;
    }

    /// Copies the cached interior of `tile` into `output` on a hit.
    ///
    /// A key match with mismatched dimensions is a hash collision: the entry
    /// is never reused (it is dropped and the caller rasterizes).
    pub(crate) fn copy_into(&mut self, key: TileKey, tile: Tile, output: &mut Pixmap) -> bool {
        self.stats.tiles += 1;
        self.tick += 1;
        let tick = self.tick;
        let Some(entry) = self.entries.get_mut(&key) else {
            return false;
        };
        if entry.width != tile.width || entry.height != tile.height {
            let entry = self.entries.remove(&key).expect("entry was just found");
            self.bytes = self.bytes.saturating_sub(entry.bytes());
            return false;
        }
        entry.last_used = tick;
        let row = tile.width as usize;
        for y in 0..tile.height {
            let src = y as usize * row;
            let dst = ((tile.y + y) * output.width + tile.x) as usize;
            output.pixels[dst..dst + row].copy_from_slice(&entry.pixels[src..src + row]);
        }
        self.stats.reused += 1;
        true
    }

    /// Stores the interior pixels of `tile`, evicting least-recently-used
    /// entries until the budget holds.
    pub(crate) fn store(&mut self, key: TileKey, tile: Tile, pixels: Vec<Color>) {
        self.stats.rasterized += 1;
        let bytes = pixels.len().saturating_mul(std::mem::size_of::<Color>());
        if bytes > self.budget {
            return;
        }
        self.tick += 1;
        let entry = CacheEntry {
            width: tile.width,
            height: tile.height,
            pixels,
            last_used: self.tick,
        };
        if let Some(previous) = self.entries.insert(key, entry) {
            self.bytes = self.bytes.saturating_sub(previous.bytes());
        }
        self.bytes += bytes;
        while self.bytes > self.budget {
            let Some(victim) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| *key)
            else {
                break;
            };
            let removed = self.entries.remove(&victim).expect("victim was just found");
            self.bytes = self.bytes.saturating_sub(removed.bytes());
            self.stats.evicted += 1;
        }
    }
}
