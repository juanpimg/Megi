//! Settings panel: the preferences the shell can actually honour, saved as you change them.

use super::State;
use super::settings::Settings;

impl State {
    /// Loads the persisted preferences into the shell.
    pub fn load_settings(&mut self) {
        self.settings = Settings::load(&self.settings_path);
    }

    /// Shows or hides the settings panel.
    pub fn toggle_settings_panel(&mut self) {
        self.settings_open = !self.settings_open;
    }

    /// Closes the settings panel.
    pub fn close_settings_panel(&mut self) {
        self.settings_open = false;
    }

    /// Switches the address-bar search to the next engine.
    pub fn cycle_search_engine(&mut self) {
        self.settings.search_engine = self.settings.search_engine.next();
        self.persist_settings();
    }

    /// Switches between the dark and light palettes.
    pub fn toggle_theme(&mut self) {
        self.settings.theme = self.settings.theme.next();
        self.persist_settings();
    }

    /// Turns the loading bar on or off.
    pub fn toggle_loading_bar(&mut self) {
        self.settings.show_loading_bar = !self.settings.show_loading_bar;
        self.persist_settings();
    }

    fn persist_settings(&self) {
        // A read-only config directory must not break the browser.
        let _ = self.settings.save(&self.settings_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::settings::SearchEngine;

    fn shell(name: &str) -> State {
        let dir = std::env::temp_dir().join(format!("megi-prefs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        State {
            settings_path: dir.join("settings.tsv"),
            ..State::default()
        }
    }

    #[test]
    fn cycling_the_engine_persists_it() {
        let mut state = shell("cycle");
        assert_eq!(state.settings.search_engine, SearchEngine::DuckDuckGo);
        state.cycle_search_engine();
        assert_eq!(state.settings.search_engine, SearchEngine::Google);

        let reloaded = Settings::load(&state.settings_path);
        assert_eq!(reloaded.search_engine, SearchEngine::Google);
    }

    #[test]
    fn toggling_the_loading_bar_persists_it() {
        let mut state = shell("bar");
        assert!(state.settings.show_loading_bar);
        state.toggle_loading_bar();
        assert!(!Settings::load(&state.settings_path).show_loading_bar);
    }

    #[test]
    fn toggling_the_theme_persists_it() {
        let mut state = shell("theme");
        assert_eq!(state.settings.theme, crate::state::settings::Theme::Dark);
        state.toggle_theme();
        assert_eq!(
            Settings::load(&state.settings_path).theme,
            crate::state::settings::Theme::Light
        );
    }

    #[test]
    fn the_panel_toggles() {
        let mut state = shell("panel");
        assert!(!state.settings_open);
        state.toggle_settings_panel();
        assert!(state.settings_open);
        state.close_settings_panel();
        assert!(!state.settings_open);
    }
}
