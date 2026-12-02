//! Shell actions over the visit log: record a page, open and clear the panel.

use super::State;
use super::history::{ClearRange, History, HistoryGroup, Visit, default_path, unix_now_secs};

impl State {
    /// Loads the log from its default location once at start-up.
    pub(crate) fn load_history(&mut self) {
        self.history_path = default_path();
        self.history = History::load(&self.history_path);
    }

    /// Records the page the tab is showing, if it is a real one.
    pub(crate) fn record_visit(&mut self, url: &str, title: &str, at: u64) {
        if url.starts_with("data:") || url.starts_with("about:") || url.trim().is_empty() {
            return;
        }
        self.history.record(url, title, at);
        let path = self.history_path.clone();
        let _ = self.history.save(&path);
    }

    /// Opens or closes the panel.
    pub fn toggle_history_panel(&mut self) {
        self.history_open = !self.history_open;
    }

    /// Closes the panel.
    pub fn close_history_panel(&mut self) {
        self.history_open = false;
    }

    /// Navigates to a clicked history URL and closes the panel.
    pub fn open_history_url(&mut self, url: &str) {
        self.history_open = false;
        self.navigate(url);
    }

    /// Clears visits inside `range`, persists to disk, and shows confirmation.
    pub fn clear_history_range(&mut self, range: ClearRange) {
        let removed = self.history.clear_range(range, unix_now_secs());
        let path = self.history_path.clone();
        let _ = self.history.save(&path);
        let msg = match range {
            ClearRange::LastHour => format!("Última hora borrada ({removed})"),
            ClearRange::Today => format!("Historial de hoy borrado ({removed})"),
            ClearRange::All => format!("Historial borrado ({removed})"),
        };
        self.show_toast(&msg, 0.0, 2.5);
    }

    /// Feeds the panel's search field.
    pub fn set_history_query(&mut self, query: String) {
        self.history_query = query;
    }

    /// Mirrors the editable field into the query once per frame.
    pub(crate) fn sync_history_query(&mut self) -> bool {
        if !self.history_open || self.history_edit.text == self.history_query {
            return false;
        }
        let query = self.history_edit.text.clone();
        self.set_history_query(query);
        true
    }

    /// Visits matching the active filter grouped by date bucket.
    #[must_use]
    pub fn history_groups(&self, now_secs: u64) -> Vec<(HistoryGroup, Vec<&Visit>)> {
        self.history.grouped_filtered(&self.history_query, now_secs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(name: &str) -> State {
        let mut state = State::default();
        let dir = std::env::temp_dir().join(format!("megi-hist-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        state.history_path = dir.join("history.tsv");
        state.history = History::default();
        state
    }

    #[test]
    fn a_real_page_is_recorded_and_persisted() {
        let mut state = shell("record");
        state.record_visit("https://example.com/a", "Example", 7);
        assert_eq!(state.history.search("").len(), 1);
        assert!(state.history_path.exists(), "recording writes the log");
    }

    #[test]
    fn internal_pages_stay_out_of_the_log() {
        let mut state = shell("internal");
        state.record_visit("data:text/html,<p>x</p>", "", 1);
        state.record_visit("about:blank", "", 2);
        state.record_visit("", "", 3);
        assert!(state.history.search("").is_empty());
    }

    #[test]
    fn following_an_entry_navigates_and_closes_the_panel() {
        let mut state = shell("follow");
        state.history.record("https://example.com/b", "B", 5);
        state.history_open = true;
        state.open_history_url("https://example.com/b");
        assert!(!state.history_open);
        assert_eq!(state.tab().loaded_url, "https://example.com/b");
    }

    #[test]
    fn clearing_empties_the_log_and_the_file() {
        let mut state = shell("clear");
        state.record_visit("https://example.com/a", "A", 1);
        state.clear_history_range(ClearRange::All);
        assert!(state.history.search("").is_empty());
        assert_eq!(
            std::fs::read_to_string(&state.history_path).unwrap_or_default(),
            ""
        );
    }
}
