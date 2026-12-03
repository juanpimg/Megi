//! Flexbox container keywords as CSSOM reports them (CSS Flexbox 1 §6/§7).

pub(super) fn flex_direction_css(direction: megi_css::FlexDirection) -> &'static str {
    use megi_css::FlexDirection;
    match direction {
        FlexDirection::Row => "row",
        FlexDirection::RowReverse => "row-reverse",
        FlexDirection::Column => "column",
        FlexDirection::ColumnReverse => "column-reverse",
    }
}

pub(super) fn flex_wrap_css(wrap: megi_css::FlexWrap) -> &'static str {
    use megi_css::FlexWrap;
    match wrap {
        FlexWrap::NoWrap => "nowrap",
        FlexWrap::Wrap => "wrap",
        FlexWrap::WrapReverse => "wrap-reverse",
    }
}

pub(super) fn justify_content_css(content: megi_css::JustifyContent) -> &'static str {
    use megi_css::JustifyContent;
    match content {
        JustifyContent::FlexStart => "flex-start",
        JustifyContent::FlexEnd => "flex-end",
        JustifyContent::Center => "center",
        JustifyContent::SpaceBetween => "space-between",
        JustifyContent::SpaceAround => "space-around",
        JustifyContent::SpaceEvenly => "space-evenly",
    }
}
