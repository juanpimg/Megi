use super::Color;

/// One CSS `filter` function (Filter Effects 1 §3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FilterFunction {
    Blur(f32),

    Brightness(f32),

    Contrast(f32),

    Grayscale(f32),

    Invert(f32),

    Opacity(f32),

    Sepia(f32),

    Saturate(f32),
    /// `hue-rotate(<angle>)` in CSS degrees.
    HueRotate(f32),

    DropShadow {
        /// Horizontal offset in CSS px.
        offset_x: f32,
        /// Vertical offset in CSS px.
        offset_y: f32,
        /// Blur radius in CSS px (0 = hard edge).
        blur: f32,

        color: Color,
    },
}

/// CSS `mix-blend-mode` (Compositing and Blending 1 §5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MixBlendMode {
    #[default]
    Normal,

    Multiply,

    Screen,

    Overlay,

    Darken,

    Lighten,
}

impl MixBlendMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "normal" => Some(Self::Normal),
            "multiply" => Some(Self::Multiply),
            "screen" => Some(Self::Screen),
            "overlay" => Some(Self::Overlay),
            "darken" => Some(Self::Darken),
            "lighten" => Some(Self::Lighten),
            _ => None,
        }
    }
}

pub const MAX_FILTER_FUNCTIONS: usize = 16;

/// One computed `box-shadow` layer.
///
/// Lengths are resolved to CSS px at compute time; `blur`/`spread` are capped by
/// the painter (`MAX_SHADOW_BLUR` equivalent constants live in `paint`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxShadow {
    pub offset_x: f32,

    pub offset_y: f32,

    pub blur: f32,

    pub spread: f32,

    pub color: Color,

    pub inset: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextShadow {
    pub offset_x: f32,

    pub offset_y: f32,

    pub blur: f32,

    pub color: Color,
}
