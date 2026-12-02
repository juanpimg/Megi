//! CSS gradient value types.

use super::{BackgroundPosition, Color, Length};

/// One color stop of a CSS gradient (CSS Images 3 §3.4).
#[derive(Clone, Debug, PartialEq)]
pub struct GradientStop {
    pub color: Color,

    pub position: Option<Length>,
}

/// Direction of a `linear-gradient()` (CSS Images 3 §3.1.1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LinearDirection {
    /// Angle in CSS degrees (`0deg` points up, `90deg` points right).
    Angle(f32),

    ToTop,

    ToRight,

    #[default]
    ToBottom,

    ToLeft,

    ToTopRight,

    ToTopLeft,

    ToBottomRight,

    ToBottomLeft,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinearGradient {
    pub direction: LinearDirection,
}

/// Shape of a `radial-gradient()` (CSS Images 3 §3.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadialShape {
    Circle,

    Ellipse,
}

/// Explicit size of a `radial-gradient()` (CSS Images 3 §3.2.1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RadialExtent {
    ClosestSide,

    ClosestCorner,

    FarthestSide,

    FarthestCorner,
    /// Explicit radii in CSS px: `(rx, ry)`; circles use `rx == ry`.
    Explicit(f32, f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct RadialGradient {
    pub shape: Option<RadialShape>,

    pub extent: Option<RadialExtent>,

    pub position: BackgroundPosition,
}

/// Parsed `conic-gradient()` geometry (CSS Images 3 §3.3).
#[derive(Clone, Debug, PartialEq)]
pub struct ConicGradient {
    /// Starting angle in CSS degrees (`from <angle>`; initial `0deg`, pointing up).
    pub from_angle: f32,

    pub position: BackgroundPosition,
}

/// Color interpolation space used between gradient stops (CSS Images 4 §12).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InterpolationSpace {
    #[default]
    Srgb,

    SrgbLinear,

    Oklab,
}

/// One parsed CSS gradient (`linear-gradient`, `radial-gradient`,
/// `conic-gradient` or their `repeating-` variants).
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub kind: GradientKind,

    pub repeating: bool,
    /// Color stops, at most [`MAX_GRADIENT_STOPS`] (CSS Images 3 §3.4).
    pub stops: Vec<GradientStop>,

    pub hints: Vec<Option<Length>>,

    pub interpolation: InterpolationSpace,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GradientKind {
    Linear(LinearGradient),

    Radial(RadialGradient),

    Conic(ConicGradient),
}

pub const MAX_GRADIENT_STOPS: usize = 64;

pub const MAX_GRADIENTS: usize = 256;
