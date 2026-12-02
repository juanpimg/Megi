//! Page zoom: the CSS viewport of the engine divided by the shell's zoom factor.

use super::State;

impl State {
    pub fn zoom_in(&mut self) {
        self.zoom = (self.zoom + 0.1).min(3.0);
        self.apply_zoom();
    }

    pub fn zoom_out(&mut self) {
        self.zoom = (self.zoom - 0.1).max(0.25);
        self.apply_zoom();
    }

    pub fn zoom_reset(&mut self) {
        self.zoom = 1.0;
        self.apply_zoom();
    }

    /// Re-requests the engine viewport for the current zoom and persists host override.
    fn apply_zoom(&mut self) {
        if let Some(host) = host_of_url(&self.tab().loaded_url).map(str::to_owned) {
            self.settings.set_zoom_for_host(&host, self.zoom);
            let _ = self.settings.save(&self.settings_path);
        }
        let rect = self.page_container;
        if rect[2] >= 160.0 && rect[3] >= 120.0 {
            self.on_page_layout(rect);
        }
    }

    /// Applies any saved zoom override when navigating to `url`.
    pub(crate) fn apply_host_zoom(&mut self, url: &str) {
        if let Some(host) = host_of_url(url)
            && let Some(saved) = self.settings.zoom_for_host(host)
        {
            self.zoom = saved;
            let rect = self.page_container;
            if rect[2] >= 160.0 && rect[3] >= 120.0 {
                self.on_page_layout(rect);
            }
        }
    }
}

fn host_of_url(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?.trim();
    (!host.is_empty()).then_some(host)
}
#[cfg(test)]
mod tests {
    use super::*;

    fn state_with_layout(width: f32, height: f32) -> State {
        let mut state = State::default();
        state.on_page_layout([0.0, 0.0, width, height]);
        state
    }

    #[test]
    fn layout_request_divides_the_viewport_by_the_zoom() {
        let mut state = state_with_layout(1200.0, 800.0);
        assert_eq!(state.desired_viewport, Some((1200, 800)));
        state.zoom = 2.0;
        state.on_page_layout([0.0, 0.0, 1200.0, 800.0]);
        assert_eq!(state.desired_viewport, Some((600, 400)));
    }

    #[test]
    fn zoom_controls_re_request_the_engine_viewport() {
        let mut state = state_with_layout(1200.0, 800.0);
        state.desired_viewport = None;
        state.zoom_in();
        assert_eq!(state.zoom, 1.1);
        assert!(
            state.desired_viewport.is_some(),
            "zoom has to ask the engine for a new viewport"
        );
        state.zoom_out();
        state.desired_viewport = None;
        state.zoom_out();
        assert_eq!(state.zoom, 0.9);
        assert!(state.desired_viewport.is_some());
        state.zoom_reset();
        assert_eq!(state.zoom, 1.0);
    }
}
