//! Find-in-page bookkeeping for the shell.
//!
//! The worker searches the committed document (`megi_webview::WebView::find`)
//! and answers with the painted rectangles; this module owns the query, the
//! current hit and the wrapping the find bar exposes.

use super::State;

impl State {
    /// Feeds the find-in-page query and asks the worker for its hits.
    pub fn set_find_query(&mut self, query: String) {
        self.find_query = query;
        self.find_active = 0;
        let tab_id = self.tab().id;
        let query = self.find_query.clone();
        self.nav.find(tab_id, &query);
    }

    /// Mirrors the field into the query once per frame, so typing searches.
    pub(crate) fn sync_find_query(&mut self) -> bool {
        if !self.find_bar_open || self.find_edit.text == self.find_query {
            return false;
        }
        let query = self.find_edit.text.clone();
        self.set_find_query(query);
        true
    }

    /// Moves the current hit, wrapping around the list.
    pub fn step_find(&mut self, delta: isize) {
        if self.find_matches.is_empty() {
            return;
        }
        let len = self.find_matches.len() as isize;
        self.find_active = (self.find_active as isize + delta).rem_euclid(len) as usize;
    }

    /// Applies the hits the worker reported.
    pub(crate) fn apply_find_hits(&mut self, hits: Vec<[f32; 4]>) {
        if hits.is_empty() && self.find_query.trim().is_empty() {
            return;
        }
        self.find_matches = hits;
        if self.find_active >= self.find_matches.len() {
            self.find_active = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell() -> State {
        State::default()
    }

    #[test]
    fn stepping_wraps_around_the_hits() {
        let mut state = shell();
        state.find_matches = vec![[0.0; 4]; 3];
        state.step_find(1);
        assert_eq!(state.find_active, 1);
        state.step_find(1);
        state.step_find(1);
        assert_eq!(state.find_active, 0, "the last hit wraps to the first");
        state.step_find(-1);
        assert_eq!(state.find_active, 2, "and back again");
    }

    #[test]
    fn stepping_without_hits_keeps_the_index() {
        let mut state = shell();
        state.step_find(1);
        assert_eq!(state.find_active, 0);
    }

    #[test]
    fn new_hits_reset_an_index_that_no_longer_fits() {
        let mut state = shell();
        state.find_query = "alpha".to_owned();
        state.find_matches = vec![[0.0; 4]; 3];
        state.find_active = 2;
        state.apply_find_hits(vec![[1.0; 4]]);
        assert_eq!((state.find_matches.len(), state.find_active), (1, 0));
    }
}
