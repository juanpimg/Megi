//! Basic SVG `<text>` support: font selection through the workspace `fonts` crate
//! (bundled deterministic DejaVu Sans, SIL/OFL compatible; the crate is an authorized
//! dependency), glyph positioning with `text-anchor`, `font-size`/`font-weight`,
//! `letter-spacing`, `dx`/`dy` and element transforms.
//!
//! Shaping is **per-glyph advance positioning** (no kerning/ligatures or bidi/Arabic
//! shaping) — documented limitation. Anti-DoS limits: 1 000 `<text>` elements and 10 000
//! characters per text.

use std::sync::OnceLock;

use crate::document::Paint;
use crate::path::SubPath;
use crate::transform::Transform;

/// Anti-DoS: maximum number of `<text>` elements in one document.
pub(crate) const MAX_TEXTS: usize = 1_000;
/// Anti-DoS: maximum number of characters per `<text>`.
pub(crate) const MAX_TEXT_CHARS: usize = 10_000;

/// Horizontal anchoring (`text-anchor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum TextAnchor {
    #[default]
    Start,
    Middle,
    End,
}

impl TextAnchor {
    pub(crate) fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some(value) if value.eq_ignore_ascii_case("middle") => Self::Middle,
            Some(value) if value.eq_ignore_ascii_case("end") => Self::End,
            _ => Self::Start,
        }
    }
}

/// Flattened path used by `<textPath>` (root user space; no rotation of glyphs).
#[derive(Clone, Debug)]
pub(crate) struct TextPathSpec {
    pub subpaths: Vec<SubPath>,
    /// `startOffset`: absolute user units (`percent == false`) or fraction of path length.
    pub start_offset: f32,
    pub percent: bool,
    /// `side="right"`: baseline shifted to the right of the path direction.
    pub side_right: bool,
}

/// One positioned `<tspan>` inside a `<text>` run.
///
/// `start` is the character offset of the tspan's first character in [`TextSpec::text`];
/// the coordinate lists hold parsed user units in document order (`x`/`y` are absolute,
/// `dx`/`dy` are cumulative relative offsets). A list value applies to the glyph at the
/// same ordinal inside the segment; a missing value leaves the cursor untouched.
#[derive(Clone, Debug, Default)]
pub(crate) struct TextSegment {
    pub start: usize,
    pub x: Vec<f32>,
    pub y: Vec<f32>,
    pub dx: Vec<f32>,
    pub dy: Vec<f32>,
}

/// One parsed `<text>` element (contents flattened; `<tspan>` positioning is captured in
/// [`TextSpec::segments`]).
#[derive(Clone, Debug)]
pub(crate) struct TextSpec {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
    /// Positioned `<tspan>` children, in document order (empty when none sets
    /// positioning attributes, which keeps the legacy advance-only renderer).
    pub segments: Vec<TextSegment>,
    pub anchor: TextAnchor,
    pub font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub italic: bool,
    pub letter_spacing: f32,
    pub fill: Paint,
    pub fill_opacity: f32,
    pub stroke: Paint,
    pub stroke_opacity: f32,
    pub stroke_width: f32,
    pub opacity: f32,
    pub transform: Transform,
    /// Local bounding box (`x, y, width, height`) used by gradient `objectBoundingBox`.
    pub bbox: (f32, f32, f32, f32),
    /// Optional `<textPath>` geometry (glyphs advance along the flattened path).
    pub text_path: Option<TextPathSpec>,
    /// SVG `textLength` (user units) and whether `lengthAdjust="spacingAndGlyphs"`.
    pub text_length: Option<f32>,
    pub spacing_and_glyphs: bool,
}

impl TextSpec {
    /// Local text box used by gradients (`x, y, width, height`).
    ///
    /// SVG 1.1 §20.4: use the shaped run's real advance rather than `0.6em` per
    /// character, so gradient `objectBoundingBox` follows the painted ink.
    pub(crate) fn local_bbox(
        &self,
        fonts: Option<&megi_fonts::FontDatabase>,
    ) -> (f32, f32, f32, f32) {
        let mut width = (self.text.chars().count() as f32) * self.font_size * 0.6;
        if let Some(database) = resolve_database(fonts) {
            let names = families(&self.font_family);
            let family_refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let style = if self.italic {
                megi_fonts::FontStyle::Italic
            } else {
                megi_fonts::FontStyle::Normal
            };
            if let Ok(shaped) = database.shape(
                &family_refs,
                self.font_weight,
                style,
                self.font_size,
                &self.text,
            ) {
                let spacing = self.letter_spacing * self.text.chars().count() as f32;
                width = shaped.width + spacing;
            }
        }
        (self.x, self.y - self.font_size, width, self.font_size * 1.2)
    }
}

/// Bundled deterministic font database shared by every text render (read-only).
pub(crate) fn bundled_database() -> Option<&'static megi_fonts::FontDatabase> {
    static DATABASE: OnceLock<Option<megi_fonts::FontDatabase>> = OnceLock::new();
    DATABASE
        .get_or_init(|| match megi_fonts::FontDatabase::load_bundled() {
            Ok(database) => Some(database),
            Err(error) => {
                eprintln!("megi: bundled fonts failed to load: {error}; SVG text may be blank");
                None
            }
        })
        .as_ref()
}

/// Resolves the database used for `<text>` metrics and glyph rasterization.
///
/// A caller-provided database wins: the embedding renderer passes the page set
/// (bundled fonts plus `@font-face` and `--system-fonts`) so SVG text obeys
/// SVG 1.1 §10.9 just like HTML text. Without one the bundled deterministic
/// DejaVu Sans set keeps the output byte-stable across hosts (#1665).
pub(crate) fn resolve_database(
    fonts: Option<&megi_fonts::FontDatabase>,
) -> Option<&megi_fonts::FontDatabase> {
    match fonts {
        Some(database) => Some(database),
        None => bundled_database(),
    }
}

/// Splits a CSS `font-family` value into families (quotes stripped).
pub(crate) fn families(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = raw
        .split(',')
        .map(|part| {
            part.trim()
                .trim_matches(|ch| ch == '\'' || ch == '"')
                .trim()
                .to_string()
        })
        .filter(|part| !part.is_empty())
        .collect();
    if out.is_empty() {
        out.push("sans-serif".to_string());
    }
    out
}
