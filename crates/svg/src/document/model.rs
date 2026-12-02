use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FillRule {
    #[default]
    NonZero,

    EvenOdd,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LineCap {
    #[default]
    Butt,

    Round,

    Square,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LineJoin {
    #[default]
    Miter,

    Round,

    Bevel,
}

#[derive(Clone, Debug)]
pub(crate) struct Shape {
    pub subpaths: Vec<SubPath>,

    pub fill: Paint,

    pub fill_opacity: f32,

    pub stroke: Paint,

    pub stroke_opacity: f32,

    pub stroke_width: f32,

    pub linecap: LineCap,

    pub linejoin: LineJoin,

    pub miter_limit: f32,

    pub fill_rule: FillRule,

    pub opacity: f32,

    pub transform: Transform,

    pub bbox: (f32, f32, f32, f32),

    pub clip: Vec<EffectRef>,

    pub mask: Vec<EffectRef>,

    pub filter: Option<EffectRef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Alignment {
    pub(crate) x: u8,
    pub(crate) y: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PreserveAspectRatio {
    pub(crate) alignment: Alignment,
    pub(crate) slice: bool,
    pub(crate) none: bool,
}

impl Default for PreserveAspectRatio {
    fn default() -> Self {
        Self {
            alignment: Alignment { x: 1, y: 1 },
            slice: false,
            none: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ViewBox {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum RegionLength {
    Number(f32),

    Percent(f32),
}

impl RegionLength {
    pub(crate) fn parse(raw: Option<&str>, default: Self) -> Self {
        let Some(raw) = raw else {
            return default;
        };
        let value = raw.trim();
        if let Some(fraction) = value.strip_suffix('%')
            && let Ok(percent) = fraction.trim().parse::<f32>()
            && percent.is_finite()
        {
            return Self::Percent(percent / 100.0);
        }
        match value.parse::<f32>() {
            Ok(number) if number.is_finite() => Self::Number(number),
            _ => default,
        }
    }

    pub(crate) fn resolve(self, base: f32) -> f32 {
        match self {
            Self::Number(value) => value,
            Self::Percent(fraction) => fraction * base,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EffectRef {
    pub index: u32,

    pub units: Units,

    pub bbox: (f32, f32, f32, f32),

    pub transform: Transform,
}

#[derive(Clone, Debug)]
pub(crate) struct ClipPathSpec {
    pub units: Units,

    pub fill_rule: FillRule,
    pub shapes: Vec<Shape>,
}

#[derive(Clone, Debug)]
pub(crate) struct MaskSpec {
    pub mask_units: Units,
    pub content_units: Units,
    pub x: RegionLength,
    pub y: RegionLength,
    pub width: RegionLength,
    pub height: RegionLength,
    pub shapes: Vec<Shape>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FilterInput {
    SourceGraphic,
    SourceAlpha,
    Previous,
    Named(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CompositeOperator {
    Over,
    In,
    Out,
    Atop,
    Arithmetic([f32; 4]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlendMode {
    Normal,
    Multiply,
    Screen,
    Darken,
    Lighten,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ColorMatrixKind {
    Matrix([f32; 20]),
    Saturate(f32),
    HueRotate(f32),
    LuminanceToAlpha,
}

#[derive(Clone, Debug)]
pub(crate) enum FilterPrimitive {
    GaussianBlur {
        std_deviation: f32,
        input: FilterInput,
        result: Option<String>,
    },
    Offset {
        dx: f32,
        dy: f32,
        input: FilterInput,
        result: Option<String>,
    },
    Flood {
        color: Color,
        opacity: f32,
        result: Option<String>,
    },
    ColorMatrix {
        kind: ColorMatrixKind,
        input: FilterInput,
        result: Option<String>,
    },
    Blend {
        mode: BlendMode,
        input: FilterInput,
        input2: FilterInput,
        result: Option<String>,
    },
    Merge {
        inputs: Vec<FilterInput>,
        result: Option<String>,
    },
    Composite {
        operator: CompositeOperator,
        input: FilterInput,
        input2: FilterInput,
        result: Option<String>,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct FilterSpec {
    pub filter_units: Units,
    pub x: RegionLength,
    pub y: RegionLength,
    pub width: RegionLength,
    pub height: RegionLength,
    pub primitives: Vec<FilterPrimitive>,
}

pub(crate) const MAX_EFFECT_SHAPES: usize = 4096;
pub(crate) const MAX_SMIL_ELEMENTS: usize = 1024;
pub(crate) const MAX_SMIL_LIST_ENTRIES: usize = 1024;
pub(crate) const MAX_FILTER_PRIMITIVES: usize = 16;
pub(crate) const MAX_BLUR_RADIUS: u32 = 64;

/// A parsed SVG document ready for rasterization.
#[derive(Clone, Debug, Default)]
pub(crate) struct Document {
    /// Intrinsic width in CSS pixels.
    pub width: f32,
    /// Intrinsic height in CSS pixels.
    pub height: f32,
    pub(crate) view_box: Option<ViewBox>,
    pub(crate) preserve: PreserveAspectRatio,

    pub shapes: Vec<Shape>,

    pub gradients: Vec<GradientSpec>,

    pub patterns: Vec<PatternSpec>,

    pub texts: Vec<TextSpec>,

    pub clip_paths: Vec<ClipPathSpec>,

    pub masks: Vec<MaskSpec>,

    pub filters: Vec<FilterSpec>,
}

impl Document {
    pub(crate) fn shapes(&self) -> &[Shape] {
        &self.shapes
    }

    pub(crate) fn gradients(&self) -> &[GradientSpec] {
        &self.gradients
    }

    pub(crate) fn patterns(&self) -> &[PatternSpec] {
        &self.patterns
    }

    pub(crate) fn texts(&self) -> &[TextSpec] {
        &self.texts
    }
}

impl Document {
    pub fn viewport_transform(&self, width: u32, height: u32) -> Transform {
        let (viewport_w, viewport_h) = (width as f32, height as f32);
        let Some(view) = self.view_box else {
            return Transform::IDENTITY;
        };
        if view.width <= 0.0 || view.height <= 0.0 {
            return Transform::IDENTITY;
        }
        let sx = viewport_w / view.width;
        let sy = viewport_h / view.height;
        if self.preserve.none {
            return Transform::scale(sx, sy).then(Transform::translate(-view.x, -view.y));
        }
        let scale = if self.preserve.slice {
            sx.max(sy)
        } else {
            sx.min(sy)
        };
        let tx = -view.x * scale
            + (viewport_w - view.width * scale) * (f32::from(self.preserve.alignment.x) / 2.0);
        let ty = -view.y * scale
            + (viewport_h - view.height * scale) * (f32::from(self.preserve.alignment.y) / 2.0);
        Transform {
            a: scale,
            d: scale,
            e: tx,
            f: ty,
            ..Transform::IDENTITY
        }
    }
}
