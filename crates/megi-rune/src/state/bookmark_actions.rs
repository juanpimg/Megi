//! Shell actions over the bookmark store: toggle the current page, open the
//! panel, follow an entry.

use super::State;
use super::bookmarks::{Bookmarks, default_path};

impl State {
    /// Loads the store from its default location once at start-up.
    pub(crate) fn load_bookmarks(&mut self) {
        self.bookmarks_path = default_path();
        self.bookmarks = Bookmarks::load(&self.bookmarks_path);
    }

    /// True when the page the tab shows is saved.
    #[must_use]
    pub fn current_is_bookmarked(&self) -> bool {
        self.bookmarks.contains(&self.tab().loaded_url)
    }

    /// Saves the current page, or forgets it when already saved.
    pub fn toggle_bookmark(&mut self) {
        let url = self.tab().loaded_url.clone();
        if url.trim().is_empty() {
            return;
        }
        let title = self.tab().title.clone();
        self.bookmarks.toggle(&url, &title);
        self.persist_bookmarks();
    }

    /// Opens or closes the panel.
    pub fn toggle_bookmarks_panel(&mut self) {
        self.bookmarks_open = !self.bookmarks_open;
    }

    /// Closes the panel.
    pub fn close_bookmarks_panel(&mut self) {
        self.bookmarks_open = false;
    }

    /// Follows the entry at `index`.
    pub fn open_bookmark(&mut self, index: usize) {
        let Some(entry) = self.bookmarks.entries().get(index) else {
            return;
        };
        let url = entry.url.clone();
        self.bookmarks_open = false;
        self.navigate(&url);
    }

    /// Removes the entry at `index`.
    pub fn forget_bookmark(&mut self, index: usize) {
        self.bookmarks.remove(index);
        self.persist_bookmarks();
    }

    /// Writes the store, ignoring a failure: a read-only home must not break browsing.
    fn persist_bookmarks(&mut self) {
        let path = self.bookmarks_path.clone();
        let _ = self.bookmarks.save(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(name: &str) -> State {
        let mut state = State::default();
        let dir =
            std::env::temp_dir().join(format!("megi-bm-actions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        state.bookmarks_path = dir.join("bookmarks.tsv");
        state.bookmarks = Bookmarks::default();
        state
    }

    #[test]
    fn toggling_saves_and_forgets_the_current_page() {
        let mut state = shell("toggle");
        state.tab_mut().loaded_url = "https://example.com/a".to_owned();
        state.tab_mut().title = "Example".to_owned();
        assert!(!state.current_is_bookmarked());
        state.toggle_bookmark();
        assert!(state.current_is_bookmarked());
        assert!(state.bookmarks_path.exists(), "the toggle persists");
        state.toggle_bookmark();
        assert!(!state.current_is_bookmarked());
    }

    #[test]
    fn following_an_entry_navigates_and_closes_the_panel() {
        let mut state = shell("follow");
        state.bookmarks.toggle("https://example.com/b", "B");
        state.bookmarks_open = true;
        state.open_bookmark(0);
        assert!(!state.bookmarks_open, "the panel closes behind the click");
        assert_eq!(state.tab().loaded_url, "https://example.com/b");
    }
}
