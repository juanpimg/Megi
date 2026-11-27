//! Hit resolution for the painted dark shell sidebar (#2393).
//!
//! `chrome::shell_hit` was unit-tested but never called by the window: clicks on
//! Espacios/Favoritos/historial fell through to page hit-testing. This module
//! builds the same `ShellView` the painter uses and maps hits to window actions.

use super::*;
use crate::favicon::Favicon;

/// Window action produced by a click on the shell surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ShellClickAction {
    ToggleSidebar,
    ActivateTab(usize),
    NewTab,
}

/// Resolves a physical pointer position against the painted shell (#2393).
#[allow(clippy::too_many_arguments)]
pub(super) fn shell_click_at(
    width: f32,
    height: f32,
    scale: f32,
    labels: &[String],
    favicons: &[Option<Favicon>],
    url: &str,
    can_go_back: bool,
    can_go_forward: bool,
    active: usize,
    top_css: f32,
    sidebar: bool,
    x: f32,
    y: f32,
) -> Option<ShellClickAction> {
    let view = chrome::ShellView {
        labels,
        favicons,
        url,
        can_go_back,
        can_go_forward,
        active,
        top_css,
        sidebar,
    };
    // The sidebar-toggle glyph is painted in the top band, above the sidebar
    // surface that `shell_hit` requires, so resolve it directly (#2393).
    if sidebar
        && chrome::contains_rect(
            chrome::layout_shell(width, height, scale, &view).toggle,
            x,
            y,
        )
    {
        return Some(ShellClickAction::ToggleSidebar);
    }
    chrome::shell_hit(width, height, scale, &view, x, y).map(|hit| match hit {
        chrome::ShellHit::ToggleSidebar => ShellClickAction::ToggleSidebar,
        chrome::ShellHit::Activate(index) => ShellClickAction::ActivateTab(index),
        chrome::ShellHit::NewTab => ShellClickAction::NewTab,
    })
}

/// Resolves the shell under a physical pointer position using the window's live
/// tab/chrome state. Kept here so `input.rs` stays below the 500-line cap (#2393).
pub(super) fn app_shell_action(app: &WindowApp, x: f32, y: f32) -> Option<ShellClickAction> {
    let favicons = super::favicons::tab_favicons(&app.favicons, &app.tabs);
    let url = app.current_url_text();
    shell_click_at(
        app.metrics.css_width as f32,
        app.metrics.css_height as f32,
        app.metrics.scale as f32,
        &app.rail_labels,
        &favicons,
        &url,
        app.nav.can_go_back(),
        app.nav.can_go_forward(),
        super::presentation::workspace_chrome_active(&app.tabs),
        app.chrome_mode.state(Instant::now()).band_css,
        app.rail_open,
        x,
        y,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn painted_sidebar_rows_and_toggle_are_clickable() {
        // #2393: a click on a history row beyond the narrow rail must activate
        // its tab instead of hitting the page underneath the dark sidebar.
        let labels = vec!["Alpha".to_owned(), "Beta".to_owned()];
        let favicons = vec![None, None];
        let (width, height, top) = (640.0_f32, 800.0_f32, chrome::CHROME_HEIGHT);
        let view = chrome::ShellView {
            labels: &labels,
            favicons: &favicons,
            url: "https://example.test/",
            can_go_back: true,
            can_go_forward: true,
            active: 0,
            top_css: top,
            sidebar: true,
        };
        let layout = chrome::layout_shell(width, height, 1.0, &view);
        let content_w = (layout.sidebar.width - chrome::RAIL_CSS - 16.0).max(1.0);
        let row_y = chrome::sidebar_history_top(layout.sidebar.y, content_w) + 5.0;
        let resolve = |x, y| {
            shell_click_at(
                width, height, 1.0, &labels, &favicons, view.url, true, true, 0, top, true, x, y,
            )
        };
        assert_eq!(
            resolve(layout.sidebar.x + 120.0, row_y),
            Some(ShellClickAction::ActivateTab(0)),
            "first history row must be clickable"
        );
        assert_eq!(
            resolve(layout.toggle.x + 2.0, layout.toggle.y + 2.0),
            Some(ShellClickAction::ToggleSidebar)
        );
        assert_eq!(resolve(width - 5.0, height - 5.0), None);
        assert_eq!(
            shell_click_at(
                width,
                height,
                1.0,
                &labels,
                &favicons,
                view.url,
                true,
                true,
                0,
                top,
                false,
                layout.sidebar.x + 120.0,
                row_y,
            ),
            None,
            "a hidden sidebar must not swallow page clicks"
        );
    }
}
