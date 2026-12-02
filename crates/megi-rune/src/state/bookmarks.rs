//! Bookmark store: a tiny TSV file under the user's data directory.
//!
//! The shell keeps no database dependency, so the format is one entry per line,
//! `url<TAB>title`, with tabs and newlines escaped. A malformed line is skipped
//! instead of failing the whole load: losing one bookmark must not lose the list.

use std::path::{Path, PathBuf};

/// One saved page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
}

/// The saved pages, newest first.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bookmarks {
    entries: Vec<Bookmark>,
}

impl Bookmarks {
    /// Reads the store, or an empty list when the file is absent.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut entries = Vec::new();
        for line in text.lines() {
            let Some((url, title)) = line.split_once('\t') else {
                continue;
            };
            if url.trim().is_empty() {
                continue;
            }
            entries.push(Bookmark {
                url: unescape(url),
                title: unescape(title),
            });
        }
        Self { entries }
    }

    /// Writes the store, creating the parent directory when needed.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut text = String::new();
        for entry in &self.entries {
            text.push_str(&escape(&entry.url));
            text.push('\t');
            text.push_str(&escape(&entry.title));
            text.push('\n');
        }
        std::fs::write(path, text)
    }

    /// Every saved page, newest first.
    #[must_use]
    pub fn entries(&self) -> &[Bookmark] {
        &self.entries
    }

    /// True when `url` is saved.
    #[must_use]
    pub fn contains(&self, url: &str) -> bool {
        self.entries.iter().any(|entry| entry.url == url)
    }

    /// Adds `url` at the front, or removes it when already saved.
    ///
    /// Returns `true` when the page ends up saved.
    pub fn toggle(&mut self, url: &str, title: &str) -> bool {
        if let Some(index) = self.entries.iter().position(|entry| entry.url == url) {
            self.entries.remove(index);
            return false;
        }
        self.entries.insert(
            0,
            Bookmark {
                url: url.to_owned(),
                title: if title.trim().is_empty() {
                    url.to_owned()
                } else {
                    title.to_owned()
                },
            },
        );
        true
    }

    /// Removes the entry at `index`.
    pub fn remove(&mut self, index: usize) {
        if index < self.entries.len() {
            self.entries.remove(index);
        }
    }
}

/// Default store location: `$XDG_DATA_HOME/megi/bookmarks.tsv`.
#[must_use]
pub fn default_path() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("megi/bookmarks.tsv")
}

fn escape(field: &str) -> String {
    field
        .replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
}

fn unescape(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("megi-bookmarks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn entries_survive_a_round_trip() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("bookmarks.tsv");
        let mut store = Bookmarks::default();
        assert!(store.toggle("https://example.com", "Example"));
        assert!(store.toggle("https://megi.dev/a", "Megi\twith a tab"));
        store.save(&path).expect("write");
        let loaded = Bookmarks::load(&path);
        assert_eq!(loaded, store, "the file is the store");
        assert_eq!(
            loaded.entries()[0].url,
            "https://megi.dev/a",
            "newest first"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn toggling_the_same_url_removes_it() {
        let mut store = Bookmarks::default();
        assert!(store.toggle("https://example.com", "Example"));
        assert!(store.contains("https://example.com"));
        assert!(!store.toggle("https://example.com", "Example"));
        assert!(store.entries().is_empty());
    }

    #[test]
    fn an_absent_file_loads_empty_and_bad_lines_are_skipped() {
        let dir = temp_dir("bad");
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("bookmarks.tsv");
        assert!(Bookmarks::load(&path).entries().is_empty(), "missing file");
        std::fs::write(
            &path,
            "https://a.example\tA\nno separator\n\thttps://b\nhttps://c.example\tC\n",
        )
        .expect("write");
        let loaded = Bookmarks::load(&path);
        assert_eq!(loaded.entries().len(), 2, "{:?}", loaded.entries());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_title_falls_back_to_the_url() {
        let mut store = Bookmarks::default();
        store.toggle("https://example.com/x", "   ");
        assert_eq!(store.entries()[0].title, "https://example.com/x");
    }
}
