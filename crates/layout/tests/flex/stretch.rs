use super::*;

#[test]
fn stretch_does_not_override_an_explicit_cross_size() {
    // CSS Flexbox 1 §9.4 step 11 / §9.5: `align-self: stretch` only applies when the
    // item's cross size is `auto`. Wikipedia's tab underline is a 1px/2px box inside a
    // stretched flex line and used to be inflated to the whole line height (#1378).
    let first = item_style(Length::Px(50.0), Length::Px(20.0));
    let second = item_style(Length::Px(50.0), Length::Px(1.0));
    let case = layout_case(
        flex_container_style(Length::Px(300.0), Length::Px(80.0)),
        vec![first, second],
    );
    assert_eq!(case.item(0).dimensions.content.height, 20.0);
    assert_eq!(
        case.item(1).dimensions.content.height,
        1.0,
        "an explicit height is a definite cross size and must not be stretched"
    );
}

#[test]
fn stretch_does_not_override_an_explicit_cross_size_in_a_column() {
    let mut container = flex_container_style(Length::Px(300.0), Length::Px(80.0));
    container.flex_direction = FlexDirection::Column;
    let first = item_style(Length::Px(50.0), Length::Px(20.0));
    let second = item_style(Length::Px(1.0), Length::Px(20.0));
    let case = layout_case(container, vec![first, second]);
    assert_eq!(case.item(1).dimensions.content.width, 1.0);
}

#[test]
fn stretch_still_fills_items_with_an_auto_cross_size() {
    let first = item_style(Length::Px(50.0), Length::Px(20.0));
    let second = item_style(Length::Px(50.0), Length::Auto);
    let case = layout_case(
        flex_container_style(Length::Px(300.0), Length::Px(80.0)),
        vec![first, second],
    );
    assert_eq!(
        case.item(1).dimensions.content.height,
        80.0,
        "auto cross size stretches to the line"
    );
    assert_eq!(case.item(0).dimensions.content.height, 20.0);
}
