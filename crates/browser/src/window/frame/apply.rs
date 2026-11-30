//! Worker coordination: render requests, generation-based message draining,
//! navigation-triggered renders and debounced resize scheduling.

use super::super::*;

impl WindowApp {
    /// Applies all pending worker messages; returns whether the view changed.
    pub(in crate::window) fn drain_worker_messages(&mut self) -> bool {
        let mut applied = false;
        let mut messages = Vec::new();
        if let Some(pool) = &mut self.render_pool {
            messages.extend(pool.drain_messages());
        }
        while let Some(message) = self.process_messages.pop_front() {
            messages.push(message);
        }
        if let Some(pool) = &mut self.process_pool {
            for (pending_gen, response) in pool.drain_tagged() {
                match response {
                    Ok(response) => {
                        let frame = crate::ipc::ProcessFrame::from_response(response);
                        match frame.to_render_frame(0) {
                            Ok(rendered) => {
                                messages.push(crate::worker::WorkerMessage::Frame(rendered))
                            }
                            Err(error) => messages.push(crate::worker::WorkerMessage::Failed {
                                generation: frame.response.generation,
                                message: error.to_string(),
                            }),
                        }
                    }
                    Err(error) => {
                        if let Some(generation) = pending_gen {
                            messages.push(crate::worker::WorkerMessage::Failed {
                                generation,
                                message: error.to_string(),
                            });
                        } else {
                            self.error = Some(error.to_string());
                        }
                    }
                }
            }
        }
        let mut sync_find = false;
        let mut rebuild_focus = false;
        for message in messages {
            if !self.store.accept(message) {
                continue; // stale generation
            }
            applied = true;
            match self.store.frame() {
                Some(frame) => {
                    rebuild_focus = true;
                    self.error = None;
                    self.render_pending = false;
                    self.content_capped = frame.capped;
                    self.links = frame.links.clone();
                    self.doc_title = frame.title.clone();
                    if !frame.document_url.starts_with("data:") {
                        let title = frame
                            .title
                            .clone()
                            .unwrap_or_else(|| frame.document_url.clone());
                        let logical = self.recent_history.record(&title, &frame.document_url);
                        self.tabs.active_mut().history_log.record(
                            &title,
                            &frame.document_url,
                            logical,
                        );
                    }
                    self.frame_scripts_executed = frame.scripts_executed;
                    self.frame_timers_pending = frame.script_timers_pending;
                    self.frame_warnings = frame.warnings;
                    self.frame_script_errors = frame.script_errors;
                    self.forms = frame.forms.clone();
                    self.find_rects = frame.find_rects.clone();
                    if self.find_editing && !self.find.query().is_empty() {
                        self.find.set_matches(frame.find_matches.clone());
                        sync_find = true;
                    }
                    // A patched-DOM render has a data: document URL: keep the real page URL
                    // in history/`input` (only store redirects for normal renders).
                    let patched_render = frame.document_url.starts_with("data:");
                    if !patched_render {
                        self.editor = None;
                        self.release_button = None;
                    }
                    self.scroll.set_content_height(frame.content_height);
                    // Auto-refresh only when the page ran scripts and left timers pending;
                    // one-shot: the next frame re-arms it or clears it (no loops otherwise).
                    if self
                        .refresh
                        .should_refresh(frame.scripts_executed, frame.script_timers_pending)
                    {
                        self.refresh.schedule(Instant::now());
                    } else {
                        self.refresh.clear();
                    }
                    // Server redirects: the final URL replaces the requested history entry.
                    if !patched_render
                        && let Ok(final_url) = megi_webview::net::Url::parse(&frame.document_url)
                        && self.nav.current() != Some(&final_url)
                        && self.nav.replace_current(final_url.clone())
                    {
                        self.input = final_url.as_str();
                    }
                    // Take unique ownership of the frame's Document (`strong_count == 1`) so live
                    // form edits mutate in-place via `Arc::make_mut` without cloning the DOM (#2199).
                    // #1828: consume navigation requests emitted by page scripts
                    // during this render (location.*, history.*).
                    let script_location_actions = frame.location_actions.clone();
                    let script_history_actions = frame.history_actions.clone();
                    // Capture the URL before `take_frame_document` ends the `store` borrow.
                    let frame_document_url = frame.document_url.clone();
                    self.document = self.store.take_frame_document();
                    // #2384: decode the applied page's real favicon once and cache it
                    // by origin, so tab strip/rail/sidebar stop drawing only fallback dots.
                    let favicon_url = if frame_document_url.starts_with("data:") {
                        self.input.clone()
                    } else {
                        frame_document_url
                    };
                    if let Some(document) = self.document.as_deref() {
                        super::favicons::cache_frame_favicon(
                            &mut self.favicons,
                            document,
                            &favicon_url,
                            &self.render_options,
                        );
                    }
                    self.live_forms.on_frame_applied();
                    self.apply_script_navigation(script_location_actions, script_history_actions);
                }
                None => {
                    self.render_pending = false;
                    self.error = self.store.take_error();
                    // A failed render must not keep auto-refreshing (error loop).
                    self.refresh.clear();
                    if let Some(error) = &self.error {
                        eprintln!("megi: {error}");
                    }
                }
            }
            if sync_find {
                sync_find = false;
                self.scroll_to_current_find();
            }
        }
        if applied {
            // Rebuild the keyboard focus list for the new DOM, keeping focus when the same
            // target survived the render. Done here, after the `frame` borrow ended (#1517).
            if rebuild_focus {
                self.rebuild_focus_targets();
            }
            self.update_title();
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            // Release a pressed button visual state once its frame is on screen.
            if let Some(form_id) = self.release_button.take() {
                self.apply_form_patch(Some(form_id), None, None, false);
            }
        }
        applied
    }
}
