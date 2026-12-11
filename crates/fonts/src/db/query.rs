//! Font-family resolution, query and per-glyph fallback logic.

use super::*;

/// A face plus the `unicode-range` of the `@font-face` rule that registered it.
type RangedFace = (fontdb::ID, Arc<[(u32, u32)]>);

/// Scored `@font-face` candidate before the winning rule is picked.
type ScoredRangedFace = (i32, fontdb::ID, Arc<[(u32, u32)]>);

/// Scored `@font-face` candidate that remembers its authored index (tie-break).
type IndexedScoredRangedFace = (i32, usize, fontdb::ID, Arc<[(u32, u32)]>);

fn fallback_cache_key(families: &[&str], weight: u16, style: FontStyle) -> FallbackChainKey {
    (
        families
            .iter()
            .map(|family| family.to_ascii_lowercase())
            .collect(),
        weight,
        style_cache_key(style),
    )
}

impl FontDatabase {
    /// Resolves a CSS family list that contains an unsatisfied generic against the
    /// shared system database, using only the **named** fallbacks from
    /// [`Self::expand_families`].
    ///
    /// `query_face` ranks `Family::Serif` (and the other coarse generic classes)
    /// above explicit names, and fontdb's class can match symbol fonts such as
    /// "Standard Symbols PS" on Linux. Dropping the generic leaves the documented
    /// family-name list (DejaVu Serif, Liberation Serif, …) in CSS order, which is
    /// what a browser's generic fallback must select (CSS Fonts 4 §5.2).
    pub(crate) fn system_generic_font(
        families: &[&str],
        weight: u16,
        style: FontStyle,
        stretch: Stretch,
    ) -> Option<Font> {
        let system = system_fallback_db();
        if system.is_empty() {
            return None;
        }
        let names: Vec<&str> = Self::expand_families(families)
            .into_iter()
            .filter_map(|family| match family {
                Family::Name(name) => Some(name),
                _ => None,
            })
            .collect();
        if names.is_empty() {
            return None;
        }
        let id = system.query_face(&names, weight, style, stretch)?;
        system.build_font(id).ok()
    }

    pub(crate) fn expand_families<'a>(families: &'a [&'a str]) -> Vec<Family<'a>> {
        let mut expanded: Vec<Family<'a>> = Vec::new();
        for family in families {
            // A quoted family name is always literal, never a generic keyword (#1239).
            let quoted = family.starts_with(QUOTED_FAMILY_PREFIX);
            let literal = unmark_family(family);
            let keyword = literal.to_ascii_lowercase();
            if !quoted && keyword == "sans-serif" {
                // CSS Fonts 4 §3.1 / fontconfig: `sans-serif` names the platform
                // default UI face (Noto Sans on Linux). fontdb's `Family::SansSerif`
                // alias can resolve to a different installed face (e.g. Nimbus Sans
                // Narrow) and outrank the named fallbacks, so try the platform
                // defaults first and keep the generic only as a last resort (#parity).
                for name in SANS_FALLBACKS {
                    expanded.push(Family::Name(name));
                }
                expanded.push(Family::SansSerif);
                continue;
            }
            let (generic, fallbacks): (Option<Family<'a>>, &[&'static str]) = if quoted {
                (None, &[] as &[&'static str])
            } else {
                match keyword.as_str() {
                    "sans-serif" => unreachable!("handled above"),
                    // CSS Fonts 4 §3.1: system-ui is the platform UI font. Do not
                    // use the `SansSerif` generic here: fontdb maps it to "Arial",
                    // which would outrank Noto Sans when MS fonts are installed.
                    // The literal name is still appended below as a last resort.
                    "system-ui" | "ui-sans-serif" => (None, SYSTEM_UI_FALLBACKS),
                    "serif" | "ui-serif" => (Some(Family::Serif), SERIF_FALLBACKS),
                    "monospace" | "ui-monospace" => (Some(Family::Monospace), MONO_FALLBACKS),
                    "cursive" => (Some(Family::Cursive), CURSIVE_FALLBACKS),
                    "fantasy" => (Some(Family::Fantasy), FANTASY_FALLBACKS),
                    "emoji" => (
                        Some(Family::SansSerif),
                        &["Noto Color Emoji", "Apple Color Emoji", "Segoe UI Emoji"] as &[&str],
                    ),
                    "math" => (
                        Some(Family::Serif),
                        &["STIX Two Math", "Cambria Math", "Latin Modern Math"] as &[&str],
                    ),
                    "fangsong" => (None, &["FangSong", "STFangsong"] as &[&str]),
                    _ => (None, &[] as &[&'static str]),
                }
            };
            if let Some(generic) = generic {
                expanded.push(generic);
            }
            for name in fallbacks {
                expanded.push(Family::Name(name));
            }
            if generic.is_none() || !GENERIC_FAMILIES.contains(&keyword.as_str()) {
                // Explicit family name (also keeps e.g. "emoji"/"math" as names).
                expanded.push(Family::Name(literal));
                // Blink accepts only fontconfig's metric-compatible MS-core
                // aliases for missing named families. A generic fontconfig
                // answer (e.g. Verdana -> Noto Sans) is rejected in favour of
                // the UA standard font appended by `ensure_chrome_default_fallback`.
                if !quoted && let Some(substitute) = chrome_substitute(&keyword) {
                    expanded.push(Family::Name(substitute));
                }
            }
        }
        expanded
    }

    /// Resolves an `@font-face` alias list to the best matching registered face.
    pub(crate) fn alias_face(
        &self,
        families: &[&str],
        weight: u16,
        style: FontStyle,
        stretch: Stretch,
    ) -> Option<fontdb::ID> {
        self.alias_face_with_ranges(families, weight, style, stretch)
            .map(|(id, _)| id)
    }

    /// Like [`Self::alias_face`], but also returns the `unicode-range` of the rule
    /// that registered the chosen face (CSS Fonts 4 §4.5), so callers can build a
    /// [`Font`] that only covers those codepoints.
    pub(crate) fn alias_face_with_ranges(
        &self,
        families: &[&str],
        weight: u16,
        style: FontStyle,
        stretch: Stretch,
    ) -> Option<RangedFace> {
        let wanted_style = DbStyle::from(style);
        for family in families {
            let family = unmark_family(family);
            let Some(entries) = self.aliases.get(&family.to_ascii_lowercase()) else {
                continue;
            };
            let mut best: Option<ScoredRangedFace> = None;
            for entry in entries {
                let Some(face) = self.db.face(entry.id) else {
                    continue;
                };
                let score = face_match_score(face, wanted_style, weight, stretch);
                if best
                    .as_ref()
                    .is_none_or(|(best_score, _, _)| score < *best_score)
                {
                    best = Some((score, entry.id, entry.unicode_ranges.clone()));
                }
            }
            if let Some((_, id, unicode_ranges)) = best {
                return Some((id, unicode_ranges));
            }
        }
        None
    }

    /// All faces of an `@font-face` alias, best match first. Ties prefer the rule
    /// defined last, which is the one CSS Fonts 4 §4.5.1 checks first when
    /// `unicode-range` values overlap.
    pub(crate) fn alias_faces(
        &self,
        family: &str,
        weight: u16,
        style: FontStyle,
        stretch: Stretch,
    ) -> Vec<RangedFace> {
        let family = unmark_family(family).to_ascii_lowercase();
        let Some(entries) = self.aliases.get(&family) else {
            return Vec::new();
        };
        let wanted_style = DbStyle::from(style);
        let mut scored: Vec<IndexedScoredRangedFace> = entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let face = self.db.face(entry.id)?;
                Some((
                    face_match_score(face, wanted_style, weight, stretch),
                    index,
                    entry.id,
                    entry.unicode_ranges.clone(),
                ))
            })
            .collect();
        scored.sort_by_key(|(score, index, _, _)| (*score, std::cmp::Reverse(*index)));
        scored
            .into_iter()
            .map(|(_, _, id, unicode_ranges)| (id, unicode_ranges))
            .collect()
    }

    /// `unicode-range` of the first alias rule registering `id`; empty when the
    /// face was not registered through `@font-face` or had no explicit range.
    pub(crate) fn unicode_ranges_for_face(&self, id: fontdb::ID) -> Arc<[(u32, u32)]> {
        self.aliases
            .values()
            .flatten()
            .find(|entry| entry.id == id && !entry.unicode_ranges.is_empty())
            .map(|entry| entry.unicode_ranges.clone())
            .unwrap_or_else(all_codepoints)
    }

    pub(crate) fn resolve_family_name<'a>(&'a self, name: &'a str) -> &'a str {
        let name = unmark_family(name);
        self.order
            .iter()
            .filter_map(|id| self.db.face(*id))
            .flat_map(|face| face.families.iter())
            .find(|(registered, _)| registered.eq_ignore_ascii_case(name))
            .map(|(registered, _)| registered.as_str())
            .unwrap_or(name)
    }

    pub(crate) fn query_face(
        &self,
        families: &[&str],
        weight: u16,
        style: FontStyle,
        stretch: Stretch,
    ) -> Option<fontdb::ID> {
        if let Some(id) = self.alias_face(families, weight, style, stretch) {
            return Some(id);
        }
        let mut expanded = Self::expand_families(families);
        if expanded.is_empty() {
            return None;
        }
        for fam in &mut expanded {
            if let Family::Name(name) = fam {
                *name = self.resolve_family_name(name);
            }
        }
        self.db.query(&Query {
            families: &expanded,
            weight: Weight(weight),
            stretch,
            style: DbStyle::from(style),
        })
    }

    /// Resolves the `system-ui`/`ui-sans-serif` generic when this database only
    /// holds bundled/web faces (CSS Fonts 4 §3.1). A bundled-only database cannot
    /// see Noto Sans, so ask the shared system DB and return an owned [`Font`];
    /// fontdb IDs are never passed between databases. `sans-serif` callers do
    /// not use this path; a bundled-only DB resolves its own bundled face.
    pub(crate) fn system_ui_font(
        &self,
        families: &[&str],
        weight: u16,
        style: FontStyle,
        stretch: Stretch,
    ) -> Option<Font> {
        if self.system_loaded || !self.allow_system_fallback {
            return None;
        }
        let ui_index = families.iter().position(|family| {
            !family.starts_with(QUOTED_FAMILY_PREFIX)
                && matches!(
                    unmark_family(family).to_ascii_lowercase().as_str(),
                    "system-ui" | "ui-sans-serif"
                )
        })?;
        // CSS Fonts 4 §3.1 lists are ordered: a face matched earlier wins.
        if ui_index > 0
            && self
                .query_face(&families[..ui_index], weight, style, stretch)
                .is_some()
        {
            return None;
        }
        let system = system_fallback_db();
        let id = system.query_face(families, weight, style, stretch)?;
        system.build_font(id).ok()
    }

    pub(crate) fn last_resort_face(
        &self,
        weight: u16,
        style: FontStyle,
        stretch: Stretch,
    ) -> Option<fontdb::ID> {
        let wanted_style = DbStyle::from(style);
        let mut best: Option<(i32, fontdb::ID)> = None;
        for face in self.db.faces() {
            let style_penalty = match (face.style, wanted_style) {
                (a, b) if a == b => 0u32,
                (DbStyle::Italic, DbStyle::Oblique) | (DbStyle::Oblique, DbStyle::Italic) => 100,
                _ => 1000,
            };
            let weight_penalty = i32::from(face.weight.0.abs_diff(weight));
            let stretch_penalty = if face.stretch == stretch { 0i32 } else { 100 };
            let score = style_penalty as i32 + weight_penalty + stretch_penalty;
            if best.is_none_or(|(best_score, _)| score < best_score) {
                best = Some((score, face.id));
            }
        }
        best.map(|(_, id)| id)
    }

    /// Scans all loaded faces (not yet in `chain`) for a glyph matching `ch`, invoked
    /// only when the initial fallback chain lacks `ch` (e.g. CJK, Arabic, emoji).
    /// When `self` only loaded bundled/web fonts, falls back to a cached system font DB
    /// so missing scripts render without altering primary `serif`/`sans-serif`/`monospace`
    /// resolution for bundled fonts.
    pub(crate) fn find_fallback_face_for_char(
        &self,
        ch: char,
        chain: &[Font],
        weight: u16,
        style: FontStyle,
    ) -> Option<(Font, u16)> {
        if let Some(found) = self.scan_faces_for_char(ch, chain, weight, style) {
            return Some(found);
        }
        if !self.system_loaded && self.allow_system_fallback {
            return system_fallback_db().scan_faces_for_char(ch, chain, weight, style);
        }
        None
    }

    pub(crate) fn scan_faces_for_char(
        &self,
        ch: char,
        chain: &[Font],
        weight: u16,
        style: FontStyle,
    ) -> Option<(Font, u16)> {
        let wanted_style = DbStyle::from(style);
        let mut candidates: Vec<(u32, fontdb::ID)> =
            self.db
                .faces()
                .filter(|face| {
                    !chain
                        .iter()
                        .any(|f| f.info().post_script_name == face.post_script_name)
                })
                .map(|face| {
                    let style_penalty = match (face.style, wanted_style) {
                        (a, b) if a == b => 0u32,
                        (DbStyle::Italic, DbStyle::Oblique)
                        | (DbStyle::Oblique, DbStyle::Italic) => 100,
                        _ => 1000,
                    };
                    let weight_distance = (face.weight.0 as i32 - weight as i32).unsigned_abs();
                    (style_penalty + weight_distance, face.id)
                })
                .collect();
        candidates.sort_by_key(|(score, _)| *score);
        for (_, id) in candidates {
            let Ok(font) = self.build_font_with_ranges(id, self.unicode_ranges_for_face(id)) else {
                continue;
            };
            // A face registered with an explicit `unicode-range` must not serve
            // codepoints outside it, even as a last-resort fallback (CSS Fonts 4 §4.5).
            if !font.covers_codepoint(ch) {
                continue;
            }
            if let Some(glyph_id) = font.glyph_id(ch) {
                return Some((font, glyph_id));
            }
        }
        None
    }

    /// Returns the cached fallback chain for a family list, when one exists.
    ///
    /// The first entry is the resolved primary face, so measurement can skip the
    /// per-word font query that only feeds the chain (#1899).
    pub(crate) fn cached_fallback_chain(
        &self,
        families: &[&str],
        weight: u16,
        style: FontStyle,
    ) -> Option<Arc<Vec<Font>>> {
        let key = fallback_cache_key(families, weight, style);
        self.fallback_cache_lock().get(&key).cloned()
    }

    /// Builds the ordered fallback chain (primary first) for per-glyph fallback.
    pub(crate) fn fallback_chain(
        &self,
        families: &[&str],
        weight: u16,
        style: FontStyle,
        primary: Font,
    ) -> Vec<Font> {
        let cache_key = fallback_cache_key(families, weight, style);
        if let Some(cached) = self.fallback_cache_lock().get(&cache_key).cloned() {
            return (*cached).clone();
        }
        let mut chain: Vec<Font> = vec![primary];
        // Dedup by the underlying face bytes instead of the PostScript name:
        // distinct subset faces can share a PS name and must not be dropped (#612).
        // The `unicode-range` is part of the identity: the same file registered for
        // different subsets must stay as separate candidates.
        let mut seen = std::collections::HashSet::new();
        seen.insert(chain_face_key(&chain[0]));

        for family in families {
            // An `@font-face` family may split one font into several subset faces
            // (`unicode-range`), so push every face of the alias, not just the one
            // that wins the descriptor match (CSS Fonts 4 §4.5).
            let alias_faces = self.alias_faces(family, weight, style, Stretch::Normal);
            if alias_faces.is_empty() {
                if let Ok(font) = self.font(&[*family], weight, style, Stretch::Normal)
                    && seen.insert(chain_face_key(&font))
                {
                    chain.push(font);
                }
                continue;
            }
            for (id, unicode_ranges) in alias_faces {
                if let Ok(font) = self.build_font_with_ranges(id, unicode_ranges)
                    && seen.insert(chain_face_key(&font))
                {
                    chain.push(font);
                }
            }
        }

        if chain.len() == 1 {
            let wanted_style = DbStyle::from(style);
            let mut extra = 0usize;
            for face in self.db.faces() {
                if extra >= MAX_EXTRA_FALLBACKS {
                    break;
                }
                // Score by weight distance and style proximity instead of requiring
                // an exact match: a family with only a regular face should still
                // provide fallback glyphs for a bold request. Italic and oblique are
                // close cousins (small penalty) so an italic request can still fall
                // back to an oblique face (and vice versa) before reaching a
                // normal face, instead of treating every mismatch as equally distant
                // (#616).
                let style_penalty = match (face.style, wanted_style) {
                    (a, b) if a == b => 0u32,
                    (DbStyle::Italic, DbStyle::Oblique) | (DbStyle::Oblique, DbStyle::Italic) => {
                        100
                    }
                    _ => 1000,
                };
                let weight_distance = (face.weight.0 as i32 - weight as i32).unsigned_abs();
                if weight_distance + style_penalty > 1300 {
                    continue;
                }
                if let Ok(font) =
                    self.build_font_with_ranges(face.id, self.unicode_ranges_for_face(face.id))
                {
                    // Dedup by the underlying face bytes instead of the PostScript
                    // name so distinct subset faces sharing a PS name survive (#612).
                    if seen.insert(chain_face_key(&font)) {
                        chain.push(font);
                        extra += 1;
                    }
                }
            }
        }
        self.fallback_cache_lock()
            .insert(cache_key, Arc::new(chain.clone()));
        chain
    }
}

/// CSS Fonts 4 §4.5 face-matching score against the requested descriptors.
fn face_match_score(
    face: &fontdb::FaceInfo,
    wanted_style: DbStyle,
    weight: u16,
    stretch: Stretch,
) -> i32 {
    let style_penalty = match (face.style, wanted_style) {
        (a, b) if a == b => 0i32,
        (DbStyle::Italic, DbStyle::Oblique) | (DbStyle::Oblique, DbStyle::Italic) => 100,
        _ => 1000,
    };
    let weight_penalty = i32::from(face.weight.0.abs_diff(weight));
    let stretch_penalty = if face.stretch == stretch { 0 } else { 100 };
    style_penalty + weight_penalty + stretch_penalty
}

/// Identity of a fallback-chain candidate: face bytes plus `unicode-range`.
fn chain_face_key(font: &Font) -> (usize, usize) {
    font.chain_identity()
}
