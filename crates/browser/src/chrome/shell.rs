//! Dark macOS-style shell painted from the reference in `docs/UI-TARGET.md`.
//!
//! Pure layout/hit-testing/painting of the rounded window, the top bar (traffic
//! lights, navigation, centred address pill, right actions) and the two-column
//! sidebar. Every label and favicon comes from [`ShellView`], which the callers
//! build from real tabs/workspaces/history; nothing here invents user data.

use megi_webview::layout::Rect;
use megi_webview::paint::Pixmap;

use super::drawing::{draw_text, fill_round, paint_chevron, paint_favicon, stroke_line};
use super::tokens::{
    HISTORY_ROW, SHELL, ShellLayout, ShellView, WINDOW_RADIUS, circle, fitted, sidebar_columns,
    sidebar_history_top,
};
use super::*;

/// The address pill's lock has no semantic atlas glyph yet, so it keeps its
/// small deterministic stroke geometry.
fn paint_lock(pixmap: &mut Pixmap, rect: Rect, scale: f32) {
    fill_round(
        pixmap,
        Rect::new(rect.x + 2.0, rect.y + 7.0, 10.0, 8.0),
        scale,
        2.0,
        SHELL.lock,
    );
    for (x1, y1, x2, y2) in [
        (rect.x + 4.0, rect.y + 7.0, rect.x + 4.0, rect.y + 4.0),
        (rect.x + 4.0, rect.y + 4.0, rect.x + 10.0, rect.y + 4.0),
        (rect.x + 10.0, rect.y + 4.0, rect.x + 10.0, rect.y + 7.0),
    ] {
        stroke_line(pixmap, x1, y1, x2, y2, 1.6, SHELL.lock, scale);
    }
}

/// Keyboard focus order shared by painting and input: top-bar controls, visible
/// sidebar rows, then the new-tab action (UI-TARGET single unified component).
pub fn shell_focus_order(view: &ShellView<'_>) -> Vec<ShellHit> {
    let mut order = vec![
        ShellHit::ToggleSidebar,
        ShellHit::Nav(NavigationButton::Back),
        ShellHit::Nav(NavigationButton::Forward),
        ShellHit::Nav(NavigationButton::Reload),
    ];
    order.extend((0..view.labels.len()).map(ShellHit::Activate));
    order.push(ShellHit::NewTab);
    order
}

/// Tints a control from the unified interaction state; the base colour is used
/// when neither keyboard focus nor pointer hover targets it.
fn state_color(hit: ShellHit, view: &ShellView<'_>, base: Color) -> Color {
    if view.focus == Some(hit) {
        STATE.focus
    } else if view.hover == Some(hit) {
        STATE.hover
    } else {
        base
    }
}

fn paint_actions(
    atlas: &IconAtlas,
    pixmap: &mut Pixmap,
    actions: &[Rect; 4],
    view: &ShellView<'_>,
    scale: f32,
) {
    for (index, icon) in [Icon::Gear, Icon::Share, Icon::Plus, Icon::Menu]
        .into_iter()
        .enumerate()
    {
        let base = if index == 2 {
            state_color(ShellHit::NewTab, view, SHELL.icon)
        } else {
            SHELL.icon
        };
        let _ = atlas.paint(pixmap, icon, actions[index], base, scale);
    }
}

/// Paints the shell layer over a transparent pixmap. The caller composites the
/// result with the page using the standard chrome alpha blend.
pub fn paint_shell(pixmap: &mut Pixmap, scale: f32, layout: &ShellLayout, view: &ShellView<'_>) {
    let atlas = IconAtlas::new();
    fill_round(pixmap, layout.top, scale, 0.0, SHELL.top);
    for (index, dot) in layout.dots.iter().enumerate() {
        circle(pixmap, *dot, SHELL.traffic[index], scale);
    }
    // One atlas paints every affordance, so hover/focus tints never drift from
    // the hit rectangles used by input handling.
    let _ = atlas.paint(
        pixmap,
        Icon::ToggleSidebar,
        layout.toggle,
        state_color(ShellHit::ToggleSidebar, view, SHELL.icon),
        scale,
    );
    // Address pill with lock glyph and the real URL, centred like the reference.
    fill_round(
        pixmap,
        Rect::new(
            layout.pill.x + 1.0,
            layout.pill.y + 2.0,
            layout.pill.width,
            layout.pill.height,
        ),
        scale,
        18.0,
        SHELL.shadow,
    );
    fill_round(pixmap, layout.pill, scale, 18.0, SHELL.pill);
    paint_lock(
        pixmap,
        Rect::new(layout.pill.x + 20.0, layout.pill.y + 6.0, 14.0, 18.0),
        scale,
    );
    let text_x = layout.pill.x + 48.0;
    let text = fitted(view.url, (layout.pill.width - 64.0).max(1.0), 14.0);
    let text_y = layout.pill.y + (layout.pill.height - 16.0) * 0.5;
    draw_text(pixmap, &text, text_x, text_y, scale, 14.0, SHELL.text);
    let nav_state = |hit: Option<ShellHit>| match hit {
        Some(ShellHit::Nav(button)) => Some(button),
        _ => None,
    };
    paint_navigation_buttons_at(
        pixmap,
        scale,
        &layout.nav,
        view.can_go_back,
        view.can_go_forward,
        nav_state(view.hover),
        nav_state(view.focus),
    );
    paint_actions(&atlas, pixmap, &layout.actions, view, scale);
    if view.sidebar {
        paint_sidebar(pixmap, scale, layout, view);
        // Inset page: a soft top/left shadow. The rounded corner itself is masked
        // into the composited page by `mask_page_corner_*` (no ring artefacts).
        let page = layout.page;
        pixmap.fill_rect(
            Rect::new(
                page.x * scale,
                page.y * scale,
                page.width * scale,
                3.0 * scale,
            ),
            SHELL.shadow,
        );
        pixmap.fill_rect(
            Rect::new(
                page.x * scale,
                page.y * scale,
                3.0 * scale,
                page.height * scale,
            ),
            SHELL.shadow,
        );
    }
}

/// Paints the light desktop backdrop and the soft shadow of the rounded window
/// before the page is blitted (headless compositor only).
pub fn paint_window_frame(pixmap: &mut Pixmap, scale: f32, width: f32, height: f32) {
    let window = Rect::new(
        WINDOW_MARGIN,
        WINDOW_MARGIN,
        (width - 2.0 * WINDOW_MARGIN).max(1.0),
        (height - 2.0 * WINDOW_MARGIN).max(1.0),
    );
    pixmap.pixels.fill(SHELL.backdrop);
    fill_round(
        pixmap,
        Rect::new(
            window.x - 6.0,
            window.y - 6.0,
            window.width + 12.0,
            window.height + 12.0,
        ),
        scale,
        WINDOW_RADIUS + 5.0,
        SHELL.shadow,
    );
    fill_round(pixmap, window, scale, WINDOW_RADIUS, SHELL.top);
}

/// Deterministic tile colour for a label without a decoded favicon.
fn tile_color(label: &str) -> Color {
    let key = crate::favicon::color_for(label);
    Color::new(key[0], key[1], key[2], 0xFF)
}

fn paint_section(pixmap: &mut Pixmap, label: &str, x: f32, y: f32, width: f32, scale: f32) {
    draw_text(pixmap, label, x, y, scale, 13.0, SHELL.text);
    paint_chevron(
        pixmap,
        Rect::new(x + width - 16.0, y, 14.0, 14.0),
        scale,
        false,
        SHELL.text_muted,
    );
}
pub(crate) fn paint_sidebar(
    pixmap: &mut Pixmap,
    scale: f32,
    layout: &ShellLayout,
    view: &ShellView<'_>,
) {
    fill_round(pixmap, layout.sidebar, scale, 0.0, SHELL.sidebar);
    fill_round(pixmap, layout.rail, scale, 0.0, SHELL.rail);
    let content_x = layout.sidebar.x + RAIL_CSS + 8.0;
    let content_w = (layout.sidebar.width - RAIL_CSS - 16.0).max(1.0);
    paint_section(
        pixmap,
        "Espacios",
        content_x,
        layout.sidebar.y + 12.0,
        content_w,
        scale,
    );
    let workspace_count = sidebar_columns(content_w, 47.0);
    for index in 0..workspace_count {
        let size = 38.0_f32.min(content_w - index as f32 * 9.0);
        let x = content_x + index as f32 * (size + 9.0);
        let y = layout.sidebar.y + 42.0;
        let rect = Rect::new(x, y, size.min(content_w), size);
        fill_round(pixmap, rect, scale, size * 0.5, SHELL.surface);
        if index == 0 {
            fill_round(
                pixmap,
                Rect::new(x + 11.0, y + 11.0, 16.0, 16.0),
                scale,
                5.0,
                ACCENT,
            );
        } else {
            circle(
                pixmap,
                Rect::new(x + 11.0, y + 11.0, 16.0, 16.0),
                SHELL.icon,
                scale,
            );
        }
    }
    // A 1 px separator splits the workspace and favourites sections (Zen idea).
    let separator_y = layout.sidebar.y + 150.0;
    pixmap.fill_rect(
        Rect::new(
            content_x * scale,
            separator_y * scale,
            content_w * scale,
            scale.max(1.0),
        ),
        SHELL.rail,
    );
    let fav_y = layout.sidebar.y + 168.0;
    paint_section(
        pixmap,
        "Favoritos",
        content_x,
        fav_y - 8.0,
        content_w,
        scale,
    );
    let tile_columns = sidebar_columns(content_w, 52.0);
    for index in 0..8 {
        let column = index % tile_columns;
        let row = index / tile_columns;
        let x = content_x + column as f32 * 52.0;
        let y = fav_y + 12.0 + row as f32 * 52.0;
        let tile = Rect::new(x, y, 44.0, 44.0);
        fill_round(pixmap, tile, scale, 8.0, SHELL.surface);
        if let Some(icon) = view.favicons.get(index).and_then(Option::as_ref) {
            paint_favicon(pixmap, icon, x + 14.0, y + 14.0, scale);
        } else if let Some(label) = view.labels.get(index) {
            let initial: String = label.chars().take(1).collect();
            draw_text(
                pixmap,
                &initial,
                x + 16.0,
                y + 14.0,
                scale,
                14.0,
                SHELL.icon,
            );
        } else {
            let color = tile_color(&format!("favicon:{index}"));
            fill_round(
                pixmap,
                Rect::new(x + 6.0, y + 6.0, 32.0, 32.0),
                scale,
                8.0,
                color,
            );
            draw_text(pixmap, "M", x + 15.0, y + 14.0, scale, 14.0, SHELL.text);
        }
    }
    let list_y = sidebar_history_top(layout.sidebar.y, content_w);
    pixmap.fill_rect(
        Rect::new(
            content_x * scale,
            (list_y - 10.0) * scale,
            content_w * scale,
            scale.max(1.0),
        ),
        SHELL.rail,
    );
    let row_h = HISTORY_ROW;
    for (index, label) in view.labels.iter().enumerate() {
        let y = list_y + index as f32 * row_h;
        if y + row_h > layout.sidebar.y + layout.sidebar.height {
            break;
        }
        if index == view.active {
            fill_round(
                pixmap,
                Rect::new(content_x - 4.0, y, content_w, row_h - 2.0),
                scale,
                5.0,
                SHELL.surface,
            );
        }
        if let Some(icon) = view.favicons.get(index).and_then(Option::as_ref) {
            paint_favicon(pixmap, icon, content_x, y + 8.0, scale);
        } else {
            fill_round(
                pixmap,
                Rect::new(content_x, y + 8.0, 16.0, 16.0),
                scale,
                3.0,
                tile_color(label),
            );
        }
        draw_text(
            pixmap,
            &fitted(label, content_w - 24.0, 12.0),
            content_x + 22.0,
            y + 8.0,
            scale,
            12.0,
            SHELL.text,
        );
    }
    // Rail actions and avatar, anchored to the bottom of the sidebar.
    let bottom = layout.sidebar.y + layout.sidebar.height;
    for (offset, glyph) in [(88.0, "s"), (48.0, "b"), (20.0, "?")] {
        draw_text(
            pixmap,
            glyph,
            layout.rail.x + 18.0,
            bottom - offset,
            scale,
            16.0,
            SHELL.icon,
        );
    }
    circle(
        pixmap,
        Rect::new(layout.rail.x + 14.0, bottom - 58.0, 28.0, 28.0),
        SHELL.surface,
        scale,
    );
    circle(
        pixmap,
        Rect::new(layout.rail.x + 21.0, bottom - 51.0, 14.0, 14.0),
        SHELL.text_muted,
        scale,
    );
}

pub(crate) fn paint_navigation_buttons(pixmap: &mut Pixmap, scale: f32, view: &ChromeView<'_>) {
    paint_navigation_buttons_at(
        pixmap,
        scale,
        &navigation_buttons(view.css_width),
        view.can_go_back,
        view.can_go_forward,
        None,
        None,
    );
}

/// Paints navigation buttons at explicit rectangles (the shell top bar).
///
/// `hover`/`focus` come from the same [`ShellHit`](super::ShellHit) state used by
/// hit-testing, so the painted affordance and the interactive control agree.
pub(crate) fn paint_navigation_buttons_at(
    pixmap: &mut Pixmap,
    scale: f32,
    buttons: &NavigationButtons,
    can_go_back: bool,
    can_go_forward: bool,
    hover: Option<NavigationButton>,
    focus: Option<NavigationButton>,
) {
    // A subtle rounded surface reads as clickable; one SVG atlas supplies the
    // glyphs so they stay crisp at every device scale.
    let atlas = super::IconAtlas::new();
    let entries = [
        (
            buttons.back,
            super::Icon::Back,
            can_go_back,
            NavigationButton::Back,
        ),
        (
            buttons.forward,
            super::Icon::Forward,
            can_go_forward,
            NavigationButton::Forward,
        ),
        (
            buttons.reload,
            super::Icon::Reload,
            true,
            NavigationButton::Reload,
        ),
    ];
    for (rect, icon, enabled, button) in entries {
        let active = focus == Some(button) || hover == Some(button);
        let surface = if active {
            super::STATE.pressed
        } else {
            COLOR_ADDRESS_BG
        };
        fill_round(pixmap, rect, scale, 4.0, surface);
        let color = if !enabled {
            COLOR_DISABLED
        } else if focus == Some(button) {
            super::STATE.focus
        } else if hover == Some(button) {
            super::STATE.hover
        } else {
            COLOR_ADDRESS_TEXT
        };
        let _ = atlas.paint(pixmap, icon, rect, color, scale);
    }
}
