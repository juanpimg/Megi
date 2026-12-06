//! Page scroll, pointer click dispatch, and keyboard routing for `megi-rune`.

use rune::{Key, KeyEvent, Mods, Tx};

use super::State;

impl State {
    /// Scrolls the active tab vertically by `delta` CSS pixels (positive = scroll down).
    pub fn scroll_by(&mut self, delta: f32) -> bool {
        let tab = self.tab_mut();
        let max_y = tab.max_scroll_y();
        if max_y <= 0.0 || delta == 0.0 {
            return false;
        }
        let next = (tab.scroll_y + delta).clamp(0.0, max_y);
        if (next - tab.scroll_y).abs() < 0.5 {
            return false;
        }
        tab.scroll_y = next;
        tab.refresh_slice();
        self.request_band();
        self.scrollbar_until = super::unix_seconds() + 2;
        self.clear_hover();
        true
    }

    /// Scrolls the active tab to an absolute vertical offset in CSS pixels.
    pub fn scroll_to(&mut self, y: f32) -> bool {
        let tab = self.tab_mut();
        let max_y = tab.max_scroll_y();
        let next = y.clamp(0.0, max_y);
        if (next - tab.scroll_y).abs() < 0.5 {
            return false;
        }
        tab.scroll_y = next;
        tab.refresh_slice();
        self.request_band();
        self.scrollbar_until = super::unix_seconds() + 2;
        self.clear_hover();
        true
    }

    /// Asks the worker for the next band covering the visible range or its prefetch.
    fn request_band(&mut self) {
        let request = {
            let tab = self.tab_mut();
            tab.missing_band().map(|(top, height)| {
                tab.begin_band(top);
                (tab.id, top, height)
            })
        };
        if let Some((id, top, height)) = request {
            self.nav.region(id, top, height);
        }
    }

    /// Scrolls by `pages` viewports (90% of viewport height per page).
    pub fn scroll_page(&mut self, pages: f32) -> bool {
        let step = (self.tab().viewport_h as f32 * 0.9).max(48.0);
        self.scroll_by(step * pages)
    }

    /// Dispatches a pointer click at local element coordinates `(local_x, local_y)`.
    pub fn click_page_local(&mut self, local_x: f32, local_y: f32, new_tab: bool, now: f64) {
        self.close_context_menu();
        if new_tab && let Some(url) = self.link_at_local(local_x, local_y) {
            if !self.new_tab_with_url(&url) {
                self.show_toast("Máximo de pestañas alcanzado", now, 2.0);
            }
            return;
        }
        let Some((css_x, css_y)) = self.css_point(local_x, local_y) else {
            return;
        };
        let id = self.tab().id;
        self.nav.click(id, css_x, css_y);
    }

    /// Sends UTF-8 text to the currently focused `<input>` or `<textarea>` in the active tab.
    pub fn type_in_web(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let id = self.tab().id;
        self.nav.type_text(id, text);
    }

    /// Sends a control key (`Backspace`, `Enter`, `Escape`, etc.) to the active tab's WebView.
    pub fn key_in_web(&mut self, key: &str, code: &str, mods: Mods) {
        let id = self.tab().id;
        self.nav.key_down(id, key, code, mods);
    }
}

/// Browser-level shortcuts that must win over a focused text field.
///
/// The root view wires this as an `on_key_preview`, so `Ctrl+H`, `Ctrl+J`, `Ctrl+D`,
/// `Ctrl+Shift+O`, `Ctrl+L` and friends work while the address bar or a page input owns
/// the keyboard. Returning `true` consumes the key before text editing.
pub fn on_shortcut(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let mods = event.mods;
    if let Key::Command(c) = &event.key
        && mods.primary()
    {
        match c.to_ascii_lowercase() {
            't' if !mods.shift => {
                s.new_tab();
                return true;
            }
            'n' if !mods.shift => {
                s.open_new_window();
                return true;
            }
            'w' => {
                let id = s.tab().id;
                s.close_tab(id);
                return true;
            }
            't' if mods.shift => {
                s.reopen_last_closed();
                return true;
            }
            'i' if mods.shift => {
                s.toggle_devtools();
                return true;
            }
            'l' => {
                s.tab_mut().web_input_focused = false;
                tx.focus("url-input", true);
                // `on_focus_change` only fires on the transition, so a second
                // Ctrl+L while the bar is already focused would keep the old
                // caret instead of selecting the URL again.
                let len = s.tab().url_edit.text.len();
                s.tab_mut().url_edit.set_selection(0, len);
                return true;
            }
            'f' => {
                s.open_find_bar();
                return true;
            }
            'd' => {
                let was = s.current_is_bookmarked();
                s.toggle_bookmark();
                s.show_toast(
                    if was {
                        "Marcador eliminado"
                    } else {
                        "Marcador añadido"
                    },
                    0.0,
                    2.0,
                );
                return true;
            }
            'h' => {
                s.toggle_history_panel();
                return true;
            }
            'j' => {
                s.toggle_downloads_panel();
                return true;
            }
            'o' if mods.shift => {
                s.toggle_bookmarks_panel();
                return true;
            }
            ',' => {
                s.toggle_settings_panel();
                return true;
            }
            '?' => {
                s.toggle_help_panel();
                return true;
            }
            '/' if mods.shift => {
                s.toggle_help_panel();
                return true;
            }
            'r' => {
                s.reload();
                return true;
            }
            '+' | '=' => {
                s.zoom_in();
                return true;
            }
            '-' => {
                s.zoom_out();
                return true;
            }
            '0' => {
                s.zoom_reset();
                return true;
            }
            'u' if !mods.shift => {
                s.view_page_source();
                return true;
            }
            '1'..='8' if !mods.shift => {
                let index = c.to_digit(10).unwrap_or(1) as usize - 1;
                s.select_tab_at(index);
                return true;
            }
            '9' if !mods.shift => {
                let last = s.tabs.len().saturating_sub(1);
                s.select_tab_at(last);
                return true;
            }
            _ => {}
        }
    }

    // Ctrl+Tab / Ctrl+Shift+Tab walk the tab strip without leaving the page.
    if let Key::Tab = event.key
        && mods.ctrl
    {
        s.cycle_tab(if mods.shift { -1 } else { 1 });
        return true;
    }

    match &event.key {
        Key::Left if mods.alt => {
            s.back();
            true
        }
        Key::Right if mods.alt => {
            s.forward();
            true
        }
        Key::Function(5) => {
            s.reload();
            true
        }
        Key::Function(11) => {
            s.toggle_fullscreen();
            true
        }
        _ => false,
    }
}

/// Web-input typing, page scroll and the remaining non-shortcut keys.
pub fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if on_shortcut(s, event, tx) {
        return true;
    }
    if s.help_open && matches!(event.key, Key::Escape) {
        s.close_help_panel();
        return true;
    }
    let mods = event.mods;

    // Route typing and edit keys to a focused web <input>/<textarea>.
    if s.tab().web_input_focused {
        match &event.key {
            Key::Text(t) if !mods.ctrl && !mods.cmd => {
                s.type_in_web(t);
                return true;
            }
            Key::Backspace => {
                s.key_in_web("Backspace", "Backspace", mods);
                return true;
            }
            Key::Delete => {
                s.key_in_web("Delete", "Delete", mods);
                return true;
            }
            Key::Left if !mods.alt => {
                s.key_in_web("ArrowLeft", "ArrowLeft", mods);
                return true;
            }
            Key::Right if !mods.alt => {
                s.key_in_web("ArrowRight", "ArrowRight", mods);
                return true;
            }
            Key::Up if !mods.alt => {
                s.key_in_web("ArrowUp", "ArrowUp", mods);
                return true;
            }
            Key::Down if !mods.alt => {
                s.key_in_web("ArrowDown", "ArrowDown", mods);
                return true;
            }
            Key::Home => {
                s.key_in_web("Home", "Home", mods);
                return true;
            }
            Key::End => {
                s.key_in_web("End", "End", mods);
                return true;
            }
            Key::Enter => {
                s.key_in_web("Enter", "Enter", mods);
                return true;
            }
            Key::Escape => {
                // A focused web input keeps Escape for the page (it may close its own popup),
                // but the shell's panels are above the page, so they win when one is open.
                if dismiss_open_panel(s) {
                    s.tab_mut().web_input_focused = false;
                    return true;
                }
                s.tab_mut().web_input_focused = false;
                s.key_in_web("Escape", "Escape", mods);
                return true;
            }
            _ => {}
        }
    }

    if !s.tab().web_input_focused && s.tab().has_video && !mods.ctrl && !mods.cmd && !mods.alt {
        match &event.key {
            Key::Text(t)
                if matches!(
                    t.as_str(),
                    " " | "k"
                        | "K"
                        | "j"
                        | "J"
                        | "l"
                        | "L"
                        | "m"
                        | "M"
                        | "f"
                        | "F"
                        | "0"
                        | "1"
                        | "2"
                        | "3"
                        | "4"
                        | "5"
                        | "6"
                        | "7"
                        | "8"
                        | "9"
                ) =>
            {
                s.key_in_web(t, t, mods);
                return true;
            }
            Key::Left => {
                s.key_in_web("ArrowLeft", "ArrowLeft", mods);
                return true;
            }
            Key::Right => {
                s.key_in_web("ArrowRight", "ArrowRight", mods);
                return true;
            }
            _ => {}
        }
    }

    match &event.key {
        Key::Escape if s.find_bar_open => {
            s.close_find_bar();
            true
        }
        Key::Escape if s.dismiss_open_menu() => true,
        Key::Escape if dismiss_open_panel(s) => true,
        Key::Escape => {
            if s.tab().has_video {
                s.key_in_web("Escape", "Escape", mods);
            }
            s.restore_url_bar();
            true
        }
        Key::Down => s.scroll_by(48.0),
        Key::Up => s.scroll_by(-48.0),
        Key::PageDown => s.scroll_page(1.0),
        Key::PageUp => s.scroll_page(-1.0),
        Key::Home => s.scroll_to(0.0),
        Key::End => s.scroll_to(f32::MAX),
        Key::Text(t) if t == " " && !mods.ctrl && !mods.cmd => {
            s.scroll_page(if mods.shift { -1.0 } else { 1.0 })
        }
        _ => false,
    }
}

/// Closes whichever floating panel is showing, innermost first.
///
/// The panels are siblings, not a stack, so only one can be open at a time; closing "the open
/// one" is therefore unambiguous and keeps Escape meaning "get out of here".
fn dismiss_open_panel(s: &mut State) -> bool {
    if s.help_open {
        s.close_help_panel();
        return true;
    }
    if s.settings_open {
        s.close_settings_panel();
        return true;
    }
    if s.devtools_open {
        s.close_devtools();
        return true;
    }
    if s.bookmarks_open {
        s.close_bookmarks_panel();
        return true;
    }
    if s.history_open {
        s.close_history_panel();
        return true;
    }
    if s.downloads_open {
        s.close_downloads_panel();
        return true;
    }
    false
}
