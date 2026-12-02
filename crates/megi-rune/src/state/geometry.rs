//! Mapping between the shell's local coordinates and the page's CSS pixels.
//!
//! The page is drawn with `SurfaceFit::Fit` inside `page_rect`, so one scale and
//! one centring pair convert both ways: pointer events go CSS-ward, find hits and
//! other overlays come back local.

use super::State;

impl State {
    /// Maps a CSS-pixel rectangle of the page into the shell's local space.
    pub fn css_rect(&self, rect: [f32; 4]) -> Option<[f32; 4]> {
        let [px, py, nw, nh] = self.page_rect;
        let tab = self.tab();
        let (sw, sh) = (tab.page_w as f32, tab.page_h as f32);
        if sw <= 0.0 || sh <= 0.0 || nw <= 0.0 || nh <= 0.0 {
            return None;
        }
        let scale = (nw / sw).min(nh / sh);
        let origin_x = px + (nw - sw * scale) * 0.5;
        let origin_y = py + (nh - sh * scale) * 0.5;
        Some([
            origin_x + rect[0] * scale,
            origin_y + rect[1] * scale,
            rect[2] * scale,
            rect[3] * scale,
        ])
    }

    pub(crate) fn css_point(&self, local_x: f32, local_y: f32) -> Option<(f32, f32)> {
        let tab = self.tab();
        let [_, _, nw, nh] = self.page_rect;
        let (sw, sh) = (tab.page_w as f32, tab.page_h as f32);
        if sw <= 0.0 || sh <= 0.0 || nw <= 0.0 || nh <= 0.0 {
            return None;
        }
        let scale = (nw / sw).min(nh / sh);
        let origin_x = (nw - sw * scale) * 0.5;
        let origin_y = (nh - sh * scale) * 0.5;
        let css_x = (local_x - origin_x) / scale;
        let css_y = (local_y - origin_y) / scale + tab.scroll_y;
        let content_h = if tab.content_h > 0 {
            tab.content_h as f32
        } else {
            sh
        };
        if css_x < 0.0 || css_y < 0.0 || css_x > sw || css_y > content_h {
            return None;
        }
        Some((css_x, css_y))
    }
}

impl State {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell() -> State {
        State::default()
    }

    #[test]
    fn a_rect_round_trips_through_the_page_scale() {
        let mut state = shell();
        state.page_rect = [8.0, 8.0, 400.0, 300.0];
        let tab = state.tab_mut();
        tab.page_w = 800;
        tab.page_h = 600;
        let mapped = state
            .css_rect([0.0, 0.0, 100.0, 50.0])
            .expect("page is laid out");
        // 400/800 = 300/600 = 0.5, so the page fills the box and only x/y shift.
        assert_eq!(mapped, [8.0, 8.0, 50.0, 25.0]);
    }

    #[test]
    fn an_unlaid_page_has_no_mapping() {
        let state = shell();
        assert!(state.css_rect([0.0, 0.0, 10.0, 10.0]).is_none());
    }
}
