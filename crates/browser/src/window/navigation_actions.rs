//! Navigation applied from shell history and page-script actions (#1503, #1828, #2392).
//!
//! Split from `worker.rs` to keep that module below the 500-line cap (AGENTS.md §4).

use super::*;

impl WindowApp {
    /// Applies a back/forward navigation.
    ///
    /// When the target differs from the current document only by its fragment, the page is not
    /// reloaded: the current DOM snapshot is re-rendered with `hashchange` and `popstate`
    /// dispatched on `window` so SPA routers can react (#1503). Any other navigation falls back
    /// to a full render.
    pub(super) fn apply_history_navigation(
        &mut self,
        url: &megi_webview::net::Url,
        previous: Option<&megi_webview::net::Url>,
    ) {
        let same_document = previous.is_some_and(|current| current.cache_key() == url.cache_key());
        let fragment_changed = previous.and_then(|current| current.fragment()) != url.fragment();
        // #2392: process renderers keep a cached DOM too, so they must take the
        // same-document shortcut instead of reloading and losing hashchange/popstate.
        if crate::worker::can_patch_same_document(
            self.render_pool.is_some(),
            self.use_process_render,
            self.document.is_some(),
            same_document,
            fragment_changed,
        ) {
            let snapshot =
                crate::forms::snapshot_data_url(self.document.as_ref().expect("document present"));
            // Resolve relative resources against the target URL (same document as `previous`).
            let base = Some(url.as_str());
            let events: Vec<&str> = if url.fragment().is_some() {
                vec!["hashchange", "popstate"]
            } else {
                vec!["popstate"]
            };
            let request = self
                .store
                .begin_history_event_request(
                    &snapshot,
                    self.page_viewport_width(),
                    self.metrics.css_height,
                    base.as_deref(),
                    &events,
                )
                .with_raster_scale(self.raster_scale());
            self.send_render(request);
            self.input = url.as_str();
            self.update_title();
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            return;
        }
        self.start_navigation(url);
    }

    /// Applies `location.*` / History API requests queued by page scripts in the
    /// last render (#1828). Same-document state changes only rewrite the URL;
    /// actual navigations reuse the existing link/back/forward paths.
    pub(super) fn apply_script_navigation(
        &mut self,
        location_actions: Vec<megi_webview::render::LocationAction>,
        history_actions: Vec<megi_webview::render::HistoryAction>,
    ) {
        use megi_webview::render::{HistoryAction, LocationAction};
        for action in location_actions {
            let is_replace = matches!(action, LocationAction::Replace(_));
            match action {
                LocationAction::Assign(url) | LocationAction::Replace(url) => {
                    if let Ok(target) = megi_webview::net::Url::parse(&url) {
                        if is_replace && self.nav.replace_current(target.clone()) {
                            self.input = target.as_str();
                        } else {
                            self.navigate_to(target);
                        }
                    }
                }
                LocationAction::Reload => self.reload(),
            }
        }
        for action in history_actions {
            match action {
                HistoryAction::Back => self.go_back(),
                HistoryAction::Forward => self.go_forward(),
                HistoryAction::Go(0) => self.reload(),
                HistoryAction::Go(delta) => {
                    for _ in 0..delta.abs() {
                        if delta < 0 {
                            self.go_back();
                        } else {
                            self.go_forward();
                        }
                    }
                }
                // pushState/replaceState only change the URL/state for a
                // same-document navigation; the shell has no state store yet.
                HistoryAction::Push { url: Some(url), .. } => {
                    if let Ok(target) = megi_webview::net::Url::parse(&url) {
                        self.navigate_to(target);
                    }
                }
                HistoryAction::Replace { url: Some(url), .. } => {
                    if let Ok(target) = megi_webview::net::Url::parse(&url)
                        && self.nav.replace_current(target.clone())
                    {
                        self.input = target.as_str();
                    }
                }
                HistoryAction::Push { .. } | HistoryAction::Replace { .. } => {}
            }
        }
    }
}
