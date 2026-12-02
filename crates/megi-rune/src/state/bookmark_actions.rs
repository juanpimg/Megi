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

    /// Moves bookmark `index` one slot earlier in display order.
    pub fn move_bookmark_up(&mut self, index: usize) {
        if index > 0 && self.bookmarks.move_entry(index, index - 1) {
            self.persist_bookmarks();
        }
    }

    /// Moves bookmark `index` one slot later in display order.
    pub fn move_bookmark_down(&mut self, index: usize) {
        if self.bookmarks.move_entry(index, index + 1) {
            self.persist_bookmarks();
        }
    }

    /// Exports bookmarks to `bookmarks.html` alongside the store and notifies.
    pub fn export_bookmarks_html(&mut self) {
        let html = self.bookmarks.export_netscape_html();
        let target = self
            .bookmarks_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("bookmarks.html");
        match std::fs::write(&target, html) {
            Ok(()) => self.show_toast(&format!("Exportado a {}", target.display()), 0.0, 2.5),
            Err(err) => self.show_toast(&format!("Error al exportar: {err}"), 0.0, 2.5),
        }
    }

    /// Imports bookmarks from `bookmarks.html` next to the store without duplicating URLs.
    pub fn import_bookmarks_html(&mut self) {
        let source = self
            .bookmarks_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("bookmarks.html");
        let Ok(html) = std::fs::read_to_string(&source) else {
            self.show_toast("Sin bookmarks.html para importar", 0.0, 2.5);
            return;
        };
        let parsed = Bookmarks::import_netscape_html(&html);
        let added = self.bookmarks.merge_imported(parsed);
        self.persist_bookmarks();
        self.show_toast(&format!("Importados {added} marcadores"), 0.0, 2.5);
    }

    /// Cycles or sets a bookmark's folder (`""` → `"Lectura"` → `"Dev"` → `""`).
    pub fn cycle_bookmark_folder(&mut self, index: usize) {
        let Some(entry) = self.bookmarks.entries().get(index) else {
            return;
        };
        let url = entry.url.clone();
        let next = match entry.folder.as_str() {
            "" => "Lectura",
            "Lectura" => "Dev",
            _ => "",
        };
        if self.bookmarks.set_folder(&url, next) {
            self.persist_bookmarks();
        }
    }

    /// Snapshot of `(title, url, folder)` rows for rendering without leaking store internals.
    #[must_use]
    pub fn bookmark_rows(&self) -> Vec<(String, String, String)> {
        self.bookmarks
            .entries()
            .iter()
            .map(|e| (e.title.clone(), e.url.clone(), e.folder.clone()))
            .collect()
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

    #[test]
    fn move_and_html_export_import_round_trip() {
        let mut state = shell("export");
        state.bookmarks.toggle("https://a.example", "A");
        state.bookmarks.toggle("https://b.example", "B");
        state.move_bookmark_down(0);
        assert_eq!(state.bookmark_rows()[1].1, "https://b.example");

        state.export_bookmarks_html();
        state.bookmarks.remove(0);
        state.bookmarks.remove(0);
        assert!(state.bookmark_rows().is_empty());

        state.import_bookmarks_html();
        assert_eq!(state.bookmark_rows().len(), 2);
        if let Some(dir) = state.bookmarks_path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
