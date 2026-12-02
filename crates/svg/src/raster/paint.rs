use super::*;

pub(crate) enum PreparedPaint<'a> {
    Solid(Color),
    Gradient {
        spec: &'a GradientSpec,
        inverse: crate::transform::Transform,
    },
    Pattern {
        spec: &'a PatternSpec,
    },
}

pub(crate) fn prepare_paint<'a>(
    paint: Paint,
    gradients: &'a [GradientSpec],
    patterns: &'a [PatternSpec],
    shape_transform: crate::transform::Transform,
    bbox: (f32, f32, f32, f32),
    viewport: crate::transform::Transform,
) -> Option<PreparedPaint<'a>> {
    match paint {
        Paint::None => None,

        Paint::CurrentColor => Some(PreparedPaint::Solid(Color::BLACK)),
        Paint::Solid(color) => (color.a > 0).then_some(PreparedPaint::Solid(color)),
        Paint::Pattern(index) => patterns
            .get(index as usize)
            .filter(|pattern| pattern.usable())
            .map(|spec| PreparedPaint::Pattern { spec }),
        Paint::Gradient(index) => {
            let spec = gradients.get(index as usize)?;

            let matrix = viewport
                .then(shape_transform)
                .then(spec.parameter_to_user(bbox));
            let inverse = matrix.inverse()?;
            Some(PreparedPaint::Gradient { spec, inverse })
        }
    }
}
