//! Tab collection actions, popup menu clamping, and best-effort OS clipboard copy.

use std::sync::Arc;

use megi_webview::WebView;
use rune::{Pixels, TextEdit};

use super::State;
use super::bands::BandCache;
use super::static_pages::{new_tab_page_data, new_tab_url, start_page_data, start_url};
use super::urls::{display_url, title_from_url};
use super::worker::{FrameParts, InteractiveRegion, PAGE_H};

/// Maximum number of concurrent tabs.
pub const MAX_TABS: usize = 12;

/// Menu dimensions in logical points shared by viewport clamping and hit dismissal.
pub const CONTEXT_MENU_W: f32 = 200.0;
pub const CONTEXT_MENU_H: f32 = 88.0;
pub const MENU_4_H: f32 = 156.0;
/// Height of the app menu: 15 rows plus the shell's vertical padding.
pub const MENU_APP_H: f32 = 544.0;
const EDGE_GAP: f32 = 8.0;

/// Single browser tab owning cached rendered pixels, hit links, scroll state, and address bar.
pub struct Tab {
    pub id: u64,
    pub title: String,
    pub page: Pixels,
    /// 16x16 tab icon, or `None` while the page has none (the strip draws the dot).
    pub favicon: Option<Pixels>,
    /// Fallback dot colour for the tab icon.
    pub favicon_color: [u8; 3],
    pub page_w: u32,
    pub page_h: u32,
    pub full_rgba: Arc<Vec<u8>>,
    pub content_w: u32,
    pub content_h: u32,
    pub viewport_h: u32,
    pub scroll_y: f32,
    pub links: Vec<super::LinkRegion>,
    pub controls: Vec<InteractiveRegion>,
    /// DOM outline of the last committed frame, for the devtools Elements tab.
    pub dom: Vec<super::dom_outline::DomNode>,
    pub web_input_focused: bool,
    pub url_edit: TextEdit,
    pub loaded_url: String,
    pub nav_error: Option<String>,
    pub loading: bool,
    /// Frame clock when the current load started (`-1` while idle).
    pub loading_since: f64,
    pub can_back: bool,
    pub can_forward: bool,
    /// Whether the full-page raster is available (false while only the viewport is loaded).
    pub page_complete: bool,
    /// Bands rasterized on demand past the initial 8192-px surface.
    pub bands: BandCache,
    /// Scripts the renderer dropped before execution (size cap or fetch error).
    pub scripts_skipped: usize,
    /// Timeline of the last navigation.
    pub timeline: Option<megi_webview::NavigationTimeline>,
    pub generation: u64,
    pub retry_attempts: u8,
}

impl Tab {
    pub fn max_scroll_y(&self) -> f32 {
        if !self.page_complete {
            return 0.0;
        }
        self.content_h.saturating_sub(self.viewport_h.max(1)) as f32
    }

    pub fn refresh_slice(&mut self) {
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll_y());
        let slice_h = self.viewport_h.max(1).min(self.content_h);
        let max_y = self.content_h.saturating_sub(slice_h);
        let start = (self.scroll_y.round().max(0.0) as u32).min(max_y);
        let row_bytes = self.content_w as usize * 4;
        if row_bytes == 0 {
            return;
        }
        let base_rows = self.raster_rows();
        let mut rgba = Vec::with_capacity(row_bytes * slice_h as usize);
        for y in start..start.saturating_add(slice_h) {
            match self
                .bands
                .row(y, self.content_w, &self.full_rgba, base_rows)
            {
                Some(row) => rgba.extend_from_slice(row),
                None => rgba.extend(std::iter::repeat_n(255, row_bytes)),
            }
        }
        self.page.set(self.content_w, slice_h, rgba);
        self.page_w = self.content_w;
        self.page_h = slice_h;
    }

    /// Applies a freshly rendered frame to this tab: pixels, links, controls, URL bar
    /// text and the back/forward flags the shell paints.
    pub(super) fn apply_frame(&mut self, parts: FrameParts, web: &WebView) {
        let title = parts.title.unwrap_or_else(|| title_from_url(&parts.url));
        self.set_full_frame(
            parts.width,
            parts.content_height.max(parts.height),
            parts.rgba,
            true,
        );
        self.page_complete = parts.full_page;
        self.links = parts.links;
        self.controls = parts.controls;
        self.web_input_focused = web.has_focused_input();
        self.url_edit.replace_text(display_url(&parts.url));
        self.loaded_url = parts.url;
        self.title = title;
        self.can_back = web.can_back();
        self.can_forward = web.can_forward();
        self.nav_error = None;
    }

    /// Stores the decoded 16x16 tab icon; an empty payload keeps the fallback dot.
    pub(super) fn set_favicon(&mut self, rgba: &[u8], color: [u8; 3]) {
        self.favicon_color = color;
        if rgba.len() != 16 * 16 * 4 {
            self.favicon = None;
            return;
        }
        let pixels = Pixels::new();
        pixels.set(16, 16, rgba.to_vec());
        self.favicon = Some(pixels);
    }

    pub fn set_full_frame(
        &mut self,
        width: u32,
        content_h: u32,
        rgba: Vec<u8>,
        reset_scroll: bool,
    ) {
        self.content_w = width;
        self.content_h = content_h;
        self.full_rgba = Arc::new(rgba);
        self.bands.clear();
        if reset_scroll {
            self.scroll_y = 0.0;
        }
        self.refresh_slice();
    }
}

pub(crate) fn initial_tab(id: u64) -> Tab {
    tab_with(
        id,
        start_page_data(),
        "Historia de España",
        "https://es.wikipedia.org",
        start_url(),
    )
}

/// A freshly opened tab, showing the new-tab page with quick links.
pub(crate) fn fresh_tab(id: u64) -> Tab {
    tab_with(
        id,
        new_tab_page_data(),
        "Nueva pestaña",
        "nueva pestaña",
        new_tab_url(),
    )
}

fn tab_with(id: u64, data: &'static FrameParts, title: &str, shown: &str, url: String) -> Tab {
    let page = Pixels::new();
    let favicon = None;
    let favicon_color = [96, 106, 128];
    let mut tab = Tab {
        id,
        title: title.to_owned(),
        page,
        favicon,
        favicon_color,
        page_w: data.width,
        page_h: PAGE_H.min(data.height),
        full_rgba: Arc::new(data.rgba.clone()),
        content_w: data.width,
        content_h: data.height,
        viewport_h: PAGE_H,
        scroll_y: 0.0,
        links: data.links.clone(),
        controls: data.controls.clone(),
        dom: data.dom.clone(),
        web_input_focused: false,
        url_edit: TextEdit::new(shown),
        loaded_url: url,
        nav_error: None,
        loading: false,
        loading_since: -1.0,
        can_back: false,
        can_forward: false,
        page_complete: true,
        bands: BandCache::default(),
        scripts_skipped: 0,
        timeline: None,
        generation: 0,
        retry_attempts: 0,
    };
    tab.refresh_slice();
    tab
}

fn try_write_os_clipboard(text: &str) {
    #[cfg(not(test))]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let candidates: &[(&str, &[&str])] = &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
            ("pbcopy", &[]),
        ];
        for (bin, args) in candidates {
            if let Ok(mut child) = Command::new(bin)
                .args(*args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                let _ = child.wait();
                break;
            }
        }
    }
    #[cfg(test)]
    let _ = text;
}

impl State {
    fn clamp_menu(&self, x: f32, y: f32, height: f32) -> (f32, f32) {
        let max_x = (self.viewport_w - CONTEXT_MENU_W - EDGE_GAP).max(0.0);
        let max_y = (self.viewport_h - height - EDGE_GAP).max(0.0);
        (x.clamp(0.0, max_x), y.clamp(0.0, max_y))
    }

    /// The shell laid the window out at `root` (`x, y, w, h`): record the box the
    /// popups must stay inside, and pull any open popup back in if it shrank.
    pub fn on_window_layout(&mut self, root: [f32; 4]) {
        self.viewport_w = root[2];
        self.viewport_h = root[3];
        self.profile.sample();
        self.reclamp_menus();
    }

    fn reclamp_menus(&mut self) {
        if let Some((url, x, y)) = self.context_menu.take() {
            self.open_context_menu(&url, x, y);
        }
        if let Some((id, x, y)) = self.tab_context_menu.take() {
            self.open_tab_context_menu(id, x, y);
        }
        if let Some((x, y)) = self.app_menu.take() {
            self.open_app_menu(x, y);
        }
    }

    pub fn new_tab(&mut self) {
        if self.tabs.len() >= MAX_TABS {
            return;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(fresh_tab(id));
        self.active_tab = self.tabs.len() - 1;
        self.clear_hover();
    }

    /// Opens `url` in a fresh tab. Returns `false` when the tab cap is reached and
    /// nothing was opened, so callers never navigate over the current page.
    pub fn new_tab_with_url(&mut self, url: &str) -> bool {
        let before = self.tabs.len();
        self.new_tab();
        if self.tabs.len() == before {
            return false;
        }
        self.navigate(url);
        true
    }

    pub fn open_context_menu(&mut self, url: &str, x: f32, y: f32) {
        let (ax, ay) = self.clamp_menu(x, y, CONTEXT_MENU_H);
        self.context_menu = Some((url.to_owned(), ax, ay));
    }
    pub fn close_context_menu(&mut self) {
        self.context_menu = None;
    }

    pub fn open_tab_context_menu(&mut self, tab_id: u64, x: f32, y: f32) {
        let (ax, ay) = self.clamp_menu(x, y, MENU_4_H);
        self.tab_context_menu = Some((tab_id, ax, ay));
    }
    pub fn close_tab_context_menu(&mut self) {
        self.tab_context_menu = None;
    }

    pub fn open_app_menu(&mut self, x: f32, y: f32) {
        let (ax, ay) = self.clamp_menu(x, y, MENU_APP_H);
        self.app_menu = Some((ax, ay));
    }
    pub fn close_app_menu(&mut self) {
        self.app_menu = None;
    }

    pub fn duplicate_tab(&mut self, id: u64) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let url = self.tabs[pos].loaded_url.clone();
        let before = self.tabs.len();
        self.new_tab();
        if self.tabs.len() == before {
            self.select_tab(id);
            return;
        }
        self.navigate(&url);
    }

    pub fn close_other_tabs(&mut self, id: u64) {
        if !self.tabs.iter().any(|t| t.id == id) {
            return;
        }
        let to_close: Vec<u64> = self
            .tabs
            .iter()
            .map(|t| t.id)
            .filter(|tid| *tid != id)
            .collect();
        for tid in to_close {
            self.close_tab(tid);
        }
        self.select_tab(id);
    }

    pub fn close_tabs_to_right(&mut self, id: u64) {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let to_close: Vec<u64> = self.tabs[pos + 1..].iter().map(|t| t.id).collect();
        for tid in to_close {
            self.close_tab(tid);
        }
    }

    pub fn reopen_last_closed(&mut self) {
        let Some(url) = self.last_closed_url.clone() else {
            return;
        };
        let before = self.tabs.len();
        self.new_tab();
        if self.tabs.len() == before {
            return;
        }
        self.navigate(&url);
    }

    pub fn copy_to_clipboard(&mut self, url: &str, now: f64, toast_msg: &str) {
        self.last_copied_url = Some(url.to_owned());
        try_write_os_clipboard(url);
        self.show_toast(toast_msg, now, 2.5);
    }

    pub fn context_open_in_new_tab(&mut self) {
        if let Some((url, _, _)) = self.context_menu.take() {
            self.new_tab_with_url(&url);
        }
    }

    pub fn context_copy_url(&mut self, now: f64) {
        if let Some((url, _, _)) = self.context_menu.take() {
            let msg = format!("Enlace copiado: {url}");
            self.copy_to_clipboard(&url, now, &msg);
        }
    }

    pub fn close_tab(&mut self, id: u64) {
        if self.tabs.len() <= 1 {
            return;
        }
        if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
            self.last_closed_url = Some(self.tabs[pos].loaded_url.clone());
            self.tabs.remove(pos);
            self.nav.close(id);
            if self.active_tab >= self.tabs.len() {
                self.active_tab = self.tabs.len() - 1;
            } else if self.active_tab > pos {
                self.active_tab -= 1;
            }
            self.clear_hover();
        }
    }

    pub fn select_tab(&mut self, id: u64) {
        if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
            self.active_tab = pos;
            self.clear_hover();
        }
    }

    /// Activates the tab at `index`; out-of-range indices are ignored.
    pub fn select_tab_at(&mut self, index: usize) {
        if index >= self.tabs.len() || index == self.active_tab {
            return;
        }
        self.active_tab = index;
        self.clear_hover();
    }

    /// Moves tab `from` to slot `to`, preserving the active tab's identity.
    pub fn move_tab(&mut self, from: usize, to: usize) -> bool {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return false;
        }
        let active_id = self.tabs[self.active_tab].id;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active_tab = self
            .tabs
            .iter()
            .position(|tab| tab.id == active_id)
            .unwrap_or(0);
        self.clear_hover();
        true
    }

    /// Moves the active tab by `delta` positions, wrapping around the strip.
    pub fn cycle_tab(&mut self, delta: isize) {
        let count = self.tabs.len() as isize;
        if count < 2 || delta == 0 {
            return;
        }
        let next = (self.active_tab as isize + delta).rem_euclid(count) as usize;
        self.select_tab_at(next);
    }
}

#[cfg(test)]
mod favicon_tests {
    use super::*;

    #[test]
    fn a_decoded_icon_replaces_the_fallback_dot() {
        let mut tab = initial_tab(1);
        assert!(tab.favicon.is_none(), "a fresh tab has no icon");
        tab.set_favicon(&[200u8; 16 * 16 * 4], [10, 20, 30]);
        assert_eq!(tab.favicon_color, [10, 20, 30]);
        let icon = tab.favicon.as_ref().expect("decoded icon");
        assert_eq!(icon.size(), (16, 16));
    }

    #[test]
    fn an_empty_payload_keeps_the_fallback_dot() {
        let mut tab = initial_tab(1);
        tab.set_favicon(&[], [1, 2, 3]);
        assert!(tab.favicon.is_none(), "no pixels means no icon");
        assert_eq!(tab.favicon_color, [1, 2, 3]);
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;

    #[test]
    fn moving_a_tab_keeps_the_active_tab_and_the_order() {
        let mut state = State::default();
        state.new_tab();
        state.new_tab();
        let ids: Vec<u64> = state.tabs.iter().map(|tab| tab.id).collect();
        state.select_tab(ids[1]);
        assert!(state.move_tab(0, 2));
        assert_eq!(
            state.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>(),
            vec![ids[1], ids[2], ids[0]]
        );
        assert_eq!(state.tab().id, ids[1], "the active tab stays active");
        assert!(!state.move_tab(0, 0), "a no-op does not move");
        assert!(!state.move_tab(0, 9), "out-of-range is rejected");
    }

    #[test]
    fn the_app_menu_is_clamped_with_its_own_height() {
        let mut state = State::default();
        state.viewport_w = 1280.0;
        state.viewport_h = 768.0;
        // Open near the bottom-right corner: the whole menu must stay on screen.
        state.open_app_menu(1270.0, 760.0);
        let (x, y) = state.app_menu.expect("menu opened");
        assert!(x + CONTEXT_MENU_W <= 1280.0, "menu stays inside horizontally");
        assert!(
            y + MENU_APP_H <= 768.0,
            "menu stays inside vertically: y={y} + h={MENU_APP_H} > 768"
        );
    }
}
