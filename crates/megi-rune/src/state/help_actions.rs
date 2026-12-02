//! Keyboard-shortcut help overlay state.

use super::State;

impl State {
    /// Opens or closes the shortcut reference.
    pub fn toggle_help_panel(&mut self) {
        self.help_open = !self.help_open;
    }

    /// Closes the shortcut reference.
    pub fn close_help_panel(&mut self) {
        self.help_open = false;
    }
}
