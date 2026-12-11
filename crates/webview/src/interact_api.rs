//! Public interaction methods on [`WebView`]: click, text input, keyboard, and cursor hit-testing.

use crate::interact::{
    ClickOutcome, CursorKind, KeyOutcome, append_text, backspace_text, cursor_for_node,
    cycle_select, find_ancestor_tag, find_focused, input_type, is_text_input, reset_form,
    resolve_label_control, select_radio, set_focus_marker, toggle_checkbox,
};
use crate::interact_form::{
    build_form_submission, input_dom_event, keyboard_dom_event, resolve_location_action,
    simple_dom_event, snapshot_data_url,
};
use crate::{WebError, WebView};
use megi_core::Document;
use megi_net::Url;
use megi_render::HostDomEvent;

impl WebView {
    /// Returns the appropriate cursor shape for CSS coordinates `(x, y)`.
    pub fn cursor_at(&self, x: f32, y: f32) -> CursorKind {
        let Some(frame) = self.frame.as_ref() else {
            return CursorKind::Default;
        };
        if self.is_point_over_video(x, y) {
            return CursorKind::Pointer;
        }
        if megi_display::find_link_at(&frame.document, &frame.hit_regions, x, y).is_some() {
            return CursorKind::Pointer;
        }
        let Some(node_id) = megi_display::hit_test(&frame.hit_regions, x, y) else {
            return CursorKind::Default;
        };
        cursor_for_node(&frame.document, node_id)
    }

    /// Returns whether a text `<input>` or `<textarea>` currently holds DOM focus.
    pub fn has_focused_input(&self) -> bool {
        let Some(frame) = self.frame.as_ref() else {
            return false;
        };
        find_focused(&frame.document).is_some_and(|id| is_text_input(&frame.document, id))
    }

    /// Dispatches a primary click at `(x, y)` in CSS pixels.
    pub fn click_at(&mut self, x: f32, y: f32) -> Result<ClickOutcome, WebError> {
        if self.handle_video_click(x, y) {
            return Ok(ClickOutcome::Updated);
        }
        let (base_url, hit_node, link_href, mut doc) = {
            let Some(frame) = self.frame.as_ref() else {
                return Ok(ClickOutcome::None);
            };
            let hit_node = megi_display::hit_test(&frame.hit_regions, x, y);
            let link_href = megi_display::find_link_at(&frame.document, &frame.hit_regions, x, y)
                .map(|l| l.href);
            (
                frame.url.clone(),
                hit_node,
                link_href,
                frame.document.clone(),
            )
        };

        let Some(raw_node) = hit_node else {
            return Ok(ClickOutcome::None);
        };

        // Resolve <label> to its associated control when clicked.
        let target = if let Some(label_id) = find_ancestor_tag(&doc, raw_node, &["label"]) {
            resolve_label_control(&doc, label_id).unwrap_or(raw_node)
        } else {
            raw_node
        };

        // Form controls take precedence over enclosing links.
        if let Some(ctrl_id) =
            find_ancestor_tag(&doc, target, &["input", "textarea", "select", "button"])
        {
            return self.handle_control_click(&mut doc, ctrl_id, &base_url);
        }

        // Plain <a href> navigation.
        if let Some(href) = link_href {
            let trimmed = href.trim();
            let lower = trimmed.to_ascii_lowercase();
            if !trimmed.is_empty()
                && !trimmed.starts_with('#')
                && !lower.starts_with("javascript:")
                && !lower.starts_with("mailto:")
            {
                let resolved = resolve_href_against(&base_url, trimmed);
                return Ok(ClickOutcome::NavigateLink(resolved));
            }
        }

        // Generic element click: focus marker + dispatch DOM "click" event for JS listeners.
        set_focus_marker(&mut doc, Some(target));
        let events = vec![simple_dom_event("click", true)];
        if let Some(url) = self.commit_snapshot(&doc, &base_url, events)? {
            return Ok(ClickOutcome::Navigated(url));
        }
        Ok(ClickOutcome::Updated)
    }

    fn handle_control_click(
        &mut self,
        doc: &mut Document,
        ctrl_id: megi_core::NodeId,
        base_url: &str,
    ) -> Result<ClickOutcome, WebError> {
        let tag = doc
            .node(ctrl_id)
            .as_element()
            .map(|el| el.local_name.clone())
            .unwrap_or_default();

        if tag == "select" {
            set_focus_marker(doc, Some(ctrl_id));
            cycle_select(doc, ctrl_id);
            let events = vec![
                simple_dom_event("focus", false),
                input_dom_event(None, "insertReplacementText"),
                simple_dom_event("change", true),
            ];
            if let Some(url) = self.commit_snapshot(doc, base_url, events)? {
                return Ok(ClickOutcome::Navigated(url));
            }
            return Ok(ClickOutcome::Updated);
        }

        if tag == "input" {
            let ty = input_type(doc, ctrl_id);
            match ty.as_str() {
                "checkbox" => {
                    set_focus_marker(doc, Some(ctrl_id));
                    toggle_checkbox(doc, ctrl_id);
                    let events = vec![
                        simple_dom_event("click", true),
                        input_dom_event(None, "insertReplacementText"),
                        simple_dom_event("change", true),
                    ];
                    if let Some(url) = self.commit_snapshot(doc, base_url, events)? {
                        return Ok(ClickOutcome::Navigated(url));
                    }
                    return Ok(ClickOutcome::Updated);
                }
                "radio" => {
                    set_focus_marker(doc, Some(ctrl_id));
                    select_radio(doc, ctrl_id);
                    let events = vec![
                        simple_dom_event("click", true),
                        input_dom_event(None, "insertReplacementText"),
                        simple_dom_event("change", true),
                    ];
                    if let Some(url) = self.commit_snapshot(doc, base_url, events)? {
                        return Ok(ClickOutcome::Navigated(url));
                    }
                    return Ok(ClickOutcome::Updated);
                }
                "submit" => {
                    return self.handle_submit_or_button(doc, ctrl_id, base_url, true);
                }
                "reset" => {
                    if let Some(form_id) = find_ancestor_tag(doc, ctrl_id, &["form"]) {
                        reset_form(doc, form_id);
                    }
                    set_focus_marker(doc, Some(ctrl_id));
                    let events = vec![simple_dom_event("click", true)];
                    if let Some(url) = self.commit_snapshot(doc, base_url, events)? {
                        return Ok(ClickOutcome::Navigated(url));
                    }
                    return Ok(ClickOutcome::Updated);
                }
                "button" => {
                    return self.handle_submit_or_button(doc, ctrl_id, base_url, false);
                }
                _ => {
                    set_focus_marker(doc, Some(ctrl_id));
                    let events = vec![
                        simple_dom_event("focus", false),
                        simple_dom_event("click", true),
                    ];
                    if let Some(url) = self.commit_snapshot(doc, base_url, events)? {
                        return Ok(ClickOutcome::Navigated(url));
                    }
                    return Ok(ClickOutcome::FocusedInput);
                }
            }
        }

        if tag == "textarea" {
            set_focus_marker(doc, Some(ctrl_id));
            let events = vec![
                simple_dom_event("focus", false),
                simple_dom_event("click", true),
            ];
            if let Some(url) = self.commit_snapshot(doc, base_url, events)? {
                return Ok(ClickOutcome::Navigated(url));
            }
            return Ok(ClickOutcome::FocusedInput);
        }

        // <button>: default type inside a <form> is "submit" (WHATWG HTML §4.10.6).
        let btn_type = doc
            .node(ctrl_id)
            .as_element()
            .and_then(|el| el.get_attribute("type"))
            .unwrap_or_else(|| "submit".to_owned())
            .trim()
            .to_ascii_lowercase();
        if btn_type == "reset" {
            if let Some(form_id) = find_ancestor_tag(doc, ctrl_id, &["form"]) {
                reset_form(doc, form_id);
            }
            set_focus_marker(doc, Some(ctrl_id));
            let events = vec![simple_dom_event("click", true)];
            if let Some(url) = self.commit_snapshot(doc, base_url, events)? {
                return Ok(ClickOutcome::Navigated(url));
            }
            return Ok(ClickOutcome::Updated);
        }
        let is_submit = btn_type != "button";
        self.handle_submit_or_button(doc, ctrl_id, base_url, is_submit)
    }

    fn handle_submit_or_button(
        &mut self,
        doc: &mut Document,
        ctrl_id: megi_core::NodeId,
        base_url: &str,
        submit_if_in_form: bool,
    ) -> Result<ClickOutcome, WebError> {
        set_focus_marker(doc, Some(ctrl_id));
        if submit_if_in_form
            && let Some(form_id) = find_ancestor_tag(doc, ctrl_id, &["form"])
            && let Some((target_url, post_body)) = build_form_submission(doc, form_id, base_url)
        {
            self.navigate_with_post(&target_url, post_body)?;
            return Ok(ClickOutcome::Navigated(target_url));
        }
        let events = vec![simple_dom_event("click", true)];
        if let Some(url) = self.commit_snapshot(doc, base_url, events)? {
            return Ok(ClickOutcome::Navigated(url));
        }
        Ok(ClickOutcome::Updated)
    }

    /// Inserts UTF-8 text into the currently focused `<input>` or `<textarea>`.
    pub fn type_text(&mut self, text: &str) -> Result<bool, WebError> {
        if text.is_empty() {
            return Ok(false);
        }
        let (base_url, mut doc) = {
            let Some(frame) = self.frame.as_ref() else {
                return Ok(false);
            };
            (frame.url.clone(), frame.document.clone())
        };
        let Some(focused) = find_focused(&doc) else {
            return Ok(false);
        };
        if !is_text_input(&doc, focused) || !append_text(&mut doc, focused, text) {
            return Ok(false);
        }
        let events = vec![input_dom_event(Some(text.to_owned()), "insertText")];
        let _ = self.commit_snapshot(&doc, &base_url, events)?;
        Ok(true)
    }

    /// Dispatches a control/navigation key (`Backspace`, `Enter`, `Escape`, etc.) to the focused element.
    pub fn key_down(
        &mut self,
        key: &str,
        code: &str,
        ctrl: bool,
        shift: bool,
        alt: bool,
        meta: bool,
    ) -> Result<KeyOutcome, WebError> {
        let (base_url, mut doc) = {
            let Some(frame) = self.frame.as_ref() else {
                return Ok(KeyOutcome::Ignored);
            };
            (frame.url.clone(), frame.document.clone())
        };
        let focused = find_focused(&doc);
        let editable = focused.is_some_and(|id| is_text_input(&doc, id));
        if !editable && self.handle_video_key(key) {
            return Ok(KeyOutcome::Updated);
        }
        let Some(focused) = focused else {
            return Ok(KeyOutcome::Ignored);
        };
        let tag = doc
            .node(focused)
            .as_element()
            .map(|el| el.local_name.clone())
            .unwrap_or_default();

        match key {
            "Escape" => {
                set_focus_marker(&mut doc, None);
                let events = vec![simple_dom_event("blur", false)];
                let _ = self.commit_snapshot(&doc, &base_url, events)?;
                Ok(KeyOutcome::Updated)
            }
            "Backspace" if editable => {
                if !backspace_text(&mut doc, focused) {
                    return Ok(KeyOutcome::Ignored);
                }
                let events = vec![
                    keyboard_dom_event(key, code, ctrl, shift, alt, meta),
                    input_dom_event(None, "deleteContentBackward"),
                ];
                let _ = self.commit_snapshot(&doc, &base_url, events)?;
                Ok(KeyOutcome::Updated)
            }
            "Enter" if editable && tag == "textarea" => {
                append_text(&mut doc, focused, "\n");
                let events = vec![
                    keyboard_dom_event(key, code, ctrl, shift, alt, meta),
                    input_dom_event(Some("\n".to_owned()), "insertLineBreak"),
                ];
                let _ = self.commit_snapshot(&doc, &base_url, events)?;
                Ok(KeyOutcome::Updated)
            }
            "Enter" if editable => {
                if let Some(form_id) = find_ancestor_tag(&doc, focused, &["form"])
                    && let Some((target_url, post_body)) =
                        build_form_submission(&doc, form_id, &base_url)
                {
                    self.navigate_with_post(&target_url, post_body)?;
                    return Ok(KeyOutcome::Navigated(target_url));
                }
                let events = vec![
                    keyboard_dom_event(key, code, ctrl, shift, alt, meta),
                    simple_dom_event("change", true),
                ];
                if let Some(url) = self.commit_snapshot(&doc, &base_url, events)? {
                    return Ok(KeyOutcome::Navigated(url));
                }
                Ok(KeyOutcome::Updated)
            }
            _ if editable => {
                let events = vec![keyboard_dom_event(key, code, ctrl, shift, alt, meta)];
                if let Some(url) = self.commit_snapshot(&doc, &base_url, events)? {
                    return Ok(KeyOutcome::Navigated(url));
                }
                Ok(KeyOutcome::Updated)
            }
            _ => Ok(KeyOutcome::Ignored),
        }
    }

    fn commit_snapshot(
        &mut self,
        doc: &Document,
        base_url: &str,
        events: Vec<HostDomEvent>,
    ) -> Result<Option<String>, WebError> {
        let data_url = snapshot_data_url(doc);
        let base_override = if base_url.starts_with("data:") {
            None
        } else {
            Some(base_url)
        };
        let (frame, location_actions) = self.render_with(
            &data_url,
            base_override,
            events,
            None,
            crate::RenderScope::Viewport,
        )?;
        let mut frame = frame;
        frame.url = base_url.to_owned();
        self.commit_frame(frame);

        if let Some(redirect) = resolve_location_action(&location_actions, base_url) {
            self.load(&redirect)?;
            return Ok(Some(redirect));
        }
        Ok(None)
    }
}

fn resolve_href_against(base_url: &str, href: &str) -> String {
    if let Ok(base) = Url::parse(base_url)
        && let Ok(joined) = base.join(href)
    {
        return joined.as_str().to_owned();
    }
    href.to_owned()
}
