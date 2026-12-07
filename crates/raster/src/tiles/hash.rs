//! Stable content hashing for tile keys.
//!
//! `TileKey`s decide whether a cached tile may be reused, so a hash collision
//! would show stale pixels. The hasher therefore carries two independent
//! 64-bit lanes (128 bits per key), and every field is written with an explicit
//! tag and length so distinct item sequences cannot serialize to the same
//! byte stream. Large payloads (images, gradients, mask runs) are hashed once
//! per frame through [`PayloadMemo`], keyed by their `Arc` address while the
//! display list keeps the allocation alive.

use std::collections::HashMap;
use std::fmt::Debug;
use std::sync::Arc;

use megi_display::{
    ClipNode, DisplayItem, DisplayList, FilterFunction, Gradient, Rect, RgbaImage, SpatialNode,
    TextMaskRun,
};

/// FNV-1a offset basis for lane A.
const LANE_A_SEED: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// Seed for lane B (none of FNV's constants: a different mixing function).
const LANE_B_SEED: u64 = 0x6a09_e667_f3bc_c909;
/// Multiplier of lane B.
const LANE_B_PRIME: u64 = 0x9e37_79b9_7f4a_7c15;

/// A deterministic two-lane hasher (128-bit digest).
///
/// Not `std::hash::Hasher`: `DefaultHasher` is explicitly allowed to change
/// between releases, while a tile key must stay stable for the lifetime of the
/// cache and reproducible across equal lists built independently.
#[derive(Clone, Copy)]
pub(crate) struct StableHasher {
    a: u64,
    b: u64,
}

impl StableHasher {
    /// Fresh hasher with fixed seeds.
    pub(crate) fn new() -> Self {
        Self {
            a: LANE_A_SEED,
            b: LANE_B_SEED,
        }
    }

    /// Feeds raw bytes into both lanes.
    pub(crate) fn write_bytes(&mut self, bytes: &[u8]) {
        let mut a = self.a;
        let mut b = self.b;
        for &byte in bytes {
            a = (a ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
            b = (b.rotate_left(11) ^ u64::from(byte)).wrapping_mul(LANE_B_PRIME);
        }
        self.a = a;
        self.b = b;
    }

    /// Feeds one byte.
    pub(crate) fn write_u8(&mut self, value: u8) {
        self.write_bytes(&[value]);
    }

    /// Feeds a boolean as one byte.
    pub(crate) fn write_bool(&mut self, value: bool) {
        self.write_u8(u8::from(value));
    }

    /// Feeds a little-endian `u16`.
    pub(crate) fn write_u16(&mut self, value: u16) {
        self.write_bytes(&value.to_le_bytes());
    }

    /// Feeds a little-endian `u32`.
    pub(crate) fn write_u32(&mut self, value: u32) {
        self.write_bytes(&value.to_le_bytes());
    }

    /// Feeds a little-endian `u64`.
    pub(crate) fn write_u64(&mut self, value: u64) {
        self.write_bytes(&value.to_le_bytes());
    }

    /// Feeds an `f32` by its exact bit pattern (never by its decimal form).
    pub(crate) fn write_f32(&mut self, value: f32) {
        self.write_u32(value.to_bits());
    }

    /// Feeds a string with an explicit length prefix.
    pub(crate) fn write_str(&mut self, value: &str) {
        self.write_u64(value.len() as u64);
        self.write_bytes(value.as_bytes());
    }

    /// Feeds a rectangle: four exact `f32` bit patterns.
    pub(crate) fn write_rect(&mut self, rect: Rect) {
        self.write_f32(rect.x);
        self.write_f32(rect.y);
        self.write_f32(rect.width);
        self.write_f32(rect.height);
    }

    /// Feeds a value through its `Debug` representation.
    ///
    /// Used for the small CSS value enums (`BorderStyle`, `Gradient`,
    /// `FilterFunction`, radii, ...): `Debug` for these types is derived over
    /// every field, prints floats exactly (round-trip), and never contains an
    /// address - unlike `Hash`, which the CSS types do not implement.
    pub(crate) fn write_debug<T: Debug + ?Sized>(&mut self, value: &T) {
        let text = format!("{value:?}");
        self.write_str(&text);
    }

    /// Final 128-bit digest: two independently mixed 64-bit lanes.
    pub(crate) fn finish(self) -> (u64, u64) {
        (mix64(self.a), mix64(self.b))
    }
}

/// SplitMix64 finalizer: avalanches every input bit across the word.
const fn mix64(mut value: u64) -> u64 {
    value ^= value >> 30;
    value = value.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value ^= value >> 27;
    value = value.wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

/// Per-frame memo of payload hashes keyed by `Arc` address.
///
/// Valid only while the display list owns the payloads (the address cannot be
/// reused), which is exactly one `rasterize_with_tiles` call.
#[derive(Default)]
pub(crate) struct PayloadMemo {
    payloads: HashMap<usize, (u64, u64)>,
}

impl PayloadMemo {
    /// Returns the content digest of the payload at `address`, computing it
    /// once with `compute` and reusing it for every tile afterwards.
    fn content(&mut self, address: usize, compute: impl FnOnce(&mut StableHasher)) -> (u64, u64) {
        if let Some(&digest) = self.payloads.get(&address) {
            return digest;
        }
        let mut hasher = StableHasher::new();
        compute(&mut hasher);
        let digest = hasher.finish();
        self.payloads.insert(address, digest);
        digest
    }
}

// Distinct tags for the variants whose payload cannot go through `Debug`
// (Arc-owned data) or whose semantic content is richer than the raw fields
// (node references). Every other variant writes `TAG_OTHER` followed by its
// derived `Debug`, which starts with the variant name and is therefore unique.
const TAG_IMAGE: u8 = 1;
const TAG_MASK_GROUP: u8 = 2;
const TAG_TEXT_MASK_GROUP: u8 = 3;
const TAG_GRADIENT: u8 = 4;
const TAG_EFFECT_GROUP: u8 = 5;
const TAG_OPACITY_GROUP: u8 = 6;
const TAG_PUSH_SPATIAL: u8 = 7;
const TAG_PUSH_CLIP_NODE: u8 = 8;
const TAG_OTHER: u8 = 0;

/// Hashes one display item into `hasher`.
///
/// `list` resolves spatial/clip node references to their payload: node ids are
/// table indices, so hashing the id alone would miss an in-place scroll or
/// clip update (the key must follow the *resolved* value, not the index).
pub(crate) fn hash_item(
    hasher: &mut StableHasher,
    item: &DisplayItem,
    list: &DisplayList,
    memo: &mut PayloadMemo,
) {
    match item {
        DisplayItem::Image { rect, image } => {
            hasher.write_u8(TAG_IMAGE);
            hasher.write_rect(*rect);
            hash_image(hasher, image, memo);
        }
        DisplayItem::PushMaskGroup { rect, mask } => {
            hasher.write_u8(TAG_MASK_GROUP);
            hasher.write_rect(*rect);
            hash_image(hasher, mask, memo);
        }
        DisplayItem::PushTextMaskGroup { rect, runs } => {
            hasher.write_u8(TAG_TEXT_MASK_GROUP);
            hasher.write_rect(*rect);
            hash_text_mask_runs(hasher, runs, memo);
        }
        DisplayItem::Gradient { rect, gradient } => {
            hasher.write_u8(TAG_GRADIENT);
            hasher.write_rect(*rect);
            hash_gradient(hasher, gradient, memo);
        }
        DisplayItem::EffectGroup {
            rect,
            filters,
            blend,
            items,
        } => {
            hasher.write_u8(TAG_EFFECT_GROUP);
            hasher.write_rect(*rect);
            hash_filters(hasher, filters);
            hasher.write_debug(blend);
            hash_items(hasher, items, list, memo);
        }
        DisplayItem::OpacityGroup {
            rect,
            opacity,
            items,
        } => {
            hasher.write_u8(TAG_OPACITY_GROUP);
            hasher.write_rect(*rect);
            hasher.write_f32(*opacity);
            hash_items(hasher, items, list, memo);
        }
        DisplayItem::PushSpatial { id } => {
            hasher.write_u8(TAG_PUSH_SPATIAL);
            hash_spatial_node(hasher, list.spatial_node(*id));
        }
        DisplayItem::PushClipNode { id } => {
            hasher.write_u8(TAG_PUSH_CLIP_NODE);
            hash_clip_node(hasher, list.clip_node(*id));
        }
        other => {
            hasher.write_u8(TAG_OTHER);
            hasher.write_debug(other);
        }
    }
}

/// Hashes an embedded item sequence (group contents).
fn hash_items(
    hasher: &mut StableHasher,
    items: &[DisplayItem],
    list: &DisplayList,
    memo: &mut PayloadMemo,
) {
    hasher.write_u64(items.len() as u64);
    for item in items {
        hash_item(hasher, item, list, memo);
    }
}

/// Hashes a filter chain field by field through `Debug`.
fn hash_filters(hasher: &mut StableHasher, filters: &[FilterFunction]) {
    hasher.write_u64(filters.len() as u64);
    for filter in filters {
        hasher.write_debug(filter);
    }
}

/// Hashes one resolved spatial node (or the missing-reference marker).
fn hash_spatial_node(hasher: &mut StableHasher, node: Option<&SpatialNode>) {
    match node {
        Some(node) => {
            hasher.write_u8(1);
            for value in node.transform {
                hasher.write_f32(value);
            }
            hasher.write_f32(node.scroll_offset.0);
            hasher.write_f32(node.scroll_offset.1);
            hasher.write_debug(&node.kind);
        }
        None => hasher.write_u8(0),
    }
}

/// Hashes one resolved clip node (or the missing-reference marker).
fn hash_clip_node(hasher: &mut StableHasher, node: Option<&ClipNode>) {
    match node {
        Some(node) => {
            hasher.write_u8(1);
            hasher.write_rect(node.rect);
            hasher.write_debug(&node.radii);
        }
        None => hasher.write_u8(0),
    }
}

/// Hashes a decoded image by dimensions and every pixel byte.
fn hash_image(hasher: &mut StableHasher, image: &Arc<RgbaImage>, memo: &mut PayloadMemo) {
    let digest = memo.content(Arc::as_ptr(image) as usize, |sub| {
        sub.write_u32(image.width);
        sub.write_u32(image.height);
        sub.write_bytes(&image.data);
    });
    hasher.write_u64(digest.0);
    hasher.write_u64(digest.1);
}

/// Hashes a gradient through its full derived `Debug` (geometry, stops, hints
/// and interpolation space).
fn hash_gradient(hasher: &mut StableHasher, gradient: &Arc<Gradient>, memo: &mut PayloadMemo) {
    let digest = memo.content(Arc::as_ptr(gradient) as usize, |sub| {
        sub.write_debug(gradient.as_ref());
    });
    hasher.write_u64(digest.0);
    hasher.write_u64(digest.1);
}

/// Hashes the shaped text runs of a `background-clip: text` mask.
fn hash_text_mask_runs(
    hasher: &mut StableHasher,
    runs: &Arc<Vec<TextMaskRun>>,
    memo: &mut PayloadMemo,
) {
    let digest = memo.content(Arc::as_ptr(runs) as usize, |sub| {
        sub.write_u64(runs.len() as u64);
        for run in runs.iter() {
            sub.write_str(&run.text);
            sub.write_rect(run.rect);
            sub.write_f32(run.font_size);
            sub.write_str(&run.font_family);
            sub.write_u16(run.font_weight);
            sub.write_bool(run.font_italic);
            sub.write_f32(run.advance);
            sub.write_f32(run.baseline);
        }
    });
    hasher.write_u64(digest.0);
    hasher.write_u64(digest.1);
}
