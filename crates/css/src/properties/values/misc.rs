/// Computed `container-type` (CSS Containment 3 §3.1).
///
/// MVP: only size containment is exposed (`normal`, `inline-size`, `size`); `style` and
/// `scroll-state` queries are documented as unsupported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ContainerType {
    #[default]
    Normal,

    InlineSize,

    Size,
}

impl ContainerType {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "normal" => Some(Self::Normal),
            "inline-size" => Some(Self::InlineSize),
            "size" => Some(Self::Size),
            _ => None,
        }
    }

    pub fn is_inline_queryable(self) -> bool {
        !matches!(self, Self::Normal)
    }

    pub fn is_block_queryable(self) -> bool {
        matches!(self, Self::Size)
    }
}

/// Computed `aspect-ratio` (CSS Box Sizing 4 §5).
///
/// `ratio` is `width / height`; `auto` keeps the replaced element's intrinsic
/// ratio when one exists (the layout engine consumes this field).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AspectRatio {
    pub auto: bool,

    pub ratio: f32,
}

/// Computed `object-fit` for replaced elements (CSS Images 3 §5.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ObjectFit {
    #[default]
    Fill,

    Contain,

    Cover,

    None,

    ScaleDown,
}

impl ObjectFit {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "fill" => Some(Self::Fill),
            "contain" => Some(Self::Contain),
            "cover" => Some(Self::Cover),
            "none" => Some(Self::None),
            "scale-down" => Some(Self::ScaleDown),
            _ => None,
        }
    }
}
