//! Public plain-data types produced by the Megi font engine.
//!
//! All geometry is expressed in **CSS pixels** (device-independent units,
//! 1px = 1/96in at zoom 1.0). Layout and paint consume these structures; no
//! font-unit leakage is allowed outside the crate.

/// CSS `font-style` values supported by the selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontStyle {
    #[default]
    Normal,

    Italic,
    /// Oblique face (slanted, distinct from italic in the CSS cascade).
    Oblique,
}

impl FontStyle {
    /// Lowercase CSS keyword (`normal`, `italic`, `oblique`).
    pub const fn css_keyword(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Italic => "italic",
            Self::Oblique => "oblique",
        }
    }
}

impl From<FontStyle> for fontdb::Style {
    fn from(style: FontStyle) -> Self {
        match style {
            FontStyle::Normal => fontdb::Style::Normal,
            FontStyle::Italic => fontdb::Style::Italic,
            FontStyle::Oblique => fontdb::Style::Oblique,
        }
    }
}

impl From<fontdb::Style> for FontStyle {
    fn from(style: fontdb::Style) -> Self {
        match style {
            fontdb::Style::Normal => FontStyle::Normal,
            fontdb::Style::Italic => FontStyle::Italic,
            fontdb::Style::Oblique => FontStyle::Oblique,
        }
    }
}

/// Identity of a font face, usable to re-resolve a [`crate::Font`] from a
/// [`crate::FontDatabase`] later.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontRefInfo {
    pub family: String,

    pub post_script_name: String,
    /// CSS numeric font weight (`100..=900`, `400` normal, `700` bold).
    pub weight: u16,
    /// CSS font style.
    pub style: FontStyle,
    /// CSS font stretch (fontdb Stretch enum). Threaded through selection so
    /// condensed/expanded faces can be picked (#493).
    pub stretch: fontdb::Stretch,

    pub monospaced: bool,
    /// Opaque database-local key of the face that produced this reference.
    ///
    /// `@font-face` families routinely ship several files that share one
    /// PostScript name but order their glyphs differently (Latin, Latin-ext and
    /// Cyrillic subsets of the same web font). Re-resolving such a face by
    /// name alone silently returns a sibling subset, so glyph ids shaped by one
    /// file were rasterized from another (CSS Fonts 4 §4.5). The id keeps the
    /// round trip exact; `None` means "unknown" and callers fall back to the
    /// name-based scan. Opaque on purpose: `fontdb::ID` cannot be rebuilt from
    /// its raw value, so the key is its stable `Display` form.
    pub face_key: Option<String>,
}

/// Vertical metrics of a face at a given `font-size`, in CSS pixels.
///
/// Baseline contract for layout/paint:
/// - `ascent` is the distance from the baseline **upwards** to the ascender line
///   (positive).
/// - `descent` is the distance from the baseline **downwards** (positive; the
///   engine stores the magnitude even though OpenType `descender` is negative).
/// - `line_gap` is the recommended additional inter-line spacing (may be 0).
/// - `line_height()` = `ascent + descent + line_gap` for a single line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontMetrics {
    /// Font design units per em (`head.unitsPerEm`, typically 1000 or 2048).
    pub units_per_em: u16,

    pub ascent: f32,

    pub descent: f32,

    pub line_gap: f32,

    pub x_height: f32,

    pub cap_height: f32,
}

impl FontMetrics {
    pub fn line_height(&self) -> f32 {
        self.ascent + self.descent + self.line_gap
    }

    pub fn baseline_from_top(&self) -> f32 {
        self.ascent
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShapedGlyph {
    pub glyph_id: u32,
    /// Byte offset (UTF-8) of the source character cluster in the shaped text.
    pub cluster: u32,

    pub x_advance: f32,

    pub x_offset: f32,

    pub y_offset: f32,

    pub font: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapedRun {
    pub glyphs: Vec<ShapedGlyph>,

    pub width: f32,

    pub ascent: f32,

    pub descent: f32,

    pub fonts: Vec<FontRefInfo>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlyphMask {
    pub width: u32,

    pub height: u32,

    pub left: f32,

    pub top: f32,

    pub advance: f32,

    pub data: Vec<u8>,
}

impl GlyphMask {
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn coverage_at(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        self.data
            .get((y as usize) * (self.width as usize) + (x as usize))
            .copied()
            .unwrap_or(0)
    }
}
