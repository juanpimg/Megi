//! Visit history: one TSV line per visit, capped so the file cannot grow forever.
//!
//! Format is `unix_seconds<TAB>url<TAB>title`, oldest first, with the same
//! escaping as the bookmark store. The cap drops the oldest entries first, which
//! is what the panel shows last anyway.

use std::path::{Path, PathBuf};

/// Visits kept before the oldest ones are dropped.
pub const MAX_ENTRIES: usize = 500;

/// One recorded visit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    /// Seconds since the Unix epoch.
    pub at: u64,
    pub url: String,
    pub title: String,
}

/// The visit log, oldest first.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct History {
    entries: Vec<Visit>,
}

impl History {
    /// Reads the log, or an empty one when the file is absent.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut entries: Vec<Visit> = text
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\t');
                let at = fields.next()?.parse::<u64>().ok()?;
                let url = fields.next()?;
                let title = fields.next().unwrap_or("");
                if url.trim().is_empty() {
                    return None;
                }
                Some(Visit {
                    at,
                    url: unescape(url),
                    title: unescape(title),
                })
            })
            .collect();
        if entries.len() > MAX_ENTRIES {
            entries.drain(..entries.len() - MAX_ENTRIES);
        }
        Self { entries }
    }

    /// Writes the log, creating the parent directory when needed.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut text = String::new();
        for visit in &self.entries {
            text.push_str(&visit.at.to_string());
            text.push('\t');
            text.push_str(&escape(&visit.url));
            text.push('\t');
            text.push_str(&escape(&visit.title));
            text.push('\n');
        }
        std::fs::write(path, text)
    }

    /// Records a visit, newest last, dropping the oldest when full.
    ///
    /// A repeat of the page already at the tail only refreshes its timestamp, so
    /// a reload does not fill the log with duplicates.
    pub fn record(&mut self, url: &str, title: &str, at: u64) {
        if url.trim().is_empty() {
            return;
        }
        let title = if title.trim().is_empty() { url } else { title };
        if let Some(last) = self.entries.last_mut()
            && last.url == url
        {
            last.at = at;
            last.title = title.to_owned();
            return;
        }
        self.entries.push(Visit {
            at,
            url: url.to_owned(),
            title: title.to_owned(),
        });
        if self.entries.len() > MAX_ENTRIES {
            let excess = self.entries.len() - MAX_ENTRIES;
            self.entries.drain(..excess);
        }
    }

    /// Visits whose URL or title contains `query`, newest first.
    #[must_use]
    pub fn search(&self, query: &str) -> Vec<&Visit> {
        let needle = query.trim().to_lowercase();
        self.entries
            .iter()
            .rev()
            .filter(|visit| {
                needle.is_empty()
                    || visit.url.to_lowercase().contains(&needle)
                    || visit.title.to_lowercase().contains(&needle)
            })
            .collect()
    }

    /// Drops every visit.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Default log location: `$XDG_DATA_HOME/megi/history.tsv`.
#[must_use]
pub fn default_path() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("megi/history.tsv")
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
        let dir = std::env::temp_dir().join(format!("megi-history-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn visits_survive_a_round_trip() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("history.tsv");
        let mut log = History::default();
        log.record("https://a.example", "A", 10);
        log.record("https://b.example", "B\ttabbed", 20);
        log.save(&path).expect("write");
        assert_eq!(History::load(&path), log);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_repeat_of_the_last_page_only_refreshes_the_timestamp() {
        let mut log = History::default();
        log.record("https://a.example", "A", 10);
        log.record("https://a.example", "A", 30);
        assert_eq!(log.search("").len(), 1);
        assert_eq!(log.search("")[0].at, 30);
    }

    #[test]
    fn the_cap_drops_the_oldest_visits() {
        let mut log = History::default();
        for index in 0..MAX_ENTRIES + 5 {
            log.record(&format!("https://example.com/{index}"), "", index as u64);
        }
        assert_eq!(log.search("").len(), MAX_ENTRIES);
        assert_eq!(
            log.search("").last().map(|visit| visit.url.as_str()),
            Some("https://example.com/5"),
            "the five oldest visits are the ones that fell off"
        );
    }

    #[test]
    fn search_matches_url_and_title_newest_first() {
        let mut log = History::default();
        log.record("https://rust-lang.org", "Rust", 1);
        log.record("https://example.com", "Example", 2);
        log.record("https://doc.rust-lang.org", "Docs", 3);
        let hits = log.search("rust");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].at, 3, "newest first");
        assert_eq!(log.search("").len(), 3, "an empty query lists everything");
    }

    #[test]
    fn an_absent_file_loads_empty() {
        let dir = temp_dir("absent");
        assert!(
            History::load(&dir.join("history.tsv"))
                .search("")
                .is_empty()
        );
    }
}
