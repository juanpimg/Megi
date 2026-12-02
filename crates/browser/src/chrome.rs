//! Browser chrome over the page: tab strip, address bar and floating menus.
//!
//! One accent drives focus/loading/active-tab affordances; surfaces use `paint`'s
//! rounded-rect primitives and the pill splits scheme/authority/path. Painting is
//! pure (`Pixmap` in, pixels out), deterministic and dependency-free.
//! The chrome is an **overlay**: the page keeps its viewport, the top
//! [`CHROME_HEIGHT`] CSS pixels are occluded and clicks there go to the shell.
//! Geometry is CSS pixels, scaled at paint time; `--chrome` includes it in
//! headless screenshots.
//!
//! Limits: no autocomplete UI, no favicon fetching in the painter, no native
//! menus, URL-only address edits, no tab drag/reorder. Feature submodules own
//! layout/hit-testing/painting; this file keeps tokens, [`ChromeView`] and the
//! two entry points, re-exporting the stable `crate::chrome::*` API.

use megi_webview::layout::Rect;
use megi_webview::paint::{Color, Pixmap};

mod address_bar;
mod address_bar_paint;
mod drawing;
mod dropdown;
mod icons;
mod menus;
mod native_widgets;
mod navigation;
mod rail;
mod shell;
mod status_bar;
mod tab_strip;
pub mod tokens;

#[cfg(test)]
mod tests;

use address_bar_paint::{paint_address_bar, paint_history_button};
use dropdown::paint_dropdown;
use menus::paint_context_menu;
use menus::paint_history_menu;
use shell::paint_navigation_buttons;
use status_bar::paint_status_bar;
use tab_strip::{paint_overflow_menu, paint_tab_strip};

pub use address_bar::{
    AddressBar, address_bar_rect, history_button_hit, history_button_rect, resolve_address,
};
pub use address_bar_paint::compact;
pub use address_bar_paint::compact::{
    MIN_HIT_TARGET_CSS, PEEK_ANIMATION_MS, band_css_height, band_pixels, peek_labels_visible,
    peek_width_css,
};
pub use drawing::{mask_page_corner_0rgb, mask_page_corner_pixmap};
pub use dropdown::{
    DropdownItem, DropdownList, DropdownState, dropdown_items, dropdown_layout,
    dropdown_layout_items,
};
pub use icons::{Icon, IconAtlas};
pub use menus::{
    ContextMenu, ContextMenuItem, ContextMenuLayout, HistoryMenuLayout, MenuAction,
    context_menu_hit, context_menu_layout, draw_downloads_panel, draw_save_as_dialog,
    history_menu_hit, history_menu_layout,
};
pub use navigation::{
    NavigationButton, NavigationButtons, navigation_button_at, navigation_buttons,
    navigation_buttons_in_top_bar, navigation_buttons_width,
};
pub use rail::{
    RailHit, RailLayout, RailTabRect, RailView, ShellTabA11y, draw_rail, draw_rail_over_pixmap,
    layout_rail, paint_rail, rail_hit, rail_hover_hit, rail_tab_accessibility,
    strip_tab_accessibility,
};
pub use shell::{paint_shell, paint_window_frame, shell_focus_order};
pub use status_bar::{status_bar_rect, status_text};
pub use tab_strip::{
    OverflowHit, OverflowLayout, OverflowMenu, TabHit, TabRect, TabStripLayout, layout_tabs,
    overflow_menu_hit, overflow_menu_layout, tab_strip_hit, truncate_title,
};
pub use tokens::{HEIGHT_COMPACT, Palette, Radius, STATE, ShellPalette, Spacing, StatePalette};
pub use tokens::{
    RAIL_CSS, SIDEBAR_MAX, ShellHit, ShellLayout, ShellView, WINDOW_MARGIN, layout_shell,
    shell_hit, sidebar_width,
};

const TOKEN_PALETTE: Palette = Palette::DEFAULT;
const TOKEN_RADIUS: Radius = Radius::DEFAULT;
const TOKEN_SPACING: Spacing = Spacing::DEFAULT;

/// Height of the tab strip, in CSS pixels.
pub const TAB_STRIP_HEIGHT: f32 = TOKEN_SPACING.tab_strip_height;
/// Height of the address bar, in CSS pixels.
pub const ADDRESS_BAR_HEIGHT: f32 = TOKEN_SPACING.address_bar_height;
/// Total chrome height, in CSS pixels (tab strip + address bar).
pub const CHROME_HEIGHT: f32 = TAB_STRIP_HEIGHT + ADDRESS_BAR_HEIGHT;

const TAB_RADIUS: f32 = TOKEN_RADIUS.tab;

const PILL_RADIUS: f32 = TOKEN_RADIUS.pill;

const MENU_RADIUS: f32 = TOKEN_RADIUS.menu;
/// Address bar font size, shared by text, URL hierarchy and the caret measurement.
const ADDRESS_TEXT_SIZE: f32 = 16.0;
/// Tab title font size, in CSS pixels. 16 px reads at a glance in a 40 px strip.
pub const TAB_TITLE_TEXT_SIZE: f32 = 16.0;
/// Rail title/glyph font size, in CSS pixels.
pub const RAIL_TEXT_SIZE: f32 = 13.0;
/// Navigation glyph font size, in CSS pixels.
pub const NAV_TEXT_SIZE: f32 = 14.0;
/// Floating menu / overflow row font size, in CSS pixels.
pub const MENU_TEXT_SIZE: f32 = 13.0;
/// Bottom status bar font size, in CSS pixels.
pub const STATUS_TEXT_SIZE: f32 = 13.0;
/// Height of one dropdown option row, in CSS pixels.
pub const DROPDOWN_ROW_HEIGHT: f32 = 20.0;

pub const DROPDOWN_MAX_VISIBLE: usize = 8;
/// Minimum width of a tab, in CSS pixels.
pub const TAB_MIN_WIDTH: f32 = 72.0;
/// Maximum width of a tab, in CSS pixels.
pub const TAB_MAX_WIDTH: f32 = 200.0;
/// Width reserved for the `+` new-tab button, in CSS pixels.
pub const NEW_TAB_WIDTH: f32 = 34.0;
/// Width and height of the tab close affordance, in CSS pixels (clickable target).
pub const TAB_CLOSE_WIDTH: f32 = 24.0;
/// Width reserved for the `+N` overflow marker, in CSS pixels.
pub const TAB_OVERFLOW_WIDTH: f32 = 40.0;

pub const ACCENT: Color = TOKEN_PALETTE.accent;

pub const COLOR_TAB_STRIP: Color = TOKEN_PALETTE.tab_strip;

pub const COLOR_TAB: Color = TOKEN_PALETTE.tab;

pub const COLOR_TAB_ACTIVE: Color = TOKEN_PALETTE.tab_active;

pub const COLOR_TAB_SEPARATOR: Color = TOKEN_PALETTE.tab_separator;

pub const COLOR_TEXT: Color = TOKEN_PALETTE.text;

pub const COLOR_TEXT_MUTED: Color = TOKEN_PALETTE.text_muted;

pub const COLOR_ADDRESS_STRIP: Color = TOKEN_PALETTE.address_strip;

pub const COLOR_ADDRESS_BG: Color = TOKEN_PALETTE.address_bg;

pub const COLOR_ADDRESS_TEXT: Color = TOKEN_PALETTE.address_text;
/// Muted part of the URL (scheme and path) in the address pill.
pub const COLOR_ADDRESS_MUTED: Color = TOKEN_PALETTE.address_muted;

pub const COLOR_CARET: Color = ACCENT;

pub const COLOR_DROPDOWN_BG: Color = TOKEN_PALETTE.dropdown_bg;

pub const COLOR_DROPDOWN_SELECTED: Color = TOKEN_PALETTE.dropdown_selected;

pub const COLOR_DROPDOWN_ACTIVE: Color = TOKEN_PALETTE.dropdown_active;

pub const COLOR_GROUP_HEADER: Color = TOKEN_PALETTE.group_header;

pub const COLOR_BORDER: Color = TOKEN_PALETTE.border;

pub const COLOR_SCROLL_TRACK: Color = TOKEN_PALETTE.scroll_track;

pub const COLOR_SCROLL: Color = TOKEN_PALETTE.scroll;

pub const COLOR_DISABLED: Color = TOKEN_PALETTE.disabled;

pub const COLOR_LOADING: Color = ACCENT;
/// Height of one overflow-menu row, in CSS pixels.
pub const OVERFLOW_MENU_ROW_HEIGHT: f32 = 20.0;

pub const OVERFLOW_MENU_MAX_VISIBLE: usize = 8;
/// Height of the link-hover status bar at the bottom of the window, in CSS pixels.
pub const STATUS_BAR_HEIGHT: f32 = TOKEN_SPACING.status_bar_height;
/// Width of the context menu, in CSS pixels.
pub const CONTEXT_MENU_WIDTH: f32 = TOKEN_SPACING.context_menu_width;
/// Height of one context-menu row, in CSS pixels.
pub const CONTEXT_MENU_ROW_HEIGHT: f32 = 22.0;

pub const COLOR_STATUS_BAR: Color = COLOR_TAB_STRIP;

pub const COLOR_STATUS_TEXT: Color = TOKEN_PALETTE.status_text;

pub const COLOR_MENU_BG: Color = TOKEN_PALETTE.menu_bg;

pub const COLOR_MENU_SELECTED: Color = TOKEN_PALETTE.menu_selected;

pub const COLOR_SHADOW: Color = TOKEN_PALETTE.shadow;
/// Size of one navigation button, in CSS pixels.
pub const NAV_BUTTON_SIZE: f32 = TOKEN_SPACING.nav_button_size;
/// Gap between navigation buttons, in CSS pixels.
pub const NAV_BUTTON_GAP: f32 = TOKEN_SPACING.nav_button_gap;

/// Width of the collapsed vertical tab rail, in CSS pixels (not yet used to paint).
pub const RAIL_COLLAPSED_WIDTH: f32 = 12.0;
/// Width of the expanded vertical tab rail, in CSS pixels (not yet used to paint).
pub const RAIL_EXPANDED_WIDTH: f32 = 168.0;
/// Width of the hover-peek vertical tab rail, in CSS pixels (not yet used to paint).
pub const RAIL_PEEK_WIDTH: f32 = 220.0;
/// Height of the compact top chrome band, in CSS pixels (not yet used to paint).
pub const COMPACT_CHROME_HEIGHT: f32 = HEIGHT_COMPACT;

/// Whether a chrome CSS point is inside the chrome band.
pub fn in_chrome(x: f32, y: f32, width: f32) -> bool {
    (0.0..CHROME_HEIGHT).contains(&y) && (0.0..=width).contains(&x)
}

/// Whether a chrome CSS point is inside `rect` (public helper for menus).
pub fn contains_rect(rect: Rect, x: f32, y: f32) -> bool {
    drawing::contains(rect, x, y)
}

#[derive(Clone, Copy, Debug)]
pub struct ChromeView<'a> {
    pub tabs: &'a [String],

    pub favicons: &'a [Option<crate::favicon::Favicon>],

    pub active_tab: usize,

    pub address: &'a AddressBar,
    /// URL shown when the address bar is not being edited.
    pub fallback_url: &'a str,

    pub dropdown: Option<&'a DropdownState>,
    /// Vertical page scroll offset in CSS pixels.
    pub scroll_y: u32,
    /// Page CSS viewport height.
    pub css_viewport_height: u32,
    /// Chrome width in CSS pixels.
    pub css_width: f32,

    pub completion: Option<&'a str>,

    pub loading: bool,

    pub overflow: Option<&'a OverflowMenu>,
    /// Hovered link URL shown in the bottom status bar.
    pub hover_url: Option<&'a str>,

    pub menu: Option<&'a ContextMenu>,

    pub can_go_back: bool,

    pub can_go_forward: bool,

    pub history_menu: Option<&'a crate::history::HistoryMenu>,
    /// Download progress text (takes precedence over the hover URL in the status bar).
    pub download_status: Option<&'a str>,

    pub history_button: bool,

    pub ime_preedit: &'a str,

    pub rail: Option<RailView<'a>>,

    pub compact: bool,

    pub shell: Option<ShellView<'a>>,
}

/// Paints the chrome over a physical `0RGB` framebuffer; returns the painted pixel count.
///
/// `scale` maps CSS pixels to physical pixels (effective device scale × page zoom).
pub fn draw_chrome(
    dest: &mut [u32],
    dest_width: u32,
    dest_height: u32,
    scale: f32,
    view: &ChromeView<'_>,
) -> usize {
    if dest_width == 0
        || dest_height == 0
        || dest.len() < (dest_width as usize) * (dest_height as usize)
    {
        return 0;
    }
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let mut pixmap = Pixmap::new(dest_width, dest_height);
    let css_width = view.css_width.max(1.0);
    if let Some(shell) = view.shell {
        let layout = tokens::layout_shell(css_width, dest_height as f32 / scale, scale, &shell);
        if shell.sidebar {
            drawing::mask_page_corner_0rgb(
                dest,
                dest_width,
                scale,
                layout.page,
                tokens::WINDOW_RADIUS,
            );
        }

        shell::paint_shell(&mut pixmap, scale, &layout, &shell);
    } else {
        if !view.compact {
            paint_tab_strip(&mut pixmap, scale, view, css_width);
        }
        paint_address_bar(&mut pixmap, scale, view, css_width);

        if let Some(rail) = view.rail {
            let rail_layout = layout_rail(css_width, dest_height as f32 / scale, scale, &rail);
            paint_rail(&mut pixmap, scale, &rail_layout, &rail);
        }
        if let Some(dropdown) = view.dropdown {
            paint_dropdown(&mut pixmap, scale, view, dropdown);
        }
        paint_navigation_buttons(&mut pixmap, scale, view);
        paint_history_button(&mut pixmap, scale, view);
        if view.compact {
            compact::shift_band_up(&mut pixmap, scale);
        }
    }
    if let Some(menu) = view.history_menu {
        paint_history_menu(&mut pixmap, scale, view, menu);
    }
    if let Some(menu) = view.overflow {
        paint_overflow_menu(&mut pixmap, scale, view, menu);
    }
    if let Some(text) = view.download_status.or(view.hover_url) {
        paint_status_bar(&mut pixmap, scale, view, text);
    }
    if let Some(menu) = view.menu {
        paint_context_menu(&mut pixmap, scale, view, menu);
    }
    let band_css = if view.compact {
        COMPACT_CHROME_HEIGHT
    } else {
        CHROME_HEIGHT
    };
    drawing::paint_band_shadow(&mut pixmap, scale, css_width, band_css);
    let mut painted = 0usize;
    for (index, color) in pixmap.pixels.iter().enumerate() {
        if color.a == 0 {
            continue;
        }
        let base = dest[index];
        let alpha = f32::from(color.a) / 255.0;
        let mix = |channel: u32, target: u8| -> u32 {
            let value = channel as f32 * (1.0 - alpha) + f32::from(target) * alpha;
            value.round().clamp(0.0, 255.0) as u32
        };
        dest[index] = (mix(base >> 16 & 0xFF, color.r) << 16)
            | (mix(base >> 8 & 0xFF, color.g) << 8)
            | mix(base & 0xFF, color.b);
        painted += 1;
    }
    painted
}

/// Paints the simple chrome band (tab strip + address bar) **directly over** an
/// RGBA page pixmap, avoiding the full-framebuffer `0RGB` round-trip used by
/// [`draw_chrome`] (R196).
///
/// Only the top [`CHROME_HEIGHT`] CSS pixels are touched. The caller must not
/// pass overlays (dropdown/overflow/status/context menu); the headless
/// `--chrome` path uses a plain view without them. The blend formula and the
/// opaque-alpha output match the full-framebuffer path byte for byte, so the
/// deterministic chrome screenshot bytes do not change.
pub fn draw_chrome_over_pixmap(
    dest: &mut Pixmap,
    rows: u32,
    scale: f32,
    view: &ChromeView<'_>,
) -> usize {
    let width = dest.width;
    let height = dest.height;
    if width == 0 || height == 0 || rows == 0 {
        return 0;
    }
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let rows = rows.min(height);

    let band_rows = if view.shell.is_some() {
        height
    } else {
        (((CHROME_HEIGHT * scale).ceil() as u32) + 4)
            .max(rows)
            .min(height)
    };
    let mut band = Pixmap::new(width, band_rows);
    let css_width = view.css_width.max(1.0);
    if let Some(shell) = view.shell {
        let layout = tokens::layout_shell(css_width, height as f32 / scale, scale, &shell);
        shell::paint_shell(&mut band, scale, &layout, &shell);
        if shell.sidebar {
            drawing::mask_page_corner_pixmap(dest, scale, layout.page, tokens::WINDOW_RADIUS);
        }
    } else {
        if !view.compact {
            paint_tab_strip(&mut band, scale, view, css_width);
        }
        paint_address_bar(&mut band, scale, view, css_width);
        paint_navigation_buttons(&mut band, scale, view);
        paint_history_button(&mut band, scale, view);
        if view.compact {
            compact::shift_band_up(&mut band, scale);
        }
    }
    let band_css = if view.compact {
        COMPACT_CHROME_HEIGHT
    } else {
        CHROME_HEIGHT
    };
    drawing::paint_band_shadow(&mut band, scale, css_width, band_css);
    debug_assert!(view.dropdown.is_none());
    debug_assert!(view.overflow.is_none());
    debug_assert!(view.menu.is_none());
    debug_assert!(view.hover_url.is_none());
    let mut painted = 0usize;
    for (index, color) in band.pixels.iter().enumerate() {
        if color.a == 0 {
            continue;
        }
        if color.a == 255 {
            dest.pixels[index] = Color::new(color.r, color.g, color.b, 0xFF);
            painted += 1;
            continue;
        }
        let base = dest.pixels[index];
        let alpha = f32::from(color.a) / 255.0;
        let mix = |channel: u8, target: u8| -> u8 {
            let value = f32::from(channel) * (1.0 - alpha) + f32::from(target) * alpha;
            value.round().clamp(0.0, 255.0) as u8
        };
        dest.pixels[index] = Color::new(
            mix(base.r, color.r),
            mix(base.g, color.g),
            mix(base.b, color.b),
            0xFF,
        );
        painted += 1;
    }

    if view.shell.as_ref().is_none_or(|shell| !shell.sidebar) {
        painted += draw_rail_over_pixmap(dest, scale, view);
    }
    painted
}

#[path = "chrome/native_widget_overlay.rs"]
mod native_widget_overlay;
pub use native_widget_overlay::{
    NativeWidgetContent, draw_native_widget, draw_native_widget_with_content,
    draw_native_widget_with_content_with_offset, draw_native_widget_with_offset,
};
