//! Design tokens for the Rune browser shell.
//!
//! Single source of truth for colour, space, radius, type and motion. Reuses
//! `rune::tok` where it already provides a value, and only defines Megi-specific
//! tokens where the framework has none (e.g. the browser chrome palette).
// The tokens land with the polish plan; the view still paints with the old
// constants, so the unused warnings are expected until each one is wired.
#![allow(dead_code)]

use rune::tok::{self, motion, space, type_};
use rune::{Color, Spring, oklch, oklcha};

// ---------------------------------------------------------------------------
// Colours (dark theme; light theme is a future variant)
// ---------------------------------------------------------------------------

/// Main chrome background (toolbar, tab strip).
pub fn chrome() -> Color {
    oklch(0.24, 0.006, 265.0)
}
/// Darker chrome (address bar, tab strip background).
pub fn chrome_dark() -> Color {
    oklch(0.20, 0.006, 265.0)
}
/// Panel / card surface.
pub fn panel() -> Color {
    oklch(0.22, 0.006, 265.0)
}
/// Hover overlay (linear-light alpha).
pub fn hover() -> Color {
    oklcha(1.0, 0.0, 0.0, 0.07)
}
/// Muted text.
pub fn muted() -> Color {
    oklch(0.68, 0.008, 265.0)
}
/// Muted text, dimmed (disabled controls).
pub fn muted_dim() -> Color {
    oklcha(0.68, 0.008, 265.0, 0.35)
}
/// Accent (focus, active tab, loading).
pub fn accent() -> Color {
    oklch(0.62, 0.16, 275.0)
}
/// Error banner background.
pub fn error_bg() -> Color {
    oklch(0.32, 0.11, 25.0)
}
/// Success (secure connection).
pub fn success() -> Color {
    oklch(0.72, 0.14, 155.0)
}
/// Warning (insecure connection).
pub fn warning() -> Color {
    oklch(0.78, 0.16, 75.0)
}
/// Border / separator.
pub fn border() -> Color {
    oklcha(1.0, 0.0, 0.0, 0.07)
}
/// Focus ring.
pub fn focus_ring() -> Color {
    oklch(0.62, 0.16, 275.0)
}
/// Page background behind the rendered page.
pub fn page_bg() -> Color {
    oklch(0.30, 0.005, 265.0)
}
/// Scrollbar track.
pub fn scrollbar_track() -> Color {
    oklcha(1.0, 0.0, 0.0, 0.06)
}
/// Scrollbar thumb.
pub fn scrollbar_thumb() -> Color {
    oklcha(1.0, 0.0, 0.0, 0.32)
}

// ---------------------------------------------------------------------------
// Spacing (reuses rune::tok::space)
// ---------------------------------------------------------------------------

pub const SPACING_XS: f32 = space::S1; // 4
pub const SPACING_SM: f32 = space::S2; // 8
pub const SPACING_MD: f32 = space::S3; // 12
pub const SPACING_XL: f32 = space::S6; // 24

// Megi-specific spacing not in rune::tok::space.
pub const SPACING_LG: f32 = 16.0;
pub const SPACING_XXL: f32 = 32.0;
/// Horizontal padding of the toolbar row.
pub const TOOLBAR_PX: f32 = 14.0;
/// Gap between toolbar controls.
pub const TOOLBAR_GAP: f32 = 10.0;
/// Gap between elements inside the tab strip.
pub const TAB_GAP: f32 = 6.0;
/// Horizontal padding of the tab strip and of a tab's label row.
pub const TAB_PX: f32 = 10.0;
/// Gap between a tab's icon and its title.
pub const TAB_ICON_GAP: f32 = 6.0;
/// Height of the loading bar under the toolbar.
pub const LOADING_BAR_H: f32 = 2.0;
/// Radius of the address bar input.
pub const RADIUS_INPUT: f32 = 10.0;
/// Favicon side in the tab strip, in points.
pub const TAB_ICON: f32 = 16.0;
/// Height of a single tab.
pub const TAB_H: f32 = 28.0;

// ---------------------------------------------------------------------------
// Radii (reuses rune::tok::radius)
// ---------------------------------------------------------------------------

pub const RADIUS_SM: f32 = tok::radius::SM; // 6
pub const RADIUS_MD: f32 = tok::radius::MD; // 8
pub const RADIUS_LG: f32 = tok::radius::LG; // 12
pub const RADIUS_PILL: f32 = 999.0;

// Megi-specific.
pub const RADIUS_XS: f32 = 4.0;

// ---------------------------------------------------------------------------
// Typography (reuses rune::tok::type_)
// ---------------------------------------------------------------------------

pub const FONT_BODY: rune::tok::TextStyle = type_::BODY;
pub const FONT_LABEL: rune::tok::TextStyle = type_::LABEL;
pub const FONT_SECTION: rune::tok::TextStyle = type_::SECTION;
pub const FONT_TITLE: rune::tok::TextStyle = type_::TITLE;

// Megi-specific sizes.
pub const FONT_SIZE_XS: f32 = 11.0;
pub const FONT_SIZE_SM: f32 = 13.0;
pub const FONT_SIZE_MD: f32 = 14.0;
pub const FONT_SIZE_LG: f32 = 16.0;
pub const FONT_SIZE_XL: f32 = 20.0;
pub const FONT_SIZE_TITLE: f32 = 24.0;

// ---------------------------------------------------------------------------
// Motion (reuses rune::tok::motion)
// ---------------------------------------------------------------------------

pub const MOTION_SNAPPY: Spring = motion::SNAP;
pub const MOTION_SMOOTH: Spring = motion::GLIDE;
pub const MOTION_INSTANT: Spring = motion::INSTANT;
pub const MOTION_REDUCED: Spring = motion::INSTANT;

// ---------------------------------------------------------------------------
// Component sizes
// ---------------------------------------------------------------------------

pub const TOOLBAR_H: f32 = 48.0;
pub const TAB_STRIP_H: f32 = 36.0;
pub const ADDRESS_BAR_H: f32 = 32.0;
pub const TOOL_BUTTON_SIZE: f32 = 30.0;
pub const TAB_CLOSE_SIZE: f32 = 16.0;
pub const STATUS_PILL_MAX_W_OFFSET: f32 = 40.0;
pub const STATUS_PILL_MIN_W: f32 = 80.0;
pub const SCROLLBAR_W: f32 = 6.0;
pub const CONTEXT_MENU_W: f32 = 220.0;

// ---------------------------------------------------------------------------
// Shadows
// ---------------------------------------------------------------------------

pub const SHADOW_SM_BLUR: f32 = 4.0;
pub const SHADOW_SM_SPREAD: f32 = 12.0;
pub const SHADOW_MD_BLUR: f32 = 8.0;
pub const SHADOW_MD_SPREAD: f32 = 24.0;

// ---------------------------------------------------------------------------
// Theme mode
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}
