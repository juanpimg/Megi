//! Text-decoration line geometry taken from the face tables (#2369).
//!
//! CSS Text Decoration 3 §2.4–2.7 asks the UA to use the font's own decoration
//! information "wherever appropriate": OpenType exposes the underline in `post`
//! (`underlinePosition` / `underlineThickness`) and the line-through in `OS/2`
//! (`yStrikeoutPosition` / `yStrikeoutSize`). There is no overline metric, so the
//! ascender is used, which is what browsers do for an overline at the top of the
//! em box.
//!
//! Both `post` and `OS/2` store the distance to the *top* edge of the bar; this
//! module converts them to the **centre**, matching FreeType's and Skia's
//! normalization, and reports everything as a fraction of the em relative to the
//! alphabetic baseline, positive **above** the baseline (font y-up). Ratios do
//! not depend on `font-size`, so the painter can scale them by the used (clamped)
//! size without a second face lookup.

use crate::error::FontError;
use crate::font::Font;

/// Font-relative geometry of the three CSS text-decoration lines.
///
/// All fields are dimensionless fractions of the em, relative to the alphabetic
/// baseline and positive above it (font y-up); positions describe the centre of
/// each bar. [`Font::text_decoration_metrics`] returns them only when the face has
/// a usable `post` underline table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextDecorationMetrics {
    /// Centre of the underline (normally slightly below the baseline).
    pub underline_position: f32,
    /// Underline bar height.
    pub underline_thickness: f32,
    /// Centre of the overline (derived from the ascender; no OpenType metric exists).
    pub overline_position: f32,
    /// Centre of the line-through (from the `OS/2` strikeout table when present).
    pub line_through_position: f32,
    /// Line-through bar height (`0.0` when `OS/2` provides no strikeout size).
    pub line_through_thickness: f32,
}

impl Font {
    /// Decoration line geometry of this face as em ratios, or `None` when the face
    /// has no usable `post` underline metrics.
    ///
    /// Callers (the painter) keep their em-derived fallback geometry in that case,
    /// so fonts without the table render exactly as before.
    pub fn text_decoration_metrics(&self) -> Result<Option<TextDecorationMetrics>, FontError> {
        let face = self.ttf_face()?;
        let upem = f32::from(face.units_per_em().max(1));
        let Some(underline) = face.underline_metrics().filter(|table| table.thickness > 0) else {
            return Ok(None);
        };
        let to_em = |units: i16| f32::from(units) / upem;
        // `post.underlinePosition` points at the top edge, and is negative below the
        // baseline; move it to the stroke centre like FreeType/Skia.
        let underline_thickness = to_em(underline.thickness);
        let underline_position = to_em(underline.position) - underline_thickness / 2.0;
        // `OS/2.yStrikeoutPosition` is the top edge too, positive up.
        let (line_through_position, line_through_thickness) = face
            .strikeout_metrics()
            .filter(|table| table.thickness > 0)
            .map_or((0.0, 0.0), |table| {
                let thickness = to_em(table.thickness);
                (to_em(table.position) - thickness / 2.0, thickness)
            });
        // OpenType has no overline metric: the top of the em box (`hhea` ascender,
        // or the typographic ascender when the face requests it) is the convention.
        let overline_position = f32::from(face.ascender()).max(0.0) / upem;
        Ok(Some(TextDecorationMetrics {
            underline_position,
            underline_thickness,
            overline_position,
            line_through_position,
            line_through_thickness,
        }))
    }
}
