//! Per-pass text cache, glyph masks and text drawing.

#[allow(unused_imports)]
use super::*;

impl GlyphMaskEntry {
    pub(crate) fn new(mask: GlyphMask) -> Self {
        let mut x0 = mask.width;
        let mut y0 = mask.height;
        let mut x1 = 0u32;
        let mut y1 = 0u32;
        for row in 0..mask.height {
            let start = row as usize * mask.width as usize;
            for column in 0..mask.width {
                if mask.data[start + column as usize] != 0 {
                    x0 = x0.min(column);
                    x1 = x1.max(column + 1);
                    y0 = y0.min(row);
                    y1 = y1.max(row + 1);
                }
            }
        }
        Self {
            mask,
            x0,
            y0,
            x1,
            y1,
        }
    }

    pub(crate) fn is_blank(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
}

impl TextCache {
    /// Resolves (and caches) the face of a shaped-run font reference.
    pub(crate) fn face_index(
        &mut self,
        database: &FontDatabase,
        info: &megi_fonts::FontRefInfo,
    ) -> Option<u32> {
        // `post_script_name` alone is not unique: the Latin, Latin-ext and
        // Cyrillic subsets of one web font all report the same name while
        // ordering their glyphs differently, so caching by name handed a run
        // shaped from one subset the masks of another (CSS Fonts 4 §4.5). The
        // database face key disambiguates them.
        let key = match &info.face_key {
            Some(face_key) => format!("{face_key}|{}", info.post_script_name),
            None => info.post_script_name.clone(),
        };
        if let Some(&index) = self.face_ids.get(&key) {
            return (index != u32::MAX).then_some(index);
        }
        // Bound both maps (issue #656). Face indices are pre-resolved per run
        // and reused for every glyph, so the face list must never be cleared
        // mid-pass; instead new faces are refused once the cap is reached and
        // the failure is cached so the font database is not re-queried.
        if self.face_ids.len() >= MAX_FACES {
            return None;
        }
        if self.faces.len() >= MAX_FACES {
            self.face_ids.insert(key, u32::MAX);
            return None;
        }
        let resolved = match database.font_by_ref_or_system(info) {
            Ok(font) => {
                let index = self.faces.len() as u32;
                self.faces.push(font);
                let mask_id = lock_mask_cache(self.masks).intern_face(&self.faces[index as usize]);
                self.face_mask_ids.push(mask_id);
                index
            }
            Err(_) => u32::MAX,
        };
        self.face_ids.insert(key, resolved);
        (resolved != u32::MAX).then_some(resolved)
    }

    /// Returns the cached shaped run, shaping it on first use.
    pub(crate) fn shape(
        &mut self,
        database: &FontDatabase,
        text: &str,
        font_family: &str,
        font_weight: u16,
        font_italic: bool,
        font_size: f32,
    ) -> Option<Arc<ShapedRun>> {
        let key = ShapeKey {
            text: text.to_string(),
            family: font_family.to_string(),
            weight: font_weight,
            italic: font_italic,
            size_bits: font_size.to_bits(),
        };
        if let Some(run) = self.shaped.get(&key) {
            self.stats.shaped_run_hits += 1;
            return Some(Arc::clone(run));
        }

        if self.families.len() >= MAX_FAMILY_LISTS {
            // Family lists are cheap to re-parse; drop the cache instead of
            // letting distinct family strings grow without bound (#656).
            self.families.clear();
        }
        let families = self
            .families
            .entry(font_family.to_string())
            .or_insert_with(|| {
                let mut families = megi_fonts::db::parse_font_families(font_family);
                // CSS Fonts §5.2: an unavailable explicit family falls back to the
                // UA default face instead of the 8x8 bitmap stub (#1976). Blink's
                // default is "Times New Roman"; an authored generic still wins.
                megi_fonts::db::ensure_chrome_default_fallback(&mut families);
                megi_fonts::db::ensure_generic_fallback(&mut families);
                families
            })
            .clone();
        let family_refs: Vec<&str> = families.iter().map(String::as_str).collect();
        let style = if font_italic {
            FontsFontStyle::Italic
        } else {
            FontsFontStyle::Normal
        };
        let run = database
            .shape(&family_refs, font_weight, style, font_size, text)
            .ok()?;
        let run = Arc::new(run);
        self.stats.shaped_runs += 1;
        if self.shaped.len() >= MAX_SHAPED_RUNS {
            // Returned runs are `Arc`s, so clearing only drops the cache hits
            // for already-rendered text (issue #656).
            self.shaped.clear();
        }
        self.shaped.insert(key, Arc::clone(&run));
        Some(run)
    }

    /// Returns the cached glyph mask, rasterizing it on first use.
    ///
    /// The mask lives in the process-wide [`MaskCache`], so a mask rasterized
    /// by an earlier pass (e.g. the previous animation frame) is reused; the
    /// byte budget bounds memory and evicts least-recently-used masks instead
    /// of clearing the whole map (issue #656).
    pub(crate) fn mask(
        &mut self,
        face_index: u32,
        glyph_id: u16,
        size_bits: u32,
        font_size: f32,
    ) -> Option<Arc<GlyphMaskEntry>> {
        let key = self
            .face_mask_ids
            .get(face_index as usize)
            .copied()
            .flatten()
            .map(|face| MaskKey {
                face,
                glyph_id,
                size_bits,
            });
        if let Some(key) = &key {
            let cached = lock_mask_cache(self.masks).get(key);
            if let Some(entry) = cached {
                self.stats.glyph_mask_hits += 1;
                return Some(entry);
            }
        }
        let font = self.faces.get(face_index as usize)?;
        let mask = font.rasterize_glyph(font_size, u32::from(glyph_id)).ok()?;
        let entry = Arc::new(GlyphMaskEntry::new(mask));
        if entry.is_blank() {
            self.stats.blank_glyph_masks += 1;
        } else {
            self.stats.glyph_masks_rasterized += 1;
        }
        if let Some(key) = key {
            lock_mask_cache(self.masks).insert(key, Arc::clone(&entry));
        }
        Some(entry)
    }
}

/// Per-character alpha lookup table for a text color: `lut[coverage]` is the
/// effective source alpha of a mask texel with that coverage.
pub(crate) fn alpha_lut(color_alpha: u8) -> [u8; 256] {
    let mut lut = [0u8; 256];
    for (coverage, slot) in lut.iter_mut().enumerate() {
        *slot = ((u32::from(color_alpha) * coverage as u32 + 127) / 255) as u8;
    }
    lut
}

/// Upper bound for a rasterized glyph size, mirroring the painter's ceiling (#672).
pub(crate) const MAX_RASTERIZED_FONT_SIZE: f32 = 1024.0;

/// Returns the process-wide bundled [`FontDatabase`] (DejaVu Sans regular and
/// bold), loading and parsing the bundled faces only once.
///
/// The Phase 4 pipeline must not depend on host-installed fonts, so the
/// database is deterministic; caching it also removes the font-file parsing
/// from every rasterization pass in the benchmark loop.
pub fn bundled_font_database() -> &'static FontDatabase {
    static DATABASE: OnceLock<FontDatabase> = OnceLock::new();
    DATABASE.get_or_init(|| match FontDatabase::load_bundled() {
        Ok(database) => database,
        Err(error) => {
            // A broken bundle used to render all text blank with no diagnostic (#1461).
            eprintln!("megi: bundled fonts failed to load: {error}; text may be blank");
            FontDatabase::default()
        }
    })
}

/// Compact built-in 8x8 font bitmaps for common characters (fallback to filled box).
pub(crate) fn get_glyph_bitmap(ch: char) -> [u8; 8] {
    match ch {
        'A' | 'a' => [
            0b00111100, 0b01100110, 0b01100110, 0b01111110, 0b01100110, 0b01100110, 0b01100110,
            0b00000000,
        ],
        'B' | 'b' => [
            0b01111100, 0b01100110, 0b01100110, 0b01111100, 0b01100110, 0b01100110, 0b01111100,
            0b00000000,
        ],
        'C' | 'c' => [
            0b00111100, 0b01100110, 0b01100000, 0b01100000, 0b01100000, 0b01100110, 0b00111100,
            0b00000000,
        ],
        'D' | 'd' => [
            0b01111000, 0b01100100, 0b01100110, 0b01100110, 0b01100110, 0b01100100, 0b01111000,
            0b00000000,
        ],
        'E' | 'e' => [
            0b01111110, 0b01100000, 0b01100000, 0b01111100, 0b01100000, 0b01100000, 0b01111110,
            0b00000000,
        ],
        'H' | 'h' => [
            0b01100110, 0b01100110, 0b01100110, 0b01111110, 0b01100110, 0b01100110, 0b01100110,
            0b00000000,
        ],
        'L' | 'l' => [
            0b01100000, 0b01100000, 0b01100000, 0b01100000, 0b01100000, 0b01100000, 0b01111110,
            0b00000000,
        ],
        'M' | 'm' => [
            0b01100011, 0b01110111, 0b01111111, 0b01101011, 0b01100011, 0b01100011, 0b01100011,
            0b00000000,
        ],
        'O' | 'o' | '0' => [
            0b00111100, 0b01100110, 0b01100110, 0b01100110, 0b01100110, 0b01100110, 0b00111100,
            0b00000000,
        ],
        'T' | 't' => [
            0b01111110, 0b00011000, 0b00011000, 0b00011000, 0b00011000, 0b00011000, 0b00011000,
            0b00000000,
        ],
        '-' => [
            0b00000000, 0b00000000, 0b00000000, 0b01111110, 0b00000000, 0b00000000, 0b00000000,
            0b00000000,
        ],
        '.' => [
            0b00000000, 0b00000000, 0b00000000, 0b00000000, 0b00000000, 0b00110000, 0b00110000,
            0b00000000,
        ],
        // Default solid glyph outline
        _ => [
            0b01111110, 0b01000010, 0b01011010, 0b01011010, 0b01011010, 0b01000010, 0b01111110,
            0b00000000,
        ],
    }
}
