//! CSS `font-size` is an em size: one em of outline must be `size_px` pixels.
//!
//! Regression for the global "glyphs render ~0.73x too small" bug.
//! `ab_glyph`'s `PxScale` is not the em size but the *font box height*
//! (`ascale - descale`, see `ab_glyph::ScaleFont::h_scale_factor` which divides by
//! `Font::height_unscaled`), so handing `size_px` straight to `with_scale`
//! rasterized every outline at `size_px * upem / height_unscaled` em (~0.86x for
//! DejaVu, ~0.73x for the 1.36x-height display faces) while layout kept advancing
//! by the correct em-based advance: small ink, correct spacing, visible gaps.
//!
//! The expected numbers below are external ground truth measured with
//! `fontTools` on the bundled `assets/DejaVuSans.ttf`, never with the code under
//! test: `head.unitsPerEm` 2048, glyph `R` `hmtx` advance 1423, outline bounds
//! `(xMin, yMin, xMax, yMax) = (201, 0, 1364, 1493)`.

use crate::common::*;

/// `head.unitsPerEm` of the bundled `assets/DejaVuSans.ttf`.
const UPM: f32 = 2048.0;
/// `hmtx` advance of glyph `R` in font units.
const R_ADVANCE_UNITS: f32 = 1423.0;
/// `glyf` outline bounds of glyph `R` in font units: left and right ink edges.
const R_INK_LEFT_UNITS: f32 = 201.0;
const R_INK_RIGHT_UNITS: f32 = 1364.0;
/// `glyf` outline bounds of glyph `R` in font units: ink height above the baseline.
const R_INK_HEIGHT_UNITS: f32 = 1493.0;

const DEJAVU: &[&str] = &["DejaVu Sans"];

fn dejavu_font() -> megi_fonts::Font {
    fixture_db()
        .font(DEJAVU, 400, FontStyle::Normal, fontdb::Stretch::Normal)
        .expect("bundled DejaVu Sans resolves")
}

fn glyph_r() -> u32 {
    u32::from(dejavu_font().glyph_id('R').expect("DejaVu Sans has 'R'"))
}

/// One em of outline must measure `size_px`, so `R`'s ink box at `size_px` is
/// `(1364 - 201) / 2048 * size_px` wide and `1493 / 2048 * size_px` tall.
#[test]
fn rasterized_glyph_ink_follows_css_em_size() {
    let font = dejavu_font();
    let size_px = 128.0f32;
    let mask = font
        .rasterize_glyph(size_px, glyph_r())
        .expect("rasterize R at 128px");

    let expected_width = (R_INK_RIGHT_UNITS - R_INK_LEFT_UNITS) / UPM * size_px; // 72.69
    let expected_height = R_INK_HEIGHT_UNITS / UPM * size_px; // 93.31
    let width = mask.width as f32;
    let height = mask.height as f32;

    assert!(
        (width - expected_width).abs() <= 2.0,
        "R ink width at {size_px}px must be ~{expected_width:.1}px \
         ({:.3}em x {size_px}px), got {width}px (factor {:.3})",
        (R_INK_RIGHT_UNITS - R_INK_LEFT_UNITS) / UPM,
        width / expected_width
    );
    assert!(
        (height - expected_height).abs() <= 2.0,
        "R ink height at {size_px}px must be ~{expected_height:.1}px \
         ({:.3}em x {size_px}px), got {height}px (factor {:.3})",
        R_INK_HEIGHT_UNITS / UPM,
        height / expected_height
    );
    // The pen origin is the em box origin: ink starts `xMin` em right of it and
    // rises `yMax` em above the baseline, in the y-down mask frame.
    let expected_left = R_INK_LEFT_UNITS / UPM * size_px; // 12.56
    assert!(
        (mask.left - expected_left).abs() <= 1.0,
        "R ink left offset at {size_px}px must be ~{expected_left:.1}px, got {:.1}px",
        mask.left
    );
    let expected_top = -R_INK_HEIGHT_UNITS / UPM * size_px; // -93.31
    assert!(
        (mask.top - expected_top).abs() <= 1.0,
        "R ink top offset at {size_px}px must be ~{expected_top:.1}px, got {:.1}px",
        mask.top
    );
}

/// Advance and ink come from the same em scale: `GlyphMask::advance` must equal
/// `Font::glyph_advance` (layout's em-based advance) and the ink box must keep
/// the font's own ink/advance ratio. A mismatch here is what showed up as
/// correct-looking widths with hollow letter spacing ("R u s t").
#[test]
fn glyph_mask_advance_and_ink_share_the_em_scale() {
    let font = dejavu_font();
    let glyph_id = glyph_r();
    for size_px in [16.0f32, 80.0, 96.0, 128.0, 200.0] {
        let mask = font
            .rasterize_glyph(size_px, glyph_id)
            .expect("rasterize R");
        let layout_advance = font.glyph_advance(glyph_id, size_px).expect("advance");
        assert!(
            (mask.advance - layout_advance).abs() <= 0.01,
            "mask advance {:.3} must match layout advance {:.3} at {size_px}px",
            mask.advance,
            layout_advance
        );
        let expected_advance = R_ADVANCE_UNITS / UPM * size_px; // 0.6948em
        assert!(
            (mask.advance - expected_advance).abs() <= 0.05,
            "R advance at {size_px}px must be {expected_advance:.2}px, got {:.2}px",
            mask.advance
        );
        let ink_ratio = mask.width as f32 / mask.advance;
        let expected_ratio = (R_INK_RIGHT_UNITS - R_INK_LEFT_UNITS) / R_ADVANCE_UNITS;
        let expected_width = (R_INK_RIGHT_UNITS - R_INK_LEFT_UNITS) / UPM * size_px;
        assert!(
            (mask.width as f32 - expected_width).abs() <= 2.0,
            "R ink width at {size_px}px must be ~{expected_width:.1}px, got {}px",
            mask.width
        );
        // The mask width is whole pixels (ceil of the ink box) and ab_glyph's
        // quadratic outline approximation may add a pixel, so a two-pixel step is
        // the rounding floor at small sizes.
        let tolerance = 2.0 / mask.advance + 0.01;
        assert!(
            (ink_ratio - expected_ratio).abs() <= tolerance,
            "ink/advance ratio at {size_px}px must be {expected_ratio:.3} (+/-{tolerance:.3}), \
             got {ink_ratio:.3} (a smaller ratio means small ink with full-size advance)"
        );
    }
}

/// Cross-check the rasterizer against an independent outline parser
/// (`ttf-parser`), so the invariant holds for every printable glyph, not just
/// `R`: rasterized ink = outline bbox scaled by `size_px / upem`.
#[test]
fn every_glyph_ink_box_matches_its_outline_at_em_scale() {
    let font = dejavu_font();
    let face = ttf_parser::Face::parse(DEJAVU_SANS, 0).expect("ttf-parser accepts DejaVu");
    let upem = f32::from(face.units_per_em().max(1));
    let mut checked = 0;
    for ch in "RHOMWgbpqA0@%".chars() {
        let Some(gid) = face.glyph_index(ch) else {
            continue;
        };
        let Some(bbox) = face.glyph_bounding_box(gid) else {
            continue;
        };
        for size_px in [80.0f32, 128.0] {
            let mask = font
                .rasterize_glyph(size_px, u32::from(gid.0))
                .expect("rasterize visible glyph");
            let expected_width = f32::from(bbox.x_max - bbox.x_min) / upem * size_px;
            let expected_height = f32::from(bbox.y_max - bbox.y_min) / upem * size_px;
            assert!(
                (mask.width as f32 - expected_width).abs() <= 2.0,
                "'{ch}' ink width at {size_px}px must be ~{expected_width:.1}px, got {}px",
                mask.width
            );
            assert!(
                (mask.height as f32 - expected_height).abs() <= 2.0,
                "'{ch}' ink height at {size_px}px must be ~{expected_height:.1}px, got {}px",
                mask.height
            );
            checked += 1;
        }
    }
    assert!(
        checked >= 16,
        "expected to check every sample glyph, got {checked}"
    );
}
