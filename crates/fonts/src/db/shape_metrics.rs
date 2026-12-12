//! Per-face glyph-metric memoization helpers (split from `shape` for the
//! per-file size cap): parse a face at most once per (font, char) key.

use std::collections::HashMap;
use std::sync::Arc;

use super::{Font, FontDatabase, FontStyle};

/// `(font bytes pointer, face index, char)` → `(glyph id, advance units)`.
///
/// `None` records that the face has no glyph for the character, so later
/// measurements skip it without parsing the face again.
pub(crate) type GlyphMetricCache = HashMap<(usize, u32, char), Option<(u16, u16)>>;

/// Returns the last fallback chain when the family list, weight and style match.
///
/// The comparison is allocation-free; the general fallback cache key lowercases
/// and allocates every family name, which dominated unique-word measurement.
impl FontDatabase {
    pub(super) fn last_chain_match(
        &self,
        families: &[&str],
        weight: u16,
        style: FontStyle,
    ) -> Option<Arc<Vec<Font>>> {
        let last = self
            .last_chain
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = last.as_ref()?;
        if entry.weight != weight || entry.style != style || entry.families.len() != families.len()
        {
            return None;
        }
        entry
            .families
            .iter()
            .zip(families)
            .all(|(stored, incoming)| stored.eq_ignore_ascii_case(incoming))
            .then(|| Arc::clone(&entry.chain))
    }
}
/// Returns the cached `(glyph id, advance units)` for `ch` in `font`, parsing the
/// face only on the first lookup.
pub(super) fn cached_glyph_metric(
    cache: &mut GlyphMetricCache,
    font: &Font,
    ch: char,
) -> Option<(u16, u16)> {
    let key = font.glyph_cache_key(ch);
    if let Some(entry) = cache.get(&key) {
        return *entry;
    }
    let entry = font.ttf_face().ok().and_then(|face| {
        let gid = face.glyph_index(ch)?;
        Some((gid.0, face.glyph_hor_advance(gid).unwrap_or(0)))
    });
    cache.insert(key, entry);
    entry
}

/// Advance and em size of the face's `.notdef` glyph.
///
/// Characters that no face covers advance by the primary face's `.notdef` box
/// (the old measurement path summed glyph id 0 for them), so this must stay
/// available without re-parsing the face on every word.
pub(super) fn cached_notdef_metric(cache: &mut GlyphMetricCache, font: &Font) -> (u16, u16) {
    // `\0` is a control character, so it never reaches the per-character lookup
    // and cannot collide with a real text glyph key.
    let key = font.glyph_cache_key('\0');
    if let Some(entry) = cache.get(&key) {
        return (entry.map_or(0, |(_, advance)| advance), font.units_per_em);
    }
    let advance = font
        .ttf_face()
        .ok()
        .and_then(|face| face.glyph_hor_advance(ttf_parser::GlyphId(0)))
        .unwrap_or(0);
    cache.insert(key, Some((0, advance)));
    (advance, font.units_per_em)
}
