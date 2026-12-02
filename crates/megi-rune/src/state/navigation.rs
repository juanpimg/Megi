//! Navigation actions on the active tab.

use megi_webview::{WebView, WebViewOptions};

use super::State;
use super::static_pages::start_url;
use super::urls::{display_url, normalize_url_with, title_from_url};
use super::worker::{FrameParts, PAGE_H, PAGE_W};

impl State {
    pub fn navigate(&mut self, url: &str) {
        let target = if url.trim().is_empty() {
            start_url()
        } else {
            normalize_url_with(url, self.settings.search_engine.prefix())
        };
        self.clear_hover();
        self.highlight_node = None;
        let tab = self.tab_mut();
        tab.nav_error = None;
        tab.retry_attempts = 0;
        tab.loaded_url = target.clone();
        tab.url_edit.replace_text(display_url(&target));
        tab.title = title_from_url(&target);
        tab.loading = true;
        tab.page_complete = false;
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
