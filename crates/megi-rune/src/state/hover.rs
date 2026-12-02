//! Hit testing for links and form controls under the pointer.

use super::*;

impl State {
    pub fn clear_hover(&mut self) {
        self.hover_link = false;
        self.hover_cursor = CursorKind::Default;
        self.hover_url = None;
        self.hover_link_idx = None;
    }

    fn hit_link_index(&self, local_x: f32, local_y: f32) -> Option<usize> {
        let (css_x, css_y) = self.css_point(local_x, local_y)?;
        self.tab()
            .links
            .iter()
            .rposition(|l| css_x >= l.x && css_x < l.x + l.w && css_y >= l.y && css_y < l.y + l.h)
    }

    fn hit_control_cursor(&self, local_x: f32, local_y: f32) -> CursorKind {
        let Some((css_x, css_y)) = self.css_point(local_x, local_y) else {
            return CursorKind::Default;
        };
        self.tab()
            .controls
            .iter()
            .rev()
            .find(|c| css_x >= c.x && css_x < c.x + c.w && css_y >= c.y && css_y < c.y + c.h)
            .map_or(CursorKind::Default, |c| c.cursor)
    }

    /// Updates cursor/status-pill hover state without reallocating unless the hovered link changes.
    pub fn update_hover_local(&mut self, local_x: f32, local_y: f32) {
        let control_cursor = self.hit_control_cursor(local_x, local_y);
        let idx = self.hit_link_index(local_x, local_y);
        if idx == self.hover_link_idx {
            self.hover_cursor = if idx.is_some() {
                if control_cursor == CursorKind::Text {
                    CursorKind::Text
                } else {
                    CursorKind::Pointer
                }
            } else {
                control_cursor
            };
            return;
        }
        self.hover_link_idx = idx;
        match idx {
            Some(i) => {
                let resolved = {
                    let tab = self.tab();
                    resolve_href(&tab.loaded_url, &tab.links[i].href)
                };
                self.hover_link = true;
                self.hover_cursor = if control_cursor == CursorKind::Text {
                    CursorKind::Text
                } else {
                    CursorKind::Pointer
                };
                self.hover_url = Some(resolved);
            }
            None => {
                self.hover_link = false;
                self.hover_url = None;
                self.hover_cursor = control_cursor;
            }
        }
    }

    pub fn link_at_local(&self, local_x: f32, local_y: f32) -> Option<String> {
        let idx = self.hit_link_index(local_x, local_y)?;
        let tab = self.tab();
        Some(resolve_href(&tab.loaded_url, &tab.links[idx].href))
    }
}
