
#![allow(dead_code)]

use rune::tok::{self, motion, space, type_};
use rune::{Color, Spring, oklch, oklcha};

use std::sync::atomic::{AtomicU8, Ordering};

static THEME: AtomicU8 = AtomicU8::new(0);

pub fn set_theme(mode: ThemeMode) {
    THEME.store(u8::from(mode == ThemeMode::Light), Ordering::Relaxed);
}

#[cfg(test)]
pub(crate) fn with_theme<T>(mode: ThemeMode, body: impl FnOnce() -> T) -> T {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let previous = theme();
    set_theme(mode);
    let out = body();
    set_theme(previous);
    out
}

pub fn theme() -> ThemeMode {
    if THEME.load(Ordering::Relaxed) == 1 {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    }
}

fn pick(dark: Color, light: Color) -> Color {
    if theme() == ThemeMode::Light {
        light
    } else {
        dark
    }
}

pub const TEXT_TAB: rune::tok::TextStyle = rune::tok::TextStyle::new(13.0, 500.0);
pub const TEXT_ADDRESS: rune::tok::TextStyle = rune::tok::TextStyle::new(14.0, 400.0);
pub const TEXT_STATUS: rune::tok::TextStyle = rune::tok::TextStyle::new(12.0, 500.0);
pub const TEXT_MENU: rune::tok::TextStyle = rune::tok::TextStyle::new(13.0, 400.0);

pub fn chrome() -> Color {
    pick(oklch(0.24, 0.006, 265.0), oklch(0.93, 0.004, 265.0))
}

pub fn chrome_dark() -> Color {
    pick(oklch(0.20, 0.006, 265.0), oklch(0.89, 0.004, 265.0))
}

pub fn panel() -> Color {
    pick(oklch(0.22, 0.006, 265.0), oklch(0.98, 0.002, 265.0))
}

pub fn hover() -> Color {
    pick(oklcha(1.0, 0.0, 0.0, 0.07), oklcha(0.0, 0.0, 0.0, 0.06))
}

pub fn muted() -> Color {
    pick(oklch(0.68, 0.008, 265.0), oklch(0.42, 0.008, 265.0))
}

pub fn muted_dim() -> Color {
    pick(
        oklcha(0.80, 0.008, 265.0, 0.62),
        oklcha(0.26, 0.008, 265.0, 0.86),
    )
}

pub fn accent() -> Color {
    oklch(0.62, 0.16, 275.0)
}

pub fn error_bg() -> Color {
    pick(oklch(0.32, 0.11, 25.0), oklch(0.58, 0.16, 25.0))
}

pub fn success() -> Color {
    pick(oklch(0.72, 0.14, 155.0), oklch(0.48, 0.14, 155.0))
}

pub fn warning() -> Color {
    pick(oklch(0.78, 0.16, 75.0), oklch(0.55, 0.15, 75.0))
}

pub fn border() -> Color {
    pick(oklcha(1.0, 0.0, 0.0, 0.09), oklcha(0.0, 0.0, 0.0, 0.32))
}

pub fn panel_shadow() -> Color {
    pick(oklcha(0.0, 0.0, 0.0, 0.45), oklcha(0.0, 0.0, 0.0, 0.16))
}

pub fn focus_ring() -> Color {
    oklch(0.62, 0.16, 275.0)
}

pub fn page_bg() -> Color {
    pick(oklch(0.30, 0.005, 265.0), oklch(0.82, 0.004, 265.0))
}

pub fn scrollbar_track() -> Color {
    pick(oklcha(1.0, 0.0, 0.0, 0.06), oklcha(0.0, 0.0, 0.0, 0.05))
}

pub fn scrollbar_thumb() -> Color {
    pick(oklcha(1.0, 0.0, 0.0, 0.32), oklcha(0.0, 0.0, 0.0, 0.28))
}

pub const SPACING_XS: f32 = space::S1; 
pub const SPACING_SM: f32 = space::S2; 
pub const SPACING_MD: f32 = space::S3; 
pub const SPACING_XL: f32 = space::S6; 

pub const SPACING_LG: f32 = 16.0;
pub const SPACING_XXL: f32 = 32.0;

pub const TOOLBAR_PX: f32 = 14.0;

pub const TOOLBAR_GAP: f32 = 10.0;

pub const TAB_GAP: f32 = 6.0;

pub const TAB_PX: f32 = 10.0;

pub const TAB_ICON_GAP: f32 = 6.0;

pub const LOADING_BAR_H: f32 = 2.0;

pub const RADIUS_INPUT: f32 = 10.0;

pub const TAB_ICON: f32 = 16.0;

pub const TAB_H: f32 = 28.0;

pub const RADIUS_SM: f32 = tok::radius::SM; 
pub const RADIUS_MD: f32 = tok::radius::MD; 
pub const RADIUS_LG: f32 = tok::radius::LG; 
pub const RADIUS_PILL: f32 = 999.0;

pub const RADIUS_XS: f32 = 4.0;

pub const FONT_BODY: rune::tok::TextStyle = type_::BODY;
pub const FONT_LABEL: rune::tok::TextStyle = type_::LABEL;
pub const FONT_SECTION: rune::tok::TextStyle = type_::SECTION;
pub const FONT_TITLE: rune::tok::TextStyle = type_::TITLE;

pub const FONT_SIZE_XS: f32 = 11.0;
pub const FONT_SIZE_SM: f32 = 13.0;
pub const FONT_SIZE_MD: f32 = 14.0;
pub const FONT_SIZE_LG: f32 = 16.0;
pub const FONT_SIZE_XL: f32 = 20.0;
pub const FONT_SIZE_TITLE: f32 = 24.0;

pub const MOTION_SNAPPY: Spring = motion::SNAP;
pub const MOTION_SMOOTH: Spring = motion::GLIDE;
pub const MOTION_INSTANT: Spring = motion::INSTANT;
pub const MOTION_REDUCED: Spring = motion::INSTANT;

pub const TOOLBAR_H: f32 = 48.0;
pub const TAB_STRIP_H: f32 = 36.0;
pub const ADDRESS_BAR_H: f32 = 32.0;
pub const TOOL_BUTTON_SIZE: f32 = 30.0;
pub const TAB_CLOSE_SIZE: f32 = 24.0;
pub const STATUS_PILL_MAX_W_OFFSET: f32 = 40.0;
pub const STATUS_PILL_MIN_W: f32 = 80.0;
pub const SCROLLBAR_W: f32 = 6.0;
pub const CONTEXT_MENU_W: f32 = 220.0;

pub const SHADOW_SM_BLUR: f32 = 4.0;
pub const SHADOW_SM_SPREAD: f32 = 12.0;
pub const SHADOW_MD_BLUR: f32 = 8.0;
pub const SHADOW_MD_SPREAD: f32 = 24.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn the_palette_follows_the_selected_theme() {
        let dark = with_theme(ThemeMode::Dark, chrome);
        let light = with_theme(ThemeMode::Light, chrome);
        assert_ne!(dark, light, "the two palettes must differ");
        assert_eq!(theme(), ThemeMode::Dark, "the switch is restored");
    }

    #[test]
    fn light_borders_flip_towards_black() {
        let light = with_theme(ThemeMode::Light, border);
        let dark = with_theme(ThemeMode::Dark, border);
        assert_ne!(light, dark);
    }
}
