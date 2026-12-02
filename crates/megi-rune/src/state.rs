//! Application state: embedded Megi webview per tab, navigation, shortcuts, and hit-testing.

mod bookmark_actions;
mod bookmarks;
mod devtools;
mod download_actions;
mod downloads;
mod find;
mod geometry;
mod help_actions;
mod history;
mod history_actions;
mod hover;
mod input;
mod poll;
pub(crate) mod prefs;
mod report;
mod scroll;
mod settings;
mod settings_actions;
mod tab_drag;
mod tabs;
mod toast;
mod urls;
mod viewport;
mod worker;

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use megi_webview::{CursorKind, WebView, WebViewOptions};
use rune::Tx;

use tabs::initial_tab;
use urls::{display_url, normalize_url_with, title_from_url};
use worker::{FrameParts, NavRequest, NavResult, spawn_worker, start_url};

pub use devtools::DevToolsTab;
pub use downloads::Downloads;
pub use history::{ClearRange, unix_now_secs};
pub use input::{on_key, on_shortcut};
pub use settings::{Settings, Theme};
pub use tab_drag::TabDrag;
pub use tabs::{CONTEXT_MENU_H, CONTEXT_MENU_W, MAX_TABS, MENU_4_H, Tab};
pub use urls::{UrlSecurity, resolve_href, url_security};
pub use worker::{LinkRegion, NavSender, PAGE_H, PAGE_W};

/// Whole UI state owned by `rune::run` and passed to `view`.
pub struct State {
    pub tabs: Vec<Tab>,
    pub active_tab: usize,
    /// Current tab-strip drag, if any.
    pub tab_drag: Option<TabDrag>,
    next_tab_id: u64,
    pub nav: NavSender,
    results: Receiver<NavResult>,
    pub viewport_w: f32,
    viewport_h: f32,
    pub page_rect: [f32; 4],
    /// Last container rect the page was laid out in, kept so a zoom change can re-request
    /// the viewport without waiting for another layout pass.
    page_container: [f32; 4],
    pub hover_link: bool,
    pub hover_cursor: CursorKind,
    pub hover_url: Option<String>,
    hover_link_idx: Option<usize>,
    desired_viewport: Option<(u32, u32)>,
    pending_resize: Option<(u32, u32, f64)>,
    pub context_menu: Option<(String, f32, f32)>,
    pub tab_context_menu: Option<(u64, f32, f32)>,
    pub app_menu: Option<(f32, f32)>,
    pub last_closed_url: Option<String>,
    pub last_copied_url: Option<String>,
    pub toast: Option<(String, f64)>,
    /// What a screen reader should announce after a page commits: the title it just loaded.
    ///
    /// The toast is for actions the user took; this one is for the document under their hands,
    /// which is the difference between "Marcador añadido" and "Página cargada: Rust".
    pub page_announcement: Option<(String, u64)>,
    /// Key of the element holding focus, captured by tests through `Tx::focused`.
    #[cfg(test)]
    pub focus_probe: Option<String>,
    /// Whether the address bar owns keyboard focus, so navigation results keep the draft.
    pub url_edit_focused: bool,
    /// Whether the find-in-page bar is visible.
    pub find_bar_open: bool,
    /// Current find-in-page query.
    pub find_query: String,
    /// Editable find query field.
    pub find_edit: rune::TextEdit,
    /// Saved pages.
    pub bookmarks: bookmarks::Bookmarks,
    /// Visit log.
    pub history: history::History,
    /// Where the visit log lives on disk.
    pub(crate) history_path: std::path::PathBuf,
    /// Whether the history panel is open.
    pub history_open: bool,
    /// Search field of the history panel.
    pub history_query: String,
    /// Editable search field of the history panel.
    pub history_edit: rune::TextEdit,
    /// Where the store lives on disk.
    pub(crate) bookmarks_path: std::path::PathBuf,
    /// Whether the bookmarks panel is open.
    pub bookmarks_open: bool,
    /// Saved downloads, newest first.
    pub downloads: Downloads,
    pub(crate) downloads_path: std::path::PathBuf,
    /// Directory a download is written to.
    pub(crate) downloads_dir: std::path::PathBuf,
    /// Whether the downloads panel is showing.
    pub downloads_open: bool,
    /// Last failure, shown in the panel.
    pub downloads_error: Option<String>,
    /// Persisted preferences.
    pub settings: Settings,
    pub(crate) settings_path: std::path::PathBuf,
    /// Whether the settings panel is showing.
    pub settings_open: bool,
    /// Whether the keyboard-shortcut reference is showing.
    pub help_open: bool,
    /// Whether the shell hides toolbar and tab strip (`F11`).
    pub fullscreen: bool,
    /// Observability of the last committed frame, for the devtools panel.
    pub devtools: Option<report::DevToolsReport>,
    /// Whether the devtools panel is showing.
    pub devtools_open: bool,
    /// Devtools tab currently selected.
    pub devtools_tab: DevToolsTab,
    /// Hits of the current query as `(x, y, width, height)` in CSS pixels.
    pub find_matches: Vec<[f32; 4]>,
    /// Index of the hit the shell treats as current.
    pub find_active: usize,
    /// Page zoom factor (1.0 = 100%).
    pub zoom: f32,
    /// Animation phase for the loading bar (0.0..1.0), incremented while loading.
    pub loading_phase: f64,
    /// Spring every chrome transition animates with (`INSTANT` under reduced motion).
    pub motion: rune::Spring,
}

impl Default for State {
    fn default() -> Self {
        let (req_tx, req_rx) = channel::<NavRequest>();
        let (res_tx, res_rx) = channel::<NavResult>();
        spawn_worker(res_tx, req_rx);

        let mut state = Self {
            tabs: vec![initial_tab(1)],
            active_tab: 0,
            tab_drag: None,
            next_tab_id: 2,
            nav: NavSender {
                tx: Arc::new(Mutex::new(req_tx)),
                generations: Arc::new(Mutex::new(HashMap::new())),
            },
            results: res_rx,
            viewport_w: 1280.0,
            viewport_h: 800.0,
            page_rect: [0.0; 4],
            page_container: [0.0; 4],
            hover_link: false,
            hover_cursor: CursorKind::Default,
            hover_url: None,
            hover_link_idx: None,
            desired_viewport: None,
            pending_resize: None,
            context_menu: None,
            tab_context_menu: None,
            app_menu: None,
            last_closed_url: None,
            last_copied_url: None,
            toast: None,
            page_announcement: None,
            #[cfg(test)]
            focus_probe: None,
            url_edit_focused: false,
            find_bar_open: false,
            find_query: String::new(),
            find_edit: rune::TextEdit::default(),
            bookmarks: bookmarks::Bookmarks::default(),
            history: history::History::default(),
            history_path: std::path::PathBuf::new(),
            history_open: false,
            history_query: String::new(),
            history_edit: rune::TextEdit::default(),
            bookmarks_path: std::path::PathBuf::new(),
            bookmarks_open: false,
            downloads: Downloads::default(),
            downloads_path: std::path::PathBuf::new(),
            downloads_dir: Downloads::default_dir(),
            downloads_open: false,
            downloads_error: None,
            settings: Settings::default(),
            settings_path: std::path::PathBuf::new(),
            settings_open: false,
            help_open: false,
            fullscreen: false,
            devtools: None,
            devtools_open: false,
            devtools_tab: DevToolsTab::default(),
            find_matches: Vec::new(),
            find_active: 0,
            zoom: 1.0,
            loading_phase: 0.0,
            motion: prefs::motion(),
        };
        state.downloads_path = Downloads::default_path();
        state.settings_path = Settings::default_path();
        state.load_settings();
        state.load_bookmarks();
        state.load_history();
        state.load_downloads();
        state
    }
}

impl State {
    /// The tab the user is looking at.
    pub fn tab(&self) -> &Tab {
        self.tab_at(self.active_tab).expect("the active tab exists")
    }
    /// The tab the user is looking at, for editing.
    pub fn tab_mut(&mut self) -> &mut Tab {
        let i = self.active_tab;
        &mut self.tabs[i]
    }
    /// How many tabs are open.
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }
    /// The tab at `index` in strip order, if a tab is still there.
    pub fn tab_at(&self, index: usize) -> Option<&Tab> {
        self.tabs.get(index)
    }
    /// Walks the tab strip in strip order, flagging the active tab.
    pub fn tab_strip(&self) -> impl Iterator<Item = (bool, &Tab)> {
        let active = self.active_tab;
        self.tabs
            .iter()
            .enumerate()
            .map(move |(i, tab)| (i == active, tab))
    }
    pub fn can_add_tab(&self) -> bool {
        self.tab_count() < MAX_TABS
    }
    /// Toggles fullscreen mode (`F11`), hiding chrome bars.
    pub fn toggle_fullscreen(&mut self) {
        self.fullscreen = !self.fullscreen;
        let msg = if self.fullscreen {
            "Pantalla completa (F11 para salir)"
        } else {
            "Saliste de pantalla completa"
        };
        self.show_toast(msg, 0.0, 2.0);
    }
    /// Whether the chrome is currently hidden in fullscreen mode.
    #[must_use]
    pub const fn is_fullscreen(&self) -> bool {
        self.fullscreen
    }
    /// Opens an HTML-escaped view of the current page metadata/URL in a new tab (`Ctrl+U`).
    pub fn view_page_source(&mut self) {
        let url = self.tab().loaded_url.clone();
        let title = self.tab().title.clone();
        let esc = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        let html = format!(
            "<!doctype html><html><head><meta charset='utf-8'><title>Código: {}</title>\
             <style>body{{background:#141417;color:#e6e6eb;font-family:monospace;padding:16px}}\
             pre{{white-space:pre-wrap;word-break:break-word}}</style></head>\
             <body><h3>Código fuente — {}</h3><pre>URL: {}\nTítulo: {}\n</pre></body></html>",
            esc(&title),
            esc(&url),
            esc(&url),
            esc(&title)
        );
        self.new_tab_with_url(&format!("data:text/html;charset=utf-8,{html}"));
    }
    pub fn toggle_app_menu_right(&mut self) {
        if self.app_menu.is_some() {
            self.close_app_menu();
            return;
        }
        let x = if self.viewport_w > 0.0 {
            self.viewport_w - CONTEXT_MENU_W - 20.0
        } else {
            1000.0
        };
        self.open_app_menu(x, 42.0);
    }
    pub fn has_any_menu_open(&self) -> bool {
        self.context_menu.is_some() || self.tab_context_menu.is_some() || self.app_menu.is_some()
    }
    pub fn dismiss_open_menu(&mut self) -> bool {
        if self.context_menu.is_some() {
            self.close_context_menu();
            return true;
        }
        if self.tab_context_menu.is_some() {
            self.close_tab_context_menu();
            return true;
        }
        if self.app_menu.is_some() {
            self.close_app_menu();
            return true;
        }
        false
    }
    pub fn scrollbar_metrics(&self) -> Option<(f32, f32)> {
        let tab = self.tab();
        let max_scroll = tab.max_scroll_y();
        if max_scroll <= 0.0 {
            return None;
        }
        let track_h = self.page_rect[3].max(80.0);
        let ratio = (tab.viewport_h as f32 / tab.content_h.max(1) as f32).clamp(0.08, 1.0);
        let thumb_h = (track_h * ratio).max(28.0);
        let progress = (tab.scroll_y / max_scroll).clamp(0.0, 1.0);
        let thumb_y = progress * (track_h - thumb_h);
        Some((thumb_y, thumb_h))
    }

    pub fn open_find_bar(&mut self) {
        self.find_bar_open = true;
        self.find_query.clear();
    }

    pub fn close_find_bar(&mut self) {
        self.find_bar_open = false;
        self.find_query.clear();
        self.find_matches.clear();
        self.find_active = 0;
    }

    /// True while the shell still owes the worker a viewport update.
    #[cfg(test)]
    pub fn viewport_request_pending(&self) -> bool {
        self.desired_viewport.is_some()
    }

    /// Records laid-out page box and tracks target dimensions for debounced resize.
    pub fn on_page_layout(&mut self, rect: [f32; 4]) {
        self.page_rect = rect;
        if rect[2] < 160.0 || rect[3] < 120.0 {
            return;
        }
        self.page_container = rect;
        // Zoom shrinks the CSS viewport: the frame is then painted into the same
        // container with `fit`, so every glyph grows by exactly the zoom factor.
        let zoom = self.zoom.clamp(0.25, 4.0);
        let target_w = ((rect[2] / zoom).round() as u32).clamp(320, 2560);
        let target_h = ((rect[3] / zoom).round() as u32).clamp(200, 1600);
        let tab = self.tab_mut();
        if tab.viewport_h.abs_diff(target_h) >= 4 {
            tab.viewport_h = target_h;
            tab.refresh_slice();
        }
        let dw = target_w.abs_diff(tab.content_w);
        if dw >= 24 {
            self.desired_viewport = Some((target_w, target_h));
        } else {
            self.desired_viewport = None;
            self.pending_resize = None;
        }
    }

    fn pump_debounced_resize(&mut self, clock: f64) -> bool {
        let Some((w, h)) = self.desired_viewport else {
            return false;
        };
        if self.tab().loading || self.tab().web_input_focused {
            // Re-rendering the page drops the caret and the draft typed into it.
            return false;
        }
        match self.pending_resize {
            Some((pw, ph, until)) if pw == w && ph == h => {
                if clock >= until {
                    self.desired_viewport = None;
                    self.pending_resize = None;
                    let id = self.tab().id;
                    self.nav.resize(id, w, h);
                    return true;
                }
            }
            _ => {
                self.pending_resize = Some((w, h, clock + 0.18));
            }
        }
        false
    }

    pub fn navigate(&mut self, url: &str) {
        let target = if url.trim().is_empty() {
            start_url()
        } else {
            normalize_url_with(url, self.settings.search_engine.prefix())
        };
        self.clear_hover();
        let tab = self.tab_mut();
        tab.nav_error = None;
        tab.loaded_url = target.clone();
        tab.url_edit.replace_text(display_url(&target));
        tab.title = title_from_url(&target);
        tab.loading = true;
        let id = tab.id;
        self.apply_host_zoom(&target);
        self.nav.request(id, &target);
    }

    pub fn back(&mut self) {
        if !self.tab().can_back {
            return;
        }
        self.clear_hover();
        let id = self.tab().id;
        self.tab_mut().loading = true;
        self.nav.back(id);
    }

    pub fn forward(&mut self) {
        if !self.tab().can_forward {
            return;
        }
        self.clear_hover();
        let id = self.tab().id;
        self.tab_mut().loading = true;
        self.nav.forward(id);
    }

    pub fn reload(&mut self) {
        // A failed load leaves the engine without that document, so `reload` would
        // return the previous page; re-request the URL that actually failed.
        if self.tab().nav_error.is_some() {
            let target = self.tab().loaded_url.clone();
            self.navigate(&target);
            return;
        }
        self.clear_hover();
        let id = self.tab().id;
        let tab = self.tab_mut();
        tab.loading = true;
        self.nav.reload(id);
    }

    pub fn dismiss_error(&mut self) {
        self.tab_mut().nav_error = None;
    }

    pub fn commit_url_bar(&mut self) {
        let typed = self.tab().url_edit.text.clone();
        self.navigate(&typed);
    }

    pub fn restore_url_bar(&mut self) {
        let display = display_url(&self.tab().loaded_url);
        let tab = self.tab_mut();
        tab.url_edit.replace_text(display);
        tab.nav_error = None;
    }

    /// Synchronously applies a navigation on the active tab for tests and snapshots.
    pub fn navigate_blocking(&mut self, url: &str) {
        let mut opts = WebViewOptions::new(PAGE_W, PAGE_H).expect("valid viewport dimensions");
        opts.full_page = true;
        let mut web = WebView::new(opts).expect("engine initialises");
        match web.load(url) {
            Ok(_) => {
                let parts = web
                    .with_frame(|frame| FrameParts::read(&web, frame))
                    .expect("frame just loaded");
                self.tab_mut().apply_frame(parts, &web);
            }
            Err(e) => {
                self.tab_mut().nav_error = Some(format!("{e}"));
            }
        }
    }
}

/// Rune `poll` callback: drains worker results, debounced resizes, and expires toasts.
pub fn poll(s: &mut State, clock: f64, _tx: &mut Tx) -> bool {
    let mut changed = s.poll_navigation();
    changed |= s.sync_find_query();
    changed |= s.sync_history_query();
    changed |= s.pump_debounced_resize(clock);
    changed |= s.expire_toast(clock);
    // Animate the loading bar while a page is loading.
    if s.tab().loading {
        s.loading_phase = (s.loading_phase + 0.03).fract();
        changed = true;
    } else {
        s.loading_phase = 0.0;
    }
    changed
}

/// Seconds since the Unix epoch, for the visit log.
fn unix_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}
