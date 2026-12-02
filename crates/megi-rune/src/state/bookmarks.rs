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
    pub folder: String,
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
            let mut cols = line.splitn(3, '\t');
            let (Some(url), Some(title)) = (cols.next(), cols.next()) else {
                continue;
            };
            if url.trim().is_empty() {
                continue;
            }
            let folder = cols.next().unwrap_or("");
            entries.push(Bookmark {
                url: unescape(url),
                title: unescape(title),
                folder: unescape(folder),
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
            if !entry.folder.is_empty() {
                text.push('\t');
                text.push_str(&escape(&entry.folder));
            }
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
                folder: String::new(),
            },
        );
        true
    }

    /// Distinct non-empty folder names in order of first appearance.
    #[must_use]
    pub fn folders(&self) -> Vec<String> {
        let mut out = Vec::new();
        for entry in &self.entries {
            if !entry.folder.is_empty() && !out.contains(&entry.folder) {
                out.push(entry.folder.clone());
            }
        }
        out
    }

    /// Bookmarks belonging to `folder` (`""` for unfiled root entries).
    #[must_use]
    pub fn entries_in_folder(&self, folder: &str) -> Vec<&Bookmark> {
        self.entries.iter().filter(|e| e.folder == folder).collect()
    }

    /// Assigns `folder` to the bookmark matching `url`.
    pub fn set_folder(&mut self, url: &str, folder: &str) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|e| e.url == url) else {
            return false;
        };
        entry.folder = folder.trim().to_owned();
        true
    }

    /// Reorders entry from `from` to `to`, keeping other order intact.
    pub fn move_entry(&mut self, from: usize, to: usize) -> bool {
        if from >= self.entries.len() || to >= self.entries.len() || from == to {
            return false;
        }
        let item = self.entries.remove(from);
        self.entries.insert(to, item);
        true
    }

    /// Exports bookmarks in Netscape Bookmark HTML format compatible with Chrome/Firefox.
    #[must_use]
    pub fn export_netscape_html(&self) -> String {
        let mut out = String::from(
            "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
             <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
             <TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
        );
        for entry in self.entries_in_folder("") {
            out.push_str(&format!(
                "    <DT><A HREF=\"{}\">{}</A>\n",
                escape_html(&entry.url),
                escape_html(&entry.title)
            ));
        }
        for folder in self.folders() {
            out.push_str(&format!(
                "    <DT><H3>{}</H3>\n    <DL><p>\n",
                escape_html(&folder)
            ));
            for entry in self.entries_in_folder(&folder) {
                out.push_str(&format!(
                    "        <DT><A HREF=\"{}\">{}</A>\n",
                    escape_html(&entry.url),
                    escape_html(&entry.title)
                ));
            }
            out.push_str("    </DL><p>\n");
        }
        out.push_str("</DL><p>\n");
        out
    }

    /// Parses Netscape Bookmark HTML exports from Chrome/Firefox without external crates.
    #[must_use]
    pub fn import_netscape_html(html: &str) -> Vec<Bookmark> {
        let mut out = Vec::new();
        let mut current_folder = String::new();
        for line in html.lines() {
            let trimmed = line.trim();
            if trimmed.to_ascii_lowercase().contains("</dl>") {
                current_folder.clear();
                continue;
            }
            if let Some(folder) = extract_between_ci(trimmed, "<h3", "</h3>") {
                current_folder = unescape_html(&folder);
                continue;
            }
            if let (Some(href), Some(title)) = (
                extract_attr_ci(trimmed, "href"),
                extract_between_ci(trimmed, "<a", "</a>"),
            ) && !href.trim().is_empty()
            {
                let url = unescape_html(href.trim());
                let decoded_title = unescape_html(title.trim());
                out.push(Bookmark {
                    title: if decoded_title.is_empty() {
                        url.clone()
                    } else {
                        decoded_title
                    },
                    url,
                    folder: current_folder.clone(),
                });
            }
        }
        out
    }

    /// Merges `imported` bookmarks without duplicating existing URLs, returning added count.
    pub fn merge_imported(&mut self, imported: Vec<Bookmark>) -> usize {
        let mut added = 0;
        for entry in imported {
            if !entry.url.trim().is_empty() && !self.contains(&entry.url) {
                self.entries.push(entry);
                added += 1;
            }
        }
        added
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

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn unescape_html(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn extract_between_ci(line: &str, open_prefix: &str, close_tag: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let start_tag = lower.find(open_prefix)?;
    let gt = lower[start_tag..].find('>')? + start_tag + 1;
    let end_tag = lower[gt..].find(close_tag)? + gt;
    Some(line[gt..end_tag].to_owned())
}

fn extract_attr_ci(line: &str, attr: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let needle = format!("{attr}=\"");
    let pos = lower.find(&needle)?;
    let val_start = pos + needle.len();
    let val_end = line[val_start..].find('"')? + val_start;
    Some(line[val_start..val_end].to_owned())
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

    #[test]
    fn folders_reordering_and_two_column_backcompat() {
        let dir = temp_dir("folders");
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("bookmarks.tsv");
        std::fs::write(&path, "https://legacy.example\tLegacy\n").expect("write legacy");
        let mut store = Bookmarks::load(&path);
        assert_eq!(store.entries()[0].folder, "");

        assert!(store.toggle("https://rust-lang.org", "Rust"));
        assert!(store.set_folder("https://rust-lang.org", "Dev"));
        assert_eq!(store.folders(), vec!["Dev".to_owned()]);
        assert_eq!(store.entries_in_folder("Dev").len(), 1);

        assert!(store.move_entry(0, 1));
        assert_eq!(store.entries()[1].url, "https://rust-lang.org");
        store.save(&path).expect("save");
        assert_eq!(Bookmarks::load(&path), store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn netscape_html_round_trips_folders_and_escapes_html_entities() {
        let mut store = Bookmarks::default();
        store.toggle("https://example.com/?a=1&b=2", "Example <Tag>");
        store.set_folder("https://example.com/?a=1&b=2", "Lectura");
        store.toggle("https://megi.dev", "Megi");

        let html = store.export_netscape_html();
        assert!(html.contains("NETSCAPE-Bookmark-file-1"));
        assert!(html.contains("Example &lt;Tag&gt;"));
        assert!(!html.contains("<Tag>"));
        assert!(html.contains("<H3>Lectura</H3>"));

        let parsed = Bookmarks::import_netscape_html(&html);
        let mut target = Bookmarks::default();
        target.toggle("https://megi.dev", "Megi");
        let added = target.merge_imported(parsed);
        assert_eq!(added, 1, "existing URL is not duplicated");
        assert_eq!(
            target.entries_in_folder("Lectura")[0].title,
            "Example <Tag>"
        );
    }
}
