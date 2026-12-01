//! Shared view-state types: pure value state the window owns but any layer may read,
//! so they live below both the command modules and the window state.

/// Pure state of the downloads panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DownloadPanelState {
    pub open: bool,
    pub selected: usize,
}

/// Action produced by a key while the panel is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DownloadAction {
    Move(isize),
    PauseResume,
    Cancel,
    Close,
}

impl DownloadPanelState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.selected = 0;
        }
    }

    /// Clamps the selection to the current job count (wraps around).
    pub fn move_selection(&mut self, delta: isize, count: usize) {
        if count == 0 {
            self.selected = 0;
            return;
        }
        let current = self.selected as isize;
        self.selected = (current + delta).rem_euclid(count as isize) as usize;
    }

    pub fn clamp_selection(&mut self, count: usize) {
        if self.selected >= count {
            self.selected = count.saturating_sub(1);
        }
    }
}

/// State of the visual Save-as dialog (F7-SAVE-AS / #988).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SaveDialogState {
    /// Editable file name (without the directory); sanitized on confirmation.
    pub name: String,
    /// `true` for an HTML snapshot, `false` for the rendered PNG.
    pub html: bool,
}

impl SaveDialogState {
    /// Switches between PNG and HTML export and rewrites the filename extension so the
    /// saved file always matches the selected format.
    pub(super) fn toggle_format(&mut self) {
        self.html = !self.html;
        let base = match self.name.rfind('.') {
            Some(index)
                if index > 0
                    && self.name[index + 1..]
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric()) =>
            {
                &self.name[..index]
            }
            _ => &self.name,
        };
        let extension = if self.html { "html" } else { "png" };
        self.name = format!("{base}.{extension}");
    }

    /// Human-readable format label for the dialog.
    pub(super) fn format_label(&self) -> &'static str {
        if self.html { "HTML" } else { "PNG" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_toggles_and_resets_selection() {
        let mut panel = DownloadPanelState::new();
        panel.selected = 5;
        panel.toggle();
        assert!(panel.open);
        assert_eq!(panel.selected, 0);
        panel.toggle();
        assert!(!panel.open);
    }

    #[test]
    fn selection_wraps_and_clamps() {
        let mut panel = DownloadPanelState::new();
        panel.move_selection(-1, 3);
        assert_eq!(panel.selected, 2, "up from 0 wraps to the last job");
        panel.move_selection(1, 3);
        assert_eq!(panel.selected, 0, "down from the last wraps to 0");
        panel.move_selection(5, 3);
        panel.clamp_selection(1);
        assert_eq!(panel.selected, 0, "clamped when jobs disappear");
    }

    /// Pins the empty-list branch of the relocated panel state: with no jobs the
    /// selection must stay at the first row instead of underflowing.
    #[test]
    fn selection_stays_at_zero_without_jobs() {
        let mut panel = DownloadPanelState::new();
        panel.selected = 4;
        panel.move_selection(1, 0);
        assert_eq!(
            panel.selected, 0,
            "no jobs: selection falls back to the first row"
        );
        panel.move_selection(-3, 0);
        assert_eq!(panel.selected, 0, "no jobs: still the first row");
    }

    /// Pins the dialog label that the relocated save-as state now owns.
    #[test]
    fn save_dialog_label_follows_the_selected_format() {
        let mut dialog = SaveDialogState {
            name: "page.png".to_owned(),
            html: false,
        };
        assert_eq!(dialog.format_label(), "PNG");
        dialog.toggle_format();
        assert_eq!(dialog.format_label(), "HTML");
        assert_eq!(dialog.name, "page.html");
    }
}
