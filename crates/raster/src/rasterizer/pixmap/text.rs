//! Pixmap text-drawing entry points.

#[allow(unused_imports)]
use super::*;

use crate::rasterizer::text::cache::{MAX_RASTERIZED_FONT_SIZE, alpha_lut};
use crate::rasterizer::text::{GlyphMaskEntry, TextCache, subpixel_origin};

impl Pixmap {
    /// Renders text into the pixmap using the **real font engine**.
    ///
    /// Shapes `text` with `rustybuzz` through `megi_fonts::FontDatabase`, resolves
    /// each shaped glyph to its face (handles per-glyph fallback), rasterizes the
    /// antialiased alpha mask with `ab_glyph` and blends it over the canvas using
    /// the text `color` at the propagated `baseline` (`rect.y + baseline` is the
    /// glyph baseline in device pixels).
    ///
    /// This entry point builds a throw-away `TextCache`, so it still deduplicates
    /// faces/masks *within the call* but not across display-list items. The
    /// display-list rasterizer shares one cache for the whole pass; prefer
    /// [`rasterize_display_list`] for pages.
    ///
    /// Returns `false` when the font engine cannot shape/render the run (empty
    /// database, malformed font face); the caller must then fall back to
    /// [`Pixmap::draw_text_run_fallback`], which keeps the historical 8×8 bitmap
    /// stub as a documented last resort.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_shaped(
        &mut self,
        text: &str,
        rect: Rect,
        color: Color,
        font_size: f32,
        font_family: &str,
        font_weight: u16,
        font_italic: bool,
        baseline: f32,
        database: &FontDatabase,
    ) -> bool {
        let mut cache = TextCache::default();
        self.draw_text_cached(
            &mut cache,
            database,
            text,
            rect,
            color,
            font_size,
            font_family,
            font_weight,
            font_italic,
            baseline,
        )
    }

    /// Last-resort fallback used only when the real font engine is unavailable
    /// (empty/malformed [`FontDatabase`]): renders the historical 8×8 bitmap
    /// glyphs scaled to `font_size` with a uniform per-character `advance`.
    ///
    /// This path is **not** used by the deterministic pipeline (which bundles
    /// DejaVu Sans); it exists so paint degrades instead of panicking.
    pub fn draw_text_run_fallback(
        &mut self,
        text: &str,
        rect: Rect,
        color: Color,
        font_size: f32,
        advance: f32,
    ) {
        if color.a == 0 || text.is_empty() || !advance.is_finite() || advance <= 0.0 {
            return;
        }

        // Vertical scale relative to the baseline 8x8 bitmap font.
        let line_scale = (font_size / 8.0).max(0.0);
        // Horizontal scale makes the 8 glyph columns fit the measured advance.
        let column_width = advance / 8.0;
        let mut cursor_x = rect.x;

        for ch in text.chars() {
            if ch.is_whitespace() || ch == '\u{00AD}' {
                // Whitespace advances the cursor but paints nothing; soft
                // hyphens are invisible unless the line breaks there (CSS Text 3).
                cursor_x += advance;
                continue;
            }

            let glyph = get_glyph_bitmap(ch);

            for (row_idx, row_byte) in glyph.iter().enumerate() {
                for col_idx in 0..8 {
                    if (row_byte & (1 << (7 - col_idx))) != 0 {
                        let px = cursor_x + (col_idx as f32) * column_width;
                        let py = rect.y + (row_idx as f32) * line_scale;
                        self.fill_rect(Rect::new(px, py, column_width, line_scale), color);
                    }
                }
            }

            cursor_x += advance;
        }
    }

    /// Legacy bitmap-font entry point kept for API compatibility; prefer
    /// [`Pixmap::draw_text_shaped`]. Uses the historical 0.6 em advance.
    pub fn draw_text(&mut self, text: &str, rect: Rect, color: Color, font_size: f32) {
        self.draw_text_run_fallback(text, rect, color, font_size, 0.6 * font_size);
    }

    /// Legacy bitmap-font run entry point kept for API compatibility; prefer
    /// [`Pixmap::draw_text_shaped`].
    pub fn draw_text_run(
        &mut self,
        text: &str,
        rect: Rect,
        color: Color,
        font_size: f32,
        advance: f32,
    ) {
        self.draw_text_run_fallback(text, rect, color, font_size, advance);
    }
}

impl Pixmap {
    /// Paints one shaped text run using (and filling) the per-pass cache.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_text_cached(
        &mut self,
        cache: &mut TextCache,
        database: &FontDatabase,
        text: &str,
        rect: Rect,
        color: Color,
        font_size: f32,
        font_family: &str,
        font_weight: u16,
        font_italic: bool,
        baseline: f32,
    ) -> bool {
        self.draw_text_cached_with_spacing(
            cache,
            database,
            text,
            rect,
            color,
            font_size,
            font_family,
            font_weight,
            font_italic,
            baseline,
            0.0,
            0.0,
        )
    }

    /// Draws a shaped run with CSS `letter-spacing` / `word-spacing` applied to the
    /// pen between glyphs (CSS Text 3 §2/§3). Zero spacing keeps every existing
    /// display list byte-identical.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_text_cached_with_spacing(
        &mut self,
        cache: &mut TextCache,
        database: &FontDatabase,
        text: &str,
        rect: Rect,
        color: Color,
        font_size: f32,
        font_family: &str,
        font_weight: u16,
        font_italic: bool,
        baseline: f32,
        letter_spacing: f32,
        word_spacing: f32,
    ) -> bool {
        if color.a == 0 || text.is_empty() {
            return true;
        }
        // Defence in depth (#672): the painter clamps at the item boundary, but a hand-built
        // display list can still hand this a hostile size, and a mask is allocated per glyph.
        if !font_size.is_finite() || font_size <= 0.0 {
            return true;
        }
        let font_size = font_size.min(MAX_RASTERIZED_FONT_SIZE);

        let Some(clip) = self.clip_pixel_bounds() else {
            return true;
        };
        let Some(run) = cache.shape(
            database,
            text,
            font_family,
            font_weight,
            font_italic,
            font_size,
        ) else {
            return false;
        };
        cache.stats.text_items += 1;

        // Pre-resolve every face of the run once (usually one or two).
        let face_indices: Vec<Option<u32>> = run
            .fonts
            .iter()
            .map(|info| cache.face_index(database, info))
            .collect();
        let lut = alpha_lut(color.a);
        let size_bits = font_size.to_bits();
        let baseline_y = rect.y + baseline;
        let mut pen_x = rect.x;

        for glyph in &run.glyphs {
            let advance = glyph.x_advance;
            // CSS Text 3 §2/§3: spacing is inserted between characters; `word-spacing`
            // only after whitespace. HarfBuzz clusters are byte offsets into `text`.
            let spacing = if letter_spacing.is_finite() {
                letter_spacing
            } else {
                0.0
            } + if word_spacing.is_finite()
                && text
                    .as_bytes()
                    .get(glyph.cluster as usize)
                    .is_some_and(u8::is_ascii_whitespace)
            {
                word_spacing
            } else {
                0.0
            };
            let Some(face_index) = face_indices.get(glyph.font).copied().flatten() else {
                pen_x += advance + spacing;
                continue;
            };
            let Ok(glyph_id) = u16::try_from(glyph.glyph_id) else {
                pen_x += advance + spacing;
                continue;
            };
            // Device origin of the glyph mask. `fonts` documents the mask top-left
            // pixel at `(pen_x + left, baseline_y + top)`, so both placement offsets
            // must be applied here (omitting them top-aligns every glyph's ink box,
            // which lifts periods and shifts text).
            let mut drawn = false;
            if let Some(base) = cache.mask(face_index, glyph_id, size_bits, font_size)
                && !base.is_blank()
            {
                let origin_x = pen_x + glyph.x_offset + base.mask.left;
                let origin_y = baseline_y - glyph.y_offset + base.mask.top;
                if origin_x.is_finite() && origin_y.is_finite() {
                    // P1 #13: keep the fractional origin instead of snapping every
                    // glyph to the integer grid. The mask is cached per nearest
                    // quarter-pixel bucket and its coverage is shifted by the bucket
                    // fraction; bucket 0 is the unshifted integer fast path. Only
                    // the vertical origin is rounded: rows are not subpixel-sampled.
                    let (origin_x, bucket) = subpixel_origin(origin_x);
                    let entry = cache.subpixel_mask(face_index, glyph_id, size_bits, bucket, &base);
                    let origin_y = origin_y.round() as i32;
                    self.blend_glyph_mask(&entry, origin_x, origin_y, color, &lut, clip);
                    drawn = true;
                }
            }
            if drawn {
                cache.stats.glyphs_drawn += 1;
            }
            pen_x += advance + spacing;
        }
        true
    }
}

impl Pixmap {
    /// Draws a run of glyphs rotated 90 degrees clockwise for vertical writing
    /// modes (`text-orientation: mixed`, CSS Writing Modes 3 §3).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_rotated_text_cached(
        &mut self,
        cache: &mut TextCache,
        database: &FontDatabase,
        text: &str,
        rect: Rect,
        color: Color,
        font_size: f32,
        font_family: &str,
        font_weight: u16,
        font_italic: bool,
        _baseline: f32,
        letter_spacing: f32,
        word_spacing: f32,
    ) -> bool {
        if color.a == 0 || text.is_empty() || !font_size.is_finite() || font_size <= 0.0 {
            return true;
        }
        let font_size = font_size.min(MAX_RASTERIZED_FONT_SIZE);
        let Some(clip) = self.clip_pixel_bounds() else {
            return true;
        };
        let Some(run) = cache.shape(
            database,
            text,
            font_family,
            font_weight,
            font_italic,
            font_size,
        ) else {
            return false;
        };
        cache.stats.text_items += 1;
        let face_indices: Vec<Option<u32>> = run
            .fonts
            .iter()
            .map(|info| cache.face_index(database, info))
            .collect();
        let lut = alpha_lut(color.a);
        let size_bits = font_size.to_bits();
        let mut pen_y = rect.y;
        for glyph in &run.glyphs {
            let advance = glyph.x_advance.max(1.0);
            let spacing = if letter_spacing.is_finite() {
                letter_spacing
            } else {
                0.0
            } + if word_spacing.is_finite()
                && text
                    .as_bytes()
                    .get(glyph.cluster as usize)
                    .is_some_and(u8::is_ascii_whitespace)
            {
                word_spacing
            } else {
                0.0
            };
            let Some(face_index) = face_indices.get(glyph.font).copied().flatten() else {
                pen_y += advance + spacing;
                continue;
            };
            let Ok(glyph_id) = u16::try_from(glyph.glyph_id) else {
                pen_y += advance + spacing;
                continue;
            };
            if let Some(entry) = cache.mask(face_index, glyph_id, size_bits, font_size)
                && !entry.is_blank()
            {
                let mask_height = entry.mask.height as f32;
                let origin_x = rect.x + ((font_size - mask_height) * 0.5);
                if origin_x.is_finite() && pen_y.is_finite() {
                    self.blend_rotated_glyph_mask(
                        &entry,
                        origin_x.round() as i32,
                        pen_y.round() as i32,
                        color,
                        &lut,
                        clip,
                    );
                    cache.stats.glyphs_drawn += 1;
                }
            }
            pen_y += advance + spacing;
        }
        true
    }

    // One argument per display-item field; splitting them into a struct would
    // only move the tuple along.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_rotated_180_text_cached(
        &mut self,
        cache: &mut TextCache,
        database: &FontDatabase,
        text: &str,
        rect: Rect,
        color: Color,
        font_size: f32,
        font_family: &str,
        font_weight: u16,
        font_italic: bool,
        _baseline: f32,
        letter_spacing: f32,
        word_spacing: f32,
    ) -> bool {
        if color.a == 0 || text.is_empty() || !font_size.is_finite() || font_size <= 0.0 {
            return true;
        }
        let font_size = font_size.min(MAX_RASTERIZED_FONT_SIZE);
        let Some(clip) = self.clip_pixel_bounds() else {
            return true;
        };
        let Some(run) = cache.shape(
            database,
            text,
            font_family,
            font_weight,
            font_italic,
            font_size,
        ) else {
            return false;
        };
        cache.stats.text_items += 1;
        let face_indices: Vec<Option<u32>> = run
            .fonts
            .iter()
            .map(|info| cache.face_index(database, info))
            .collect();
        let lut = alpha_lut(color.a);
        let size_bits = font_size.to_bits();
        let mut pen_x = rect.x + rect.width;
        for glyph in &run.glyphs {
            let advance = glyph.x_advance.max(1.0);
            let spacing = if letter_spacing.is_finite() {
                letter_spacing
            } else {
                0.0
            } + if word_spacing.is_finite()
                && text
                    .as_bytes()
                    .get(glyph.cluster as usize)
                    .is_some_and(u8::is_ascii_whitespace)
            {
                word_spacing
            } else {
                0.0
            };
            let Some(face_index) = face_indices.get(glyph.font).copied().flatten() else {
                pen_x -= advance + spacing;
                continue;
            };
            let Ok(glyph_id) = u16::try_from(glyph.glyph_id) else {
                pen_x -= advance + spacing;
                continue;
            };
            if let Some(entry) = cache.mask(face_index, glyph_id, size_bits, font_size)
                && !entry.is_blank()
            {
                let origin_x = pen_x - font_size;
                let origin_y = rect.y + ((rect.height - font_size) * 0.5);
                if origin_x.is_finite() && origin_y.is_finite() {
                    self.blend_rotated_180_glyph_mask(
                        &entry,
                        origin_x.round() as i32,
                        origin_y.round() as i32,
                        color,
                        &lut,
                        clip,
                    );
                    cache.stats.glyphs_drawn += 1;
                }
            }
            pen_x -= advance + spacing;
        }
        true
    }

    /// Blends one glyph mask rotated 90 degrees clockwise: destination
    /// `(x, y)` samples source `(y, height - 1 - x)`.
    fn blend_rotated_glyph_mask(
        &mut self,
        entry: &GlyphMaskEntry,
        origin_x: i32,
        origin_y: i32,
        color: Color,
        lut: &[u8; 256],
        clip: (i32, i32, i32, i32),
    ) {
        let mask = &entry.mask;
        let width = mask.width as i32;
        let height = mask.height as i32;
        if width == 0 || height == 0 {
            return;
        }
        // Rotated ink bounds inside the rotated mask (90° clockwise).
        let dx0 = height - entry.y1 as i32;
        let dx1 = height - entry.y0 as i32;
        let dy0 = entry.x0 as i32;
        let dy1 = entry.x1 as i32;
        let x0 = (origin_x + dx0).max(clip.0).max(0);
        let y0 = (origin_y + dy0).max(clip.1).max(0);
        let x1 = (origin_x + dx1).min(clip.2).min(self.width as i32);
        let y1 = (origin_y + dy1).min(clip.3).min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let stride = self.width as usize;
        let mut source = color;
        for y in y0..y1 {
            let dy = (y - origin_y) as usize;
            let pixel_row = y as usize * stride;
            for x in x0..x1 {
                let dx = (x - origin_x) as usize;
                let source_x = dy;
                let source_y = (height as usize).saturating_sub(1 + dx);
                let coverage = mask.data[source_y * width as usize + source_x];
                if coverage == 0 {
                    continue;
                }
                let alpha = u32::from(lut[coverage as usize]);
                if alpha == 0 {
                    continue;
                }
                source.a = alpha as u8;
                self.pixels[pixel_row + x as usize] =
                    blend_over(self.pixels[pixel_row + x as usize], source);
            }
        }
    }

    /// Blends one glyph mask flipped 180° (upside-down) at `(origin_x, origin_y)`.
    fn blend_rotated_180_glyph_mask(
        &mut self,
        entry: &GlyphMaskEntry,
        origin_x: i32,
        origin_y: i32,
        color: Color,
        lut: &[u8; 256],
        clip: (i32, i32, i32, i32),
    ) {
        let mask = &entry.mask;
        let width = mask.width as i32;
        let height = mask.height as i32;
        if width == 0 || height == 0 {
            return;
        }
        let dst_x0 = (i64::from(origin_x) + i64::from(entry.x0))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let dst_y0 = (i64::from(origin_y) + i64::from(entry.y0))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let dst_x1 = (i64::from(origin_x) + i64::from(entry.x1))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let dst_y1 = (i64::from(origin_y) + i64::from(entry.y1))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let x0 = dst_x0.max(clip.0).max(0);
        let y0 = dst_y0.max(clip.1).max(0);
        let x1 = dst_x1.min(clip.2).min(self.width as i32);
        let y1 = dst_y1.min(clip.3).min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let stride = self.width as usize;
        let mut source = color;
        for y in y0..y1 {
            let pixel_row = y as usize * stride;
            for x in x0..x1 {
                let dx = (x - origin_x) as usize;
                let dy = (y - origin_y) as usize;
                let sx = (mask.width as usize)
                    .saturating_sub(1)
                    .saturating_sub(dx.min((mask.width as usize).saturating_sub(1)));
                let sy = (mask.height as usize)
                    .saturating_sub(1)
                    .saturating_sub(dy.min((mask.height as usize).saturating_sub(1)));
                let coverage = mask.data[sy * (mask.width as usize) + sx];
                if coverage == 0 {
                    continue;
                }
                let alpha = u32::from(lut[coverage as usize]);
                if alpha == 0 {
                    continue;
                }
                source.a = alpha as u8;
                self.pixels[pixel_row + x as usize] =
                    blend_over(self.pixels[pixel_row + x as usize], source);
            }
        }
    }

    /// Blends one antialiased glyph mask at `(origin_x, origin_y)` device
    /// pixels, restricted to the mask's ink bounds and the clip intersection.
    pub(crate) fn blend_glyph_mask(
        &mut self,
        entry: &GlyphMaskEntry,
        origin_x: i32,
        origin_y: i32,
        color: Color,
        lut: &[u8; 256],
        clip: (i32, i32, i32, i32),
    ) {
        let mask = &entry.mask;
        // A long unbreakable run can saturate the origin on cast. Add the positive
        // ink offsets in i64 and clamp before narrowing so neither debug overflow checks
        // nor release wraparound can corrupt the destination rectangle (#1440).
        let dst_x0 = (i64::from(origin_x) + i64::from(entry.x0))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let dst_y0 = (i64::from(origin_y) + i64::from(entry.y0))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let dst_x1 = (i64::from(origin_x) + i64::from(entry.x1))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let dst_y1 = (i64::from(origin_y) + i64::from(entry.y1))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;

        let x0 = dst_x0.max(clip.0).max(0);
        let y0 = dst_y0.max(clip.1).max(0);
        let x1 = dst_x1.min(clip.2).min(self.width as i32);
        let y1 = dst_y1.min(clip.3).min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }

        let stride = self.width as usize;
        let mut source = color;
        for y in y0..y1 {
            let mask_row = (y - origin_y) as usize * (mask.width as usize);
            let row_start = mask_row + (x0 - origin_x) as usize;
            let row_end = mask_row + (x1 - origin_x) as usize;
            let pixel_row = y as usize * stride;
            for (offset, &coverage) in mask.data[row_start..row_end].iter().enumerate() {
                if coverage == 0 {
                    continue;
                }
                let alpha = u32::from(lut[coverage as usize]);
                if alpha == 0 {
                    continue;
                }
                source.a = alpha as u8;
                self.pixels[pixel_row + x0 as usize + offset] =
                    blend_over(self.pixels[pixel_row + x0 as usize + offset], source);
            }
        }
    }
}
