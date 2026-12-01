//! Centring of auto-width tables (CSS 2.2 §10.3.3, WHATWG HTML §15.2).

use super::*;
use crate::box_tree::LayoutBox;
use megi_css::{Direction, Length};

/// Centres an auto-width table whose horizontal margins are both `auto`.
///
/// CSS 2.1 §10.3.3 resolves `width: auto` with auto margins to a full-width box, but the
/// table algorithm then replaces the width with the used table width. Browsers keep the
/// remaining space on the two `auto` margins (WHATWG HTML §15.2, `<center>`; the legacy
/// Google home page relies on it through `center > form > table`).
pub(super) fn center_auto_width_table(layout_box: &mut LayoutBox, fill_width: f32) {
    let Some(style) = layout_box.style.as_ref() else {
        return;
    };
    if style.width != Length::Auto
        || !matches!(style.margin.left, Length::Auto)
        || !matches!(style.margin.right, Length::Auto)
        || style.direction == Direction::Rtl
    {
        return;
    }
    let used_width = layout_box.dimensions.content.width
        + layout_box.dimensions.padding.left
        + layout_box.dimensions.padding.right
        + layout_box.dimensions.border.left
        + layout_box.dimensions.border.right;
    let extra = (fill_width - used_width).max(0.0);
    if extra <= 0.0 {
        return;
    }
    let left = extra / 2.0;
    let dx = left - layout_box.dimensions.margin.left;
    layout_box.dimensions.margin.left = left;
    layout_box.dimensions.margin.right = extra - left;
    if dx != 0.0 {
        translate_box(layout_box, dx, 0.0);
    }
}
