use super::State;

impl State {
    pub fn toggle_help_panel(&mut self) {
        self.help_open = !self.help_open;
    }

    pub fn close_help_panel(&mut self) {
        self.help_open = false;
    }
}
