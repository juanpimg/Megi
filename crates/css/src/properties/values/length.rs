//! CSS `<length>` value types and their parsers.

/// CSS Length dimension.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Length {
    Px(f32),
    Percent(f32),
    Auto,
}

fn scaled_px(raw: &str, mul: f32, div: f32) -> Option<Length> {
    let value: f32 = raw.trim().parse().ok()?;
    if !value.is_finite() || value.abs() > crate::calc::MAX_LENGTH_MAGNITUDE {
        return None;
    }
    let px = value * mul / div;
    (px.is_finite() && px.abs() <= crate::calc::MAX_LENGTH_MAGNITUDE).then_some(Length::Px(px))
}

/// Longest unit first so `rem` wins over `em`, `vmin` over `in`, and `mm` over `m`.
pub(crate) const LENGTH_UNITS: [&str; 25] = [
    "vmin", "vmax", "dvh", "svh", "lvh", "dvw", "svw", "lvw", "rlh", "rem", "cap", "ch", "cm",
    "em", "ex", "ic", "in", "lh", "mm", "pc", "pt", "px", "q", "vh", "vw",
];

/// Returns the px value of one unit, per CSS Values 4 §5.1–§5.2 (#2325).
///
/// Font-relative units are approximated from the font size (`ch`/`ex` = 0.5em,
/// `cap` = 0.7em, `lh` = 1.2em) because the headless engine has no font metrics at
/// parse time; container-query units (`cqw`…) need a container context and stay
/// unsupported. `dvh`/`svh`/`lvh` share the static viewport.
pub(crate) fn unit_factor(
    unit: &str,
    font_size: f32,
    root_font_size: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> Option<f32> {
    Some(match unit {
        "px" => 1.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "q" => 96.0 / 101.6,
        "em" => font_size,
        "rem" => root_font_size,
        "ex" | "ch" => font_size * 0.5,
        "cap" => font_size * 0.7,
        "ic" => font_size,
        "lh" => font_size * 1.2,
        "rlh" => root_font_size * 1.2,
        "vw" | "dvw" | "svw" | "lvw" => viewport_width / 100.0,
        "vh" | "dvh" | "svh" | "lvh" => viewport_height / 100.0,
        "vmin" => viewport_width.min(viewport_height) / 100.0,
        "vmax" => viewport_width.max(viewport_height) / 100.0,
        _ => return None,
    })
}

impl Length {
    pub const ZERO: Self = Self::Px(0.0);

    pub fn parse(s: &str, font_size: f32, root_font_size: f32) -> Option<Self> {
        let s = s.trim().to_ascii_lowercase();
        // CSS Values 4 §11: calc()/min()/max()/clamp() are <length> math functions.
        if ["calc(", "min(", "max(", "clamp("]
            .iter()
            .any(|prefix| s.starts_with(prefix))
        {
            return crate::calc::evaluate_length(s.as_str(), font_size, root_font_size);
        }
        if s == "auto" {
            return Some(Self::Auto);
        }
        if s == "0" {
            return Some(Self::Px(0.0));
        }
        // Non-finite numbers (`1e400` parses as `inf`) are invalid CSS values: accept them
        // would poison percentage resolution (`0 * inf / 100 = NaN`) and the layout math.
        // CSS Values 4 §5.1–§5.2 (#2325): absolute, font-relative and viewport units.
        // #1927: viewport units must be accepted standalone, not only inside calc();
        // calc.rs resolves them against the same thread-local viewport set by the
        // render pipeline. The table is longest-first, so `rem` wins over `em`.
        let (vw, vh) = crate::calc::viewport();
        if let Some(unit) = LENGTH_UNITS.iter().find(|unit| s.ends_with(**unit)) {
            let value = &s[..s.len() - unit.len()];
            if let Some(factor) = unit_factor(unit, font_size, root_font_size, vw, vh) {
                return scaled_px(value, factor, 1.0);
            }
        }
        if let Some(val) = s.strip_suffix('%') {
            let pct: f32 = val.trim().parse().ok()?;
            if !pct.is_finite() || pct.abs() > crate::calc::MAX_LENGTH_MAGNITUDE {
                return None;
            }
            return Some(Self::Percent(pct));
        }

        // Raw number without unit: only 0 is valid per CSS Values 3/4.
        if let Ok(px) = s.parse::<f32>() {
            if px == 0.0 {
                return Some(Self::Px(0.0));
            }
            return None;
        }

        None
    }
}

/// Mixed `calc()` side values (`percentage + absolute length`) for properties that
/// accept a `<length-percentage>`.
///
/// `Length` itself intentionally stays `Px`/`Percent`/`Auto` (paint/render match it
/// exhaustively); when a declaration computes to a *mixed* `calc()` value the plain
/// `Length` stores the absolute component as a fallback and the full value is kept
/// here. Layout resolves `percent * basis / 100 + px` (percentage part is `0` when the
/// axis basis is indefinite, documented approximation).
///
/// Limitations: `font-size` only accepts absolute lengths (mixed `calc()` there stays
/// invalid); grid track sizes (`grid-template-*`/`minmax()`) still take pure lengths;
/// `background-position`/`background-size`/`border-radius` are computed here but the
/// paint crate keeps consuming the plain `Length` fields, so mixed calc there is parsed
/// and stored but not yet painted (documented, paint out of this task's scope).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CalcLengths {
    pub width: Option<crate::calc::CalcValue>,
    pub height: Option<crate::calc::CalcValue>,
    pub min_width: Option<crate::calc::CalcValue>,
    pub max_width: Option<crate::calc::CalcValue>,
    pub min_height: Option<crate::calc::CalcValue>,
    pub max_height: Option<crate::calc::CalcValue>,
    pub margin_top: Option<crate::calc::CalcValue>,
    pub margin_right: Option<crate::calc::CalcValue>,
    pub margin_bottom: Option<crate::calc::CalcValue>,
    pub margin_left: Option<crate::calc::CalcValue>,
    pub padding_top: Option<crate::calc::CalcValue>,
    pub padding_right: Option<crate::calc::CalcValue>,
    pub padding_bottom: Option<crate::calc::CalcValue>,
    pub padding_left: Option<crate::calc::CalcValue>,
    pub top: Option<crate::calc::CalcValue>,
    pub right: Option<crate::calc::CalcValue>,
    pub bottom: Option<crate::calc::CalcValue>,
    pub left: Option<crate::calc::CalcValue>,
    pub row_gap: Option<crate::calc::CalcValue>,
    pub column_gap: Option<crate::calc::CalcValue>,
    /// First background layer `background-position` x/y components.
    pub background_position_x: Option<crate::calc::CalcValue>,
    pub background_position_y: Option<crate::calc::CalcValue>,
    /// First background layer `background-size` width/height components.
    pub background_size_width: Option<crate::calc::CalcValue>,
    pub background_size_height: Option<crate::calc::CalcValue>,
    /// `border-radius` corners as `[tl_x, tl_y, tr_x, tr_y, br_x, br_y, bl_x, bl_y]`.
    pub border_radius: Option<[crate::calc::CalcValue; 8]>,
}
