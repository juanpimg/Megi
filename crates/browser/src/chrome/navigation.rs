use megi_webview::layout::Rect;

use super::drawing::*;
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavigationButtons {
    pub back: Rect,

    pub forward: Rect,

    pub reload: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationButton {
    Back,

    Forward,

    Reload,
}

pub fn navigation_buttons(_width: f32) -> NavigationButtons {
    let y = TAB_STRIP_HEIGHT + 4.0;
    let step = NAV_BUTTON_SIZE + NAV_BUTTON_GAP;
    NavigationButtons {
        back: Rect::new(4.0, y, NAV_BUTTON_SIZE, NAV_BUTTON_SIZE),
        forward: Rect::new(4.0 + step, y, NAV_BUTTON_SIZE, NAV_BUTTON_SIZE),
        reload: Rect::new(4.0 + 2.0 * step, y, NAV_BUTTON_SIZE, NAV_BUTTON_SIZE),
    }
}

/// Navigation buttons laid out inside the dark shell's single top bar.
///
/// CSS Grid/Flexbox are not involved: the shell is a fixed, deterministic bar,
/// so the controls share one row centred in `top_css` (docs/UI-TARGET.md).
pub fn navigation_buttons_in_top_bar(_width: f32, top_css: f32, margin: f32) -> NavigationButtons {
    let size = if top_css >= 60.0 { 26.0 } else { 20.0 };
    let y = ((top_css - size) * 0.5).max(2.0);
    let step = size + 4.0;
    let x0 = margin + 96.0;
    NavigationButtons {
        back: Rect::new(x0, y, size, size),
        forward: Rect::new(x0 + step, y, size, size),
        reload: Rect::new(x0 + 2.0 * step, y, size, size),
    }
}

pub fn navigation_button_at(
    buttons: &NavigationButtons,
    x: f32,
    y: f32,
    can_go_back: bool,
    can_go_forward: bool,
) -> Option<NavigationButton> {
    if can_go_back && contains(buttons.back, x, y) {
        return Some(NavigationButton::Back);
    }
    if can_go_forward && contains(buttons.forward, x, y) {
        return Some(NavigationButton::Forward);
    }
    if contains(buttons.reload, x, y) {
        return Some(NavigationButton::Reload);
    }
    None
}

pub fn navigation_buttons_width() -> f32 {
    3.0 * NAV_BUTTON_SIZE + 2.0 * NAV_BUTTON_GAP + 6.0
}
