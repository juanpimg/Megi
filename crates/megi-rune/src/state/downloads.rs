//! Downloads the shell has saved, newest first.
//!
//! The list is the shell's record of files it wrote to disk: name, source URL and the path
//! it landed on. It lives in `$XDG_DATA_HOME/megi/downloads.tsv` so a restart keeps the
//! history, is capped at [`MAX_ENTRIES`], and ignores malformed lines instead of dropping
//! the whole file.
//!
//! Limits: no in-progress entries (a download appears only once it finished), no resume, and
//! the directory is resolved from `$XDG_DOWNLOAD_DIR`, then `$HOME/Downloads`, then the
//! system temp directory.

use std::path::{Path, PathBuf};

/// Newest entries kept on disk.
pub const MAX_ENTRIES: usize = 50;

/// One saved file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadEntry {
    /// File name on disk.
    pub name: String,
    /// Source URL.
    pub url: String,
    /// Absolute path the bytes were written to.
    pub path: String,
}

/// Persisted download history.
#[derive(Debug, Default)]
pub struct Downloads {
    entries: Vec<DownloadEntry>,
}

impl Downloads {
    /// Reads the list at `path`, ignoring missing files and malformed lines.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut entries = Vec::new();
        for line in text.lines() {
            let mut fields = line.split('\t');
            let (Some(name), Some(url), Some(saved)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            if name.is_empty() || url.is_empty() {
                continue;
            }
            entries.push(DownloadEntry {
                name: unescape(name),
                url: unescape(url),
                path: unescape(saved),
            });
        }
        entries.truncate(MAX_ENTRIES);
        Self { entries }
    }

    /// Writes the list to `path`, creating the parent directory.
    ///
    /// # Errors
    ///
    /// Propagates filesystem errors.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut text = String::new();
        for entry in &self.entries {
            text.push_str(&escape(&entry.name));
            text.push('\t');
            text.push_str(&escape(&entry.url));
            text.push('\t');
            text.push_str(&escape(&entry.path));
            text.push('\n');
        }
        std::fs::write(path, text)
    }

    /// Records a finished download at the front, draining the oldest past the cap.
    pub fn push(&mut self, entry: DownloadEntry) {
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_ENTRIES);
    }

    /// Saved downloads, newest first.
    #[must_use]
    pub fn entries(&self) -> &[DownloadEntry] {
        &self.entries
    }

    /// Forgets every entry (the files stay on disk).
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Directory downloads go to.
    #[must_use]
    pub fn default_dir() -> PathBuf {
        if let Ok(dir) = std::env::var("XDG_DOWNLOAD_DIR")
            && !dir.trim().is_empty()
        {
            return PathBuf::from(dir);
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return PathBuf::from(home).join("Downloads");
        }
        std::env::temp_dir()
    }

    /// Default list location.
    #[must_use]
    pub fn default_path() -> PathBuf {
        if let Ok(data) = std::env::var("XDG_DATA_HOME")
            && !data.trim().is_empty()
        {
            return PathBuf::from(data).join("megi").join("downloads.tsv");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("megi")
                .join("downloads.tsv");
        }
        std::env::temp_dir().join("megi-downloads.tsv")
    }
}

fn escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("megi-dl-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        dir.join("downloads.tsv")
    }

    #[test]
    fn entries_round_trip_through_the_file() {
        let path = temp("round");
        let mut list = Downloads::default();
        list.push(DownloadEntry {
            name: "informe.pdf".to_owned(),
            url: "https://example.com/informe.pdf".to_owned(),
            path: "/tmp/informe.pdf".to_owned(),
        });
        list.save(&path).expect("save");

        let loaded = Downloads::load(&path);
        assert_eq!(loaded.entries(), list.entries());
    }

    #[test]
    fn newest_entry_comes_first() {
        let mut list = Downloads::default();
        for name in ["a.txt", "b.txt"] {
            list.push(DownloadEntry {
                name: name.to_owned(),
                url: format!("https://example.com/{name}"),
                path: format!("/tmp/{name}"),
            });
        }
        assert_eq!(list.entries()[0].name, "b.txt");
    }

    #[test]
    fn the_cap_drains_the_oldest() {
        let mut list = Downloads::default();
        for index in 0..MAX_ENTRIES + 5 {
            list.push(DownloadEntry {
                name: format!("f{index}"),
                url: "https://example.com".to_owned(),
                path: "/tmp".to_owned(),
            });
        }
        assert_eq!(list.entries().len(), MAX_ENTRIES);
        assert_eq!(list.entries()[0].name, format!("f{}", MAX_ENTRIES + 4));
    }

    #[test]
    fn malformed_lines_are_skipped() {
        let path = temp("bad");
        std::fs::write(&path, "solo-uno\na\tb\tc\n\tx\ty\n").expect("write");
        let loaded = Downloads::load(&path);
        assert_eq!(loaded.entries().len(), 1);
        assert_eq!(loaded.entries()[0].name, "a");
    }

    #[test]
    fn missing_file_is_an_empty_list() {
        let loaded = Downloads::load(Path::new("/no/existe/downloads.tsv"));
        assert!(loaded.entries().is_empty());
    }
}
