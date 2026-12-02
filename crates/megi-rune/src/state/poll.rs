//! Draining the worker: the shell side of the channel.
//!
//! Kept out of `state.rs` so the state module stays under the file cap; everything here is a
//! method on `State` and reaches its fields directly.

use super::*;

impl State {
    /// Drains the worker's finished navigations into the shell state.
    pub fn poll_navigation(&mut self) -> bool {
        let mut changed = false;
        let mut find_hits: Option<Vec<[f32; 4]>> = None;
        let mut download: Option<worker::DownloadPayload> = None;
        let mut devtools: Option<report::DevToolsReport> = None;
        let now = unix_seconds();
        if self
            .page_announcement
            .as_ref()
            .is_some_and(|(_, until)| now >= *until)
        {
            self.page_announcement = None;
            changed = true;
        }
        let mut visited: Option<(String, String)> = None;
        let mut announcement: Option<String> = None;
        let typing = self.url_edit_focused;
        while let Ok(result) = self.results.try_recv() {
            let superseded = result.generation < self.nav.current(result.tab_id);
            let Some(pos) = self.tabs.iter().position(|t| t.id == result.tab_id) else {
                continue;
            };
            let tab = &mut self.tabs[pos];
            if superseded {
                // An older frame must never replace the document a newer navigation is
                // about to deliver, but the focus ring still tracks the live view.
                tab.web_input_focused = result.web_input_focused;
                continue;
            }
            if result.generation < tab.generation {
                continue;
            }
            tab.generation = result.generation;
            tab.can_back = result.can_back;
            tab.can_forward = result.can_forward;
            if let Some(err) = &result.error {
                tab.nav_error = Some(err.clone());
            } else {
                tab.web_input_focused = result.web_input_focused;
                if let Some(rgba) = result.rgba {
                    tab.set_full_frame(result.width, result.height, rgba, result.reset_scroll);
                    tab.links = result.links;
                    tab.controls = result.controls;
                }
                if let Some((pixels, color)) = result.favicon {
                    tab.set_favicon(&pixels, color);
                }
                if let Some(url) = result.url {
                    let url_changed = tab.loaded_url != url;
                    tab.loaded_url = url.clone();
                    tab.title = result.title.clone().unwrap_or_else(|| title_from_url(&url));
                    if url_changed {
                        visited = Some((url.clone(), tab.title.clone()));
                        announcement = Some(format!("Página cargada: {}", tab.title));
                    }
                    if !typing && (tab.loading || url_changed) {
                        tab.url_edit.replace_text(display_url(&url));
                    }
                }
                tab.nav_error = None;
            }
            tab.loading = false;
            find_hits = Some(result.find_matches);
            download = result.download;
            devtools = result.devtools;
            changed = true;
        }
        if let Some(hits) = find_hits {
            self.apply_find_hits(hits);
        }
        if let Some(payload) = download {
            self.apply_download(payload);
            changed = true;
        }
        if let Some(report) = devtools {
            self.apply_devtools(report);
            changed = true;
        }
        if let Some((url, title)) = visited {
            self.record_visit(&url, &title, unix_seconds());
        }
        if let Some(message) = announcement {
            self.page_announcement = Some((message, unix_seconds() + 3));
        }
        changed
    }
}
