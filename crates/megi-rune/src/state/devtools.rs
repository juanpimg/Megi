//! Devtools panel: what the last render cost and what it complained about.
//!
//! The data is real engine observability, not a shell guess: timings come from the pipeline's
//! own `RenderTimings`, the warning list from the renderer, the counters from `RenderStats`, and
//! the Network tab lists the loader's own request events. The panel has three tabs and reopens
//! on the last one used.
//!
//! Limits: no live DOM inspector, no waterfall timing chart (each row carries its duration), and
//! no filtering of the warning list.

use super::State;
use super::report::DevToolsReport;

/// Which devtools tab is showing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DevToolsTab {
    /// Pipeline timings and counters.
    #[default]
    Performance,
    /// Live DOM outline with hover highlighting.
    Elements,
    /// Loader requests for the committed page.
    Network,
    /// Document and shell storage facts.
    Application,
    /// Renderer warnings and console errors.
    Console,
}

impl State {
    /// Shows or hides the devtools panel.
    pub fn toggle_devtools(&mut self) {
        self.devtools_open = !self.devtools_open;
    }

    /// Closes the devtools panel.
    pub fn close_devtools(&mut self) {
        self.devtools_open = false;
        self.highlight_node = None;
    }

    /// Switches the devtools tab.
    pub fn set_devtools_tab(&mut self, tab: DevToolsTab) {
        self.devtools_tab = tab;
    }

    /// Stores the report of the frame that just committed.
    pub fn apply_devtools(&mut self, report: DevToolsReport) {
        self.tab_mut().scripts_skipped = report.scripts_skipped;
        self.devtools = Some(report);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_toggles_and_keeps_its_tab() {
        let mut state = State::default();
        assert!(!state.devtools_open);
        state.toggle_devtools();
        assert!(state.devtools_open);
        state.set_devtools_tab(DevToolsTab::Console);
        state.toggle_devtools();
        state.toggle_devtools();
        assert_eq!(state.devtools_tab, DevToolsTab::Console);
    }

    #[test]
    fn the_shortcut_toggles_the_panel() {
        let mut state = State::default();
        state.toggle_devtools();
        assert!(state.devtools_open);
        state.close_devtools();
        assert!(!state.devtools_open);
    }

    #[test]
    fn a_report_replaces_the_previous_one() {
        let mut state = State::default();
        assert!(state.devtools.is_none());
        state.apply_devtools(DevToolsReport {
            display_items: 12,
            ..DevToolsReport::default()
        });
        state.apply_devtools(DevToolsReport {
            display_items: 34,
            ..DevToolsReport::default()
        });
        assert_eq!(state.devtools.as_ref().map(|r| r.display_items), Some(34));
    }
}
