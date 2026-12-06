//! Draining the worker: the shell side of the channel.
//!
//! Kept out of `state.rs` so the state module stays under the file cap; everything here is a
//! method on `State` and reaches its fields directly.

use std::sync::mpsc::TryRecvError;

use super::urls::{display_url, title_from_url};
use super::*;

const MAX_TIMEOUT_RETRIES: u8 = 3;

impl State {
    /// Drains the worker's finished navigations into the shell state.
    pub fn poll_navigation(&mut self) -> bool {
        let mut changed = false;
        let mut find_hits: Option<Vec<[f32; 4]>> = None;
        let mut download: Option<worker::DownloadPayload> = None;
        let mut devtools: Option<report::DevToolsReport> = None;
        let now = unix_seconds();
        if self.scrollbar_until > 0 && now >= self.scrollbar_until {
            self.scrollbar_until = 0;
            changed = true;
        }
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
        let mut retry_request: Option<(u64, String, u8)> = None;
        let typing = self.url_edit_focused;
        loop {
            let result = match self.results.try_recv() {
                Ok(res) => res,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.respawn_worker();
                    changed = true;
                    break;
                }
            };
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
            if result.band {
                if let Some(rgba) = result.rgba {
                    tab.insert_band(super::bands::Band {
                        top: result.region_top,
                        height: result.height,
                        rgba: std::sync::Arc::new(rgba),
                    });
                    changed = true;
                } else {
                    tab.bands.cancel();
                }
                continue;
            }
            tab.can_back = result.can_back;
            tab.can_forward = result.can_forward;
            if let Some(err) = &result.error {
                if classify_network_error(err) == NetworkErrorKind::Timeout
                    && tab.retry_attempts < MAX_TIMEOUT_RETRIES
                    && !tab.loaded_url.trim().is_empty()
                {
                    tab.retry_attempts += 1;
                    tab.loading = true;
                    retry_request = Some((tab.id, tab.loaded_url.clone(), tab.retry_attempts));
                    changed = true;
                    continue;
                }
                tab.nav_error = Some(err.clone());
            } else {
                tab.retry_attempts = 0;
                tab.web_input_focused = result.web_input_focused;
                tab.has_video = result.has_video;
                if let Some(rgba) = result.rgba {
                    tab.set_full_frame(
                        result.width,
                        result.content_height.max(result.height),
                        rgba,
                        result.reset_scroll,
                    );
                    if !result.video_frame {
                        if result.full_page {
                            tab.page_complete = true;
                        }
                        tab.links = result.links;
                        tab.controls = result.controls;
                    }
                }
                if !result.dom.is_empty() {
                    tab.dom = result.dom;
                }
                if result.timeline.is_some() {
                    tab.timeline = result.timeline;
                }
                if let Some((pixels, color)) = result.favicon {
                    tab.set_favicon(&pixels, color);
                }
                if let Some(url) = result.url {
                    let url_changed = tab.loaded_url != url;
                    if url_changed {
                        tab.page_complete = result.full_page;
                    }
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
            if !result.video_frame {
                tab.loading = false;
                if !result.full_page || !result.find_matches.is_empty() {
                    find_hits = Some(result.find_matches);
                }
                download = result.download;
                devtools = result.devtools;
            }
            changed = true;
        }
        if let Some((tab_id, retry_url, attempt)) = retry_request {
            self.nav.request(tab_id, &retry_url);
            self.show_toast(
                &format!("Reintentando conexión ({attempt}/{MAX_TIMEOUT_RETRIES})…"),
                0.0,
                2.0,
            );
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

    /// Replaces a dead worker thread/channel without discarding open tabs.
    pub(crate) fn respawn_worker(&mut self) {
        let (req_tx, req_rx) = channel::<NavRequest>();
        let (res_tx, res_rx) = channel::<NavResult>();
        let latest = Arc::new(Mutex::new(HashMap::new()));
        spawn_worker(res_tx, req_rx, Arc::clone(&latest));
        self.nav = NavSender {
            tx: Arc::new(Mutex::new(req_tx)),
            generations: Arc::new(Mutex::new(HashMap::new())),
            latest,
        };
        self.results = res_rx;
        let tab = self.tab_mut();
        tab.loading = false;
        tab.nav_error = Some("Proceso de página reiniciado tras cierre inesperado".to_owned());
        self.show_toast("Proceso de página recuperado", 0.0, 2.5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disconnected_worker_channel_respawns_cleanly() {
        let mut state = State::default();
        let (_dead_tx, dead_rx) = std::sync::mpsc::channel::<NavResult>();
        drop(_dead_tx);
        state.results = dead_rx;
        assert!(state.poll_navigation());
        assert!(state.tab().nav_error.is_some());
    }

    #[test]
    fn timeout_errors_auto_retry_up_to_three_times() {
        let mut state = State::default();
        let (tx, rx) = std::sync::mpsc::channel::<NavResult>();
        state.results = rx;
        state.tab_mut().loaded_url = "https://slow.example".to_owned();

        let make_err = |generation| NavResult {
            tab_id: 1,
            generation,
            url: None,
            title: None,
            can_back: false,
            can_forward: false,
            width: 0,
            height: 0,
            rgba: None,
            favicon: None,
            links: Vec::new(),
            controls: Vec::new(),
            web_input_focused: false,
            has_video: true,
            find_matches: Vec::new(),
            reset_scroll: false,
            download: None,
            dom: Vec::new(),
            content_height: 0,
            full_page: false,
            band: false,
            video_frame: false,
            region_top: 0,
            timeline: None,
            devtools: None,
            error: Some("request timed out".to_owned()),
        };

        for expected in 1..=3 {
            tx.send(make_err(state.nav.current(1))).unwrap();
            assert!(state.poll_navigation());
            assert_eq!(state.tab().retry_attempts, expected);
            assert!(state.tab().nav_error.is_none());
        }
        // Fourth failure exhausts automatic retries and surfaces the banner.
        tx.send(make_err(state.nav.current(1))).unwrap();
        assert!(state.poll_navigation());
        assert!(state.tab().nav_error.is_some());
        assert!(!state.tab().loading);
    }

    #[test]
    fn video_frame_updates_pixels_without_clearing_links_or_loading() {
        let mut state = State::default();
        let (tx, rx) = std::sync::mpsc::channel::<NavResult>();
        state.results = rx;
        state.tab_mut().links = vec![worker::LinkRegion {
            x: 1.0,
            y: 1.0,
            w: 10.0,
            h: 10.0,
            href: "https://example.test".to_owned(),
        }];
        state.tab_mut().loading = true;

        tx.send(NavResult {
            tab_id: 1,
            generation: state.nav.current(1),
            url: None,
            title: None,
            can_back: false,
            can_forward: false,
            width: 2,
            height: 2,
            rgba: Some([0, 255, 0, 255].repeat(4)),
            favicon: None,
            links: Vec::new(),
            controls: Vec::new(),
            web_input_focused: false,
            has_video: true,
            find_matches: Vec::new(),
            reset_scroll: false,
            download: None,
            dom: Vec::new(),
            content_height: 2,
            full_page: false,
            band: false,
            video_frame: true,
            region_top: 0,
            timeline: None,
            devtools: None,
            error: None,
        })
        .unwrap();

        assert!(state.poll_navigation());
        assert_eq!(state.tab().links.len(), 1);
        assert!(state.tab().loading);
        assert!(state.tab().has_video);
    }
}
