//! A single loaded font face: metrics, shaping and glyph rasterization.
//!
//! [`Font`] is a cheap, `Clone` handle (it shares the underlying font bytes via
//! `Arc`); layout should obtain one from [`crate::FontDatabase::font`] and keep it
//! for a whole layout pass instead of re-resolving it per text node.

use std::sync::Arc;

use ab_glyph::{Font as _, FontRef as AbFontRef, GlyphId as AbGlyphId, ScaleFont as _};
use ttf_parser::Face as TtfFace;

use crate::error::FontError;
use crate::types::{FontMetrics, FontRefInfo, GlyphMask, ShapedGlyph, ShapedRun};

/// A resolved font face bound to its raw OpenType bytes.
///
/// Created via [`crate::FontDatabase::font`] (or `font_by_ref`). All public
/// methods validate their inputs and return [`FontError`] instead of panicking.
#[derive(Clone)]
pub struct Font {
    pub(crate) data: Arc<Vec<u8>>,
    pub(crate) index: u32,
    pub(crate) info: FontRefInfo,
    pub(crate) units_per_em: u16,
    /// Inclusive `unicode-range` intervals from the `@font-face` rule that
    /// registered this face (CSS Fonts 4 §4.5), in authored order.
    ///
    /// Empty means the descriptor was absent or invalid, which is the initial
    /// value `U+0-10FFFF`: the face covers every codepoint.
    unicode_ranges: Arc<[(u32, u32)]>,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Font")
            .field("family", &self.info.family)
            .field("post_script_name", &self.info.post_script_name)
            .field("weight", &self.info.weight)
            .field("style", &self.info.style)
            .field("units_per_em", &self.units_per_em)
            .finish()
    }
}

impl PartialEq for Font {
    fn eq(&self, other: &Self) -> bool {
        self.info == other.info && Arc::ptr_eq(&self.data, &other.data)
    }
}

/// Upper bound accepted by [`Font::validate_size`] to catch absurd values
/// (e.g. `f32::MAX`) before they overflow glyph buffer allocations.
const MAX_FONT_SIZE_PX: f32 = 1_000_000.0;
const MAX_RASTERIZE_SIZE_PX: f32 = 4096.0;

/// Maximum pixels of one rasterized glyph mask.
///
/// `font-size` can be a large finite number, and a glyph's device bounds grow with it; the
/// mask (`width * height` bytes) and the rasterizer's f32 grid are allocated before the
/// destination clip is consulted, so a single glyph must be bounded here.
const MAX_GLYPH_MASK_PIXELS: usize = 16 * 1024 * 1024;

impl Font {
    /// Parses the font bytes, computes `units_per_em` and returns a handle.
    ///
    /// Used internally by [`crate::FontDatabase`]; the data is validated by the
    /// database before this constructor is reached.
    pub(crate) fn new(
        data: Arc<Vec<u8>>,
        index: u32,
        info: FontRefInfo,
        unicode_ranges: Arc<[(u32, u32)]>,
    ) -> Result<Self, FontError> {
        let units_per_em = TtfFace::parse(&data, index)
            .map_err(|err| FontError::InvalidFont {
                reason: format!("ttf-parser rejected face {index}: {err}"),
            })?
            .units_per_em()
            .max(1);
        Ok(Self {
            data,
            index,
            info,
            units_per_em,
            unicode_ranges,
        })
    }

    /// True when the `unicode-range` descriptor of the registering `@font-face`
    /// rule covers `ch` (CSS Fonts 4 §4.5).
    ///
    /// An absent or invalid descriptor is stored as an empty slice and covers
    /// every codepoint; only explicit ranges can exclude a character.
    pub(crate) fn covers_codepoint(&self, ch: char) -> bool {
        if self.unicode_ranges.is_empty() {
            return true;
        }
        let codepoint = u32::from(ch);
        self.unicode_ranges
            .iter()
            .any(|(start, end)| *start <= codepoint && codepoint <= *end)
    }

    /// Attaches the `unicode-range` intervals of the `@font-face` rule that
    /// registered this face (CSS Fonts 4 §4.5).
    ///
    /// Callers building a face through the database use this instead of writing
    /// the descriptor, so the range set stays private to [`Font`].
    pub(crate) fn with_unicode_ranges(mut self, ranges: Arc<[(u32, u32)]>) -> Self {
        self.unicode_ranges = ranges;
        self
    }

    /// Stable key for per-face glyph caches while the owning database lives: the
    /// font bytes allocation plus the face index inside a collection.
    pub(crate) fn glyph_cache_key(&self, ch: char) -> (usize, u32, char) {
        (std::sync::Arc::as_ptr(&self.data) as usize, self.index, ch)
    }

    /// Identity of this face inside a fallback chain: the font bytes plus the
    /// `unicode-range` set that selected it.
    ///
    /// Two entries with the same key describe the same rendering path, so a
    /// chain builder can drop the duplicate without comparing whole range lists.
    pub(crate) fn chain_identity(&self) -> (usize, usize) {
        (
            std::sync::Arc::as_ptr(&self.data) as usize,
            std::sync::Arc::as_ptr(&self.unicode_ranges) as *const u8 as usize,
        )
    }

    /// Face identity (family, weight, style).
    pub fn info(&self) -> &FontRefInfo {
        &self.info
    }

    /// English family name of the face.
    pub fn family_name(&self) -> &str {
        &self.info.family
    }

    /// `head.unitsPerEm` of the face (1000 or 2048 for the common formats).
    pub fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    /// Number of glyphs in the face.
    pub fn num_glyphs(&self) -> u16 {
        self.ttf_face()
            .map(|face| face.number_of_glyphs())
            .unwrap_or(0)
    }

    /// Validation shared by every size-taking method.
    pub(crate) fn validate_size(size_px: f32) -> Result<(), FontError> {
        if size_px.is_finite() && size_px > 0.0 && size_px <= MAX_FONT_SIZE_PX {
            Ok(())
        } else {
            Err(FontError::InvalidSize { size_px })
        }
    }

    pub(crate) fn ttf_face(&self) -> Result<TtfFace<'_>, FontError> {
        #[cfg(test)]
        TTF_PARSE_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        TtfFace::parse(&self.data, self.index).map_err(|err| FontError::InvalidFont {
            reason: format!("ttf-parser rejected face {}: {err}", self.index),
        })
    }

    fn rb_face(&self) -> Result<rustybuzz::Face<'_>, FontError> {
        rustybuzz::Face::from_slice(&self.data, self.index).ok_or_else(|| FontError::InvalidFont {
            reason: format!("rustybuzz rejected face {}", self.index),
        })
    }

    fn ab_font(&self) -> Result<AbFontRef<'_>, FontError> {
        AbFontRef::try_from_slice_and_index(&self.data, self.index).map_err(|err| {
            FontError::InvalidFont {
                reason: format!("ab_glyph rejected face {}: {err}", self.index),
            }
        })
    }

    /// Uses `fallback` when a font-reported metric is absent, non-finite or negative (#1237).
    fn sanitize_metric(value: Option<f32>, fallback: f32) -> f32 {
        value
            .filter(|value| value.is_finite() && *value >= 0.0)
            .unwrap_or(fallback)
    }

    /// Metrics of this face at `size_px`, in CSS pixels.
    ///
    /// `x_height`/`cap_height` fall back to `0.5 * size` / `0.7 * size` when the
    /// font omits `OS/2.sxHeight` / `OS/2.sCapHeight` (documented approximation).
    pub fn metrics(&self, size_px: f32) -> Result<FontMetrics, FontError> {
        Self::validate_size(size_px)?;
        let face = self.ttf_face()?;
        let upem = f32::from(face.units_per_em().max(1));
        let scale = size_px / upem;
        // Chromium rounds each vertical metric to whole CSS pixels before it builds
        // the line box (SkScalarRoundToScalar), so `line-height: normal` on 16px
        // Liberation Serif is 14 + 3 + 1 = 18px, not the font's 18.398px. Matching
        // that keeps line boxes on the same grid as the reference engine, which is
        // what stops dense text (news lists, tables) from accumulating drift.
        let ascent = (f32::from(face.ascender()) * scale).max(0.0).round();
        // `descender` is negative in OpenType; expose the magnitude as positive.
        let descent = (-f32::from(face.descender()) * scale).max(0.0).round();
        let line_gap = (f32::from(face.line_gap()) * scale).max(0.0).round();
        // A hostile/odd font can report metrics that scale to non-finite or negative
        // values; fall back to the em-derived defaults instead of poisoning layout (#1237).
        let x_height =
            Self::sanitize_metric(face.x_height().map(|v| f32::from(v) * scale), size_px * 0.5);
        let cap_height = Self::sanitize_metric(
            face.capital_height().map(|v| f32::from(v) * scale),
            size_px * 0.7,
        );
        Ok(FontMetrics {
            units_per_em: face.units_per_em().max(1),
            ascent,
            descent,
            line_gap,
            x_height,
            cap_height,
        })
    }

    /// Glyph index for `ch`, or `None` when the face has no glyph for it.
    pub fn glyph_id(&self, ch: char) -> Option<u16> {
        let face = self.ttf_face().ok()?;
        face.glyph_index(ch).map(|id| id.0)
    }

    /// True if the face provides a glyph for `ch`.
    pub fn has_glyph(&self, ch: char) -> bool {
        self.glyph_id(ch).is_some()
    }

    /// Horizontal advance of `glyph_id` at `size_px`, in pixels.
    ///
    /// `glyph_id` is `u32` so callers need not narrow attacker-controlled ids: an id wider
    /// than `u16` returns [`FontError::UnsupportedGlyphId`] (#1409). Returns `0.0` for ids
    /// without an `hmtx` entry (external glyphs).
    pub fn glyph_advance(&self, glyph_id: u32, size_px: f32) -> Result<f32, FontError> {
        Self::validate_size(size_px)?;
        // The rasterizer represents glyph ids as u16; reject wider ids with a typed error
        // instead of letting callers narrow them into another glyph (#1409).
        let glyph_id =
            u16::try_from(glyph_id).map_err(|_| FontError::UnsupportedGlyphId { glyph_id })?;
        let face = self.ttf_face()?;
        let num_glyphs = self.num_glyphs();
        if glyph_id >= num_glyphs {
            return Err(FontError::MissingGlyph {
                glyph_id: u32::from(glyph_id),
                num_glyphs,
            });
        }
        let scale = size_px / f32::from(self.units_per_em.max(1));
        let advance = face
            .glyph_hor_advance(ttf_parser::GlyphId(glyph_id))
            .map(f32::from)
            .unwrap_or(0.0);
        Ok(advance * scale)
    }

    /// Sum of unshaped `hmtx` advances of `text` at `size_px`.
    ///
    /// This is intentionally **unshaped**: it ignores kerning, ligatures and
    /// per-glyph fallback (see [`crate::FontDatabase::measure_text`] for the
    /// fallback-aware version and [`Font::shape`] for full shaping). It is cheap,
    /// deterministic and exactly additive per character, which layout needs as a
    /// fast first-pass estimate.
    pub fn measure_text(&self, size_px: f32, text: &str) -> Result<f32, FontError> {
        Self::validate_size(size_px)?;
        let face = self.ttf_face()?;
        let scale = size_px / f32::from(self.units_per_em.max(1));
        let notdef = face
            .glyph_hor_advance(ttf_parser::GlyphId(0))
            .map(f32::from)
            .unwrap_or(0.0);
        let mut width = 0.0f32;
        for ch in text.chars() {
            let advance = face
                .glyph_index(ch)
                .and_then(|id| face.glyph_hor_advance(id))
                .map(f32::from)
                .unwrap_or(notdef);
            width += advance * scale;
        }
        Ok(width)
    }

    /// Shapes `text` with this single face (no fallback), returning positioned
    /// glyphs in LTR/HarfBuzz visual order.
    ///
    /// Guesses the shaping direction from the first strong character.
    ///
    /// Layout has already reordered the run visually (#1978); rustybuzz still needs
    /// the direction to pick contextual Arabic/Hebrew forms.
    pub(crate) fn run_direction(text: &str) -> rustybuzz::Direction {
        text.chars()
            .find_map(Self::strong_direction)
            .unwrap_or(rustybuzz::Direction::LeftToRight)
    }

    /// Splits `text` into contiguous runs of the same strong direction.
    ///
    /// Neutral characters (spaces, digits, punctuation) inherit the previous run's
    /// direction, so a mixed run keeps its contextual Arabic/Hebrew forms.
    pub(crate) fn direction_runs(text: &str) -> Vec<(usize, &str)> {
        let mut runs = Vec::new();
        let mut start = 0usize;
        let mut current: Option<rustybuzz::Direction> = None;
        for (index, ch) in text.char_indices() {
            if let Some(direction) = Self::strong_direction(ch) {
                if current.is_some() && current != Some(direction) {
                    runs.push((start, &text[start..index]));
                    start = index;
                }
                current = Some(direction);
            }
        }
        if start < text.len() {
            runs.push((start, &text[start..]));
        }
        if runs.is_empty() && !text.is_empty() {
            runs.push((0, text));
        }
        runs
    }

    /// Strong directional class of `ch`, or `None` for neutral characters.
    pub(crate) fn strong_direction(ch: char) -> Option<rustybuzz::Direction> {
        let code = ch as u32;
        if matches!(code, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF) {
            Some(rustybuzz::Direction::RightToLeft)
        } else if ch.is_alphabetic() {
            Some(rustybuzz::Direction::LeftToRight)
        } else {
            None
        }
    }

    /// Ligatures and kerning/cursive attachment come from `rustybuzz` (OpenType
    /// `GSUB`/`GPOS` + legacy `kern`). Bidi reordering and vertical text are out
    /// of scope for this phase; Arabic/Hebrew are shaped with the guessed
    /// script direction.
    pub fn shape(&self, size_px: f32, text: &str) -> Result<ShapedRun, FontError> {
        Self::validate_size(size_px)?;
        let metrics = self.metrics(size_px)?;
        // Layout reorders the whole run visually, but shaping still needs the
        // direction of each contiguous strong run: a mixed Latin/Arabic string
        // shaped as one LTR buffer keeps Arabic contextual forms isolated.
        let mut glyphs = Vec::new();
        for (base, segment) in Self::direction_runs(text) {
            glyphs.extend(self.shape_segment(size_px, segment, base as u32, 0)?);
        }
        let width = glyphs.iter().map(|g| g.x_advance).sum();
        // `shape_segment` sets `glyph.font = 0`; keep it consistent with `fonts`.
        for glyph in &mut glyphs {
            glyph.font = 0;
        }
        Ok(ShapedRun {
            glyphs,
            width,
            ascent: metrics.ascent,
            descent: metrics.descent,
            fonts: vec![self.info.clone()],
        })
    }

    /// Shapes one same-font substring. `cluster_base` is the UTF-8 byte offset of
    /// `segment` inside the whole run, so [`ShapedGlyph::cluster`] values remain
    /// absolute. `font_index` is written into every produced glyph.
    pub(crate) fn shape_segment(
        &self,
        size_px: f32,
        segment: &str,
        cluster_base: u32,
        font_index: usize,
    ) -> Result<Vec<ShapedGlyph>, FontError> {
        if segment.is_empty() {
            return Ok(Vec::new());
        }
        let face = self.rb_face()?;
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        // Layout already applied UAX #9 and hands us a segment in visual order.
        // rustybuzz still needs the script direction to select contextual Arabic/
        // Hebrew forms; forcing LTR for an RTL run leaves initial/medial letters
        // in their isolated forms. Guess the direction from the first strong
        // character, like a browser does for a run whose bidi level is already
        // fixed, while keeping Latin text LTR (#1978).
        buffer.set_direction(Self::run_direction(segment));
        buffer.push_str(segment);
        let shaped = rustybuzz::shape(&face, &[], buffer);
        let scale = size_px / f32::from(self.units_per_em.max(1));
        let infos = shaped.glyph_infos();
        let positions = shaped.glyph_positions();
        let mut glyphs = Vec::with_capacity(infos.len());
        for (info, pos) in infos.iter().zip(positions) {
            glyphs.push(ShapedGlyph {
                glyph_id: info.glyph_id,
                cluster: info.cluster.saturating_add(cluster_base),
                x_advance: pos.x_advance as f32 * scale,
                x_offset: pos.x_offset as f32 * scale,
                y_offset: pos.y_offset as f32 * scale,
                font: font_index,
            });
        }
        Ok(glyphs)
    }

    /// `ab_glyph` scale that makes one em exactly `size_px` (CSS Fonts 4 §5.1:
    /// `font-size` is the em size).
    ///
    /// `ab_glyph` converts font units to pixels with
    /// `factor = PxScale / Font::height_unscaled()` (`ascent - descent`), i.e. its
    /// scale is the font-box height, not the em. Multiplying by
    /// `height_unscaled / units_per_em` cancels that so `units_per_em` units map to
    /// `size_px` pixels. A face whose box height is absent or non-positive keeps
    /// the raw size, which is the documented identity when `height == upem`.
    fn ab_em_scale(&self, font: &AbFontRef<'_>, size_px: f32) -> f32 {
        let height = font.height_unscaled();
        let upem = f32::from(self.units_per_em.max(1));
        if height.is_finite() && height > 0.0 {
            size_px * height / upem
        } else {
            size_px
        }
    }

    /// Rasterizes `glyph_id` at `size_px` into an 8-bit alpha coverage mask.
    ///
    /// `glyph_id` is `u32`; an id wider than `u16` returns
    /// [`FontError::UnsupportedGlyphId`] instead of being silently narrowed (#1409).
    /// The mask uses **y-down pixel coordinates relative to the pen origin on the
    /// baseline**: its top-left pixel sits at `(pen_x + left, baseline_y + top)`.
    /// Glyphs without an outline (e.g. spaces) return an empty mask with the
    /// correct `advance`.
    pub fn rasterize_glyph(&self, size_px: f32, glyph_id: u32) -> Result<GlyphMask, FontError> {
        if !size_px.is_finite() || size_px <= 0.0 || size_px > MAX_RASTERIZE_SIZE_PX {
            return Err(FontError::InvalidSize { size_px });
        }
        // The rasterizer represents glyph ids as u16; reject wider ids with a typed error
        // instead of silently narrowing them to a different glyph (#1409).
        let glyph_id =
            u16::try_from(glyph_id).map_err(|_| FontError::UnsupportedGlyphId { glyph_id })?;
        let num_glyphs = self.num_glyphs();
        if glyph_id >= num_glyphs {
            return Err(FontError::MissingGlyph {
                glyph_id: u32::from(glyph_id),
                num_glyphs,
            });
        }
        let font = self.ab_font()?;
        // ab_glyph PxScale is font-box height, not em: scale by height_unscaled/units_per_em
        // so 1em == size_px (CSS Fonts 4 §5.1). Passing size_px raw rasterized every
        // outline at `size_px * upem / height_unscaled` em (~0.73-0.88x) while layout
        // still advanced by the correct em-based advance: small ink, visible letter gaps.
        let scale = self.ab_em_scale(&font, size_px);
        let scaled = font.as_scaled(scale);
        let ab_id = AbGlyphId(glyph_id);
        let advance = scaled.h_advance(ab_id);
        let ab_glyph = ab_id.with_scale(scale);
        let Some(outlined) = font.outline_glyph(ab_glyph) else {
            return Ok(GlyphMask {
                width: 0,
                height: 0,
                left: 0.0,
                top: 0.0,
                advance,
                data: Vec::new(),
            });
        };
        let bounds = outlined.px_bounds();
        if !bounds.width().is_finite() || !bounds.height().is_finite() {
            return Err(FontError::GlyphTooLarge {
                width: 0,
                height: 0,
            });
        }
        let width = bounds.width().ceil() as u32;
        let height = bounds.height().ceil() as u32;
        if width == 0 || height == 0 {
            return Ok(GlyphMask {
                width: 0,
                height: 0,
                left: 0.0,
                top: 0.0,
                advance,
                data: Vec::new(),
            });
        }
        let pixels = (width as usize)
            .checked_mul(height as usize)
            .ok_or(FontError::GlyphTooLarge { width, height })?;
        if pixels > MAX_GLYPH_MASK_PIXELS {
            return Err(FontError::GlyphTooLarge { width, height });
        }
        let mut data = vec![0u8; pixels];
        outlined.draw(|x, y, coverage| {
            let index = y as usize * width as usize + x as usize;
            if let Some(slot) = data.get_mut(index) {
                *slot = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        Ok(GlyphMask {
            width,
            height,
            left: bounds.min.x,
            top: bounds.min.y,
            advance,
            data,
        })
    }
}

/// Test-only counter of raw sfnt parses; `measure_text` must not re-parse a face per glyph.
#[cfg(test)]
pub(crate) static TTF_PARSE_COUNT: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[cfg(test)]
pub(crate) fn reset_ttf_parse_count() {
    TTF_PARSE_COUNT.store(0, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
pub(crate) fn ttf_parse_count() -> usize {
    TTF_PARSE_COUNT.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
mod metric_sanitization_tests {
    use super::*;

    #[test]
    fn invalid_font_metrics_fall_back_to_em_defaults() {
        assert_eq!(Font::sanitize_metric(Some(8.0), 5.0), 8.0);
        assert_eq!(Font::sanitize_metric(None, 5.0), 5.0);
        assert_eq!(Font::sanitize_metric(Some(-1.0), 5.0), 5.0);
        assert_eq!(Font::sanitize_metric(Some(f32::NAN), 5.0), 5.0);
        assert_eq!(Font::sanitize_metric(Some(f32::INFINITY), 5.0), 5.0);
        assert_eq!(Font::sanitize_metric(Some(0.0), 5.0), 0.0);
    }

    #[test]
    fn run_direction_guesses_rtl_from_the_first_strong_character() {
        assert_eq!(
            Font::run_direction("hello"),
            rustybuzz::Direction::LeftToRight
        );
        assert_eq!(
            Font::run_direction("مرحبا"),
            rustybuzz::Direction::RightToLeft
        );
        assert_eq!(
            Font::run_direction("123 مرحبا"),
            rustybuzz::Direction::RightToLeft
        );
        assert_eq!(Font::run_direction(""), rustybuzz::Direction::LeftToRight);
    }

    #[test]
    fn direction_runs_split_mixed_latin_and_arabic() {
        let runs = Font::direction_runs("Hello مرحبا world");
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].1, "Hello ");
        assert_eq!(runs[1].1, "مرحبا ");
        assert_eq!(runs[2].1, "world");
        assert_eq!(runs[0].0, 0);
        assert_eq!(runs[1].0, "Hello ".len());
    }

    #[test]
    fn direction_runs_keep_neutrals_with_the_previous_run() {
        let runs = Font::direction_runs("abc 123 مرحبا");
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].1, "abc 123 ");
        assert_eq!(runs[1].1, "مرحبا");
    }
}
