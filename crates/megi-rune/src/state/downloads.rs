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

/// Transfer lifecycle of one download row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadStatus {
    Downloading {
        received_bytes: u64,
        total_bytes: Option<u64>,
        bytes_per_sec: u64,
    },
    Completed {
        total_bytes: u64,
    },
    Failed {
        reason: String,
    },
    Cancelled,
}

impl Default for DownloadStatus {
    fn default() -> Self {
        Self::Completed { total_bytes: 0 }
    }
}

/// One saved or active transfer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadEntry {
    pub id: u64,
    /// File name on disk.
    pub name: String,
    /// Source URL.
    pub url: String,
    /// Absolute path the bytes were written to.
    pub path: String,
    pub status: DownloadStatus,
}

impl DownloadEntry {
    /// Builds a completed download entry.
    #[must_use]
    pub fn completed(
        id: u64,
        name: impl Into<String>,
        url: impl Into<String>,
        path: impl Into<String>,
        total_bytes: u64,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            url: url.into(),
            path: path.into(),
            status: DownloadStatus::Completed { total_bytes },
        }
    }

    /// Fraction `0.0..=1.0` while downloading with known size, or `None`.
    #[must_use]
    pub fn progress_fraction(&self) -> Option<f32> {
        match self.status {
            DownloadStatus::Downloading {
                received_bytes,
                total_bytes: Some(total),
                ..
            } if total > 0 => Some((received_bytes as f32 / total as f32).clamp(0.0, 1.0)),
            DownloadStatus::Completed { .. } => Some(1.0),
            _ => None,
        }
    }

    /// `true` while bytes are actively arriving.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        matches!(self.status, DownloadStatus::Downloading { .. })
    }

    /// Concise status summary for the panel row.
    #[must_use]
    pub fn status_label(&self) -> String {
        match &self.status {
            DownloadStatus::Downloading {
                received_bytes,
                total_bytes,
                bytes_per_sec,
            } => {
                let speed = Downloads::format_speed(*bytes_per_sec);
                if let Some(total) = total_bytes.filter(|&t| t > 0) {
                    let pct = ((*received_bytes as f64 / total as f64) * 100.0).clamp(0.0, 100.0);
                    format!("{pct:.0}% · {speed}")
                } else {
                    format!("{} · {speed}", format_bytes(*received_bytes))
                }
            }
            DownloadStatus::Completed { total_bytes } if *total_bytes > 0 => {
                format!("Completada · {}", format_bytes(*total_bytes))
            }
            DownloadStatus::Completed { .. } => "Completada".to_owned(),
            DownloadStatus::Failed { reason } => format!("Error: {reason}"),
            DownloadStatus::Cancelled => "Cancelada".to_owned(),
        }
    }
}

/// Persisted download history plus active in-memory transfers.
#[derive(Debug)]
pub struct Downloads {
    entries: Vec<DownloadEntry>,
    next_id: u64,
}

impl Default for Downloads {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 1,
        }
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{bytes} B")
    }
}

impl Downloads {
    /// Reads the list at `path`, ignoring missing files and malformed lines.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut entries = Vec::new();
        let mut next_id = 1u64;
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
            entries.push(DownloadEntry::completed(
                next_id,
                unescape(name),
                unescape(url),
                unescape(saved),
                0,
            ));
            next_id += 1;
        }
        entries.truncate(MAX_ENTRIES);
        Self { entries, next_id }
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
            if !matches!(entry.status, DownloadStatus::Completed { .. }) {
                continue;
            }
            text.push_str(&escape(&entry.name));
            text.push('\t');
            text.push_str(&escape(&entry.url));
            text.push('\t');
            text.push_str(&escape(&entry.path));
            text.push('\n');
        }
        std::fs::write(path, text)
    }

    /// Formats a throughput rate as `B/s`, `KB/s`, or `MB/s`.
    #[must_use]
    pub fn format_speed(bytes_per_sec: u64) -> String {
        format!("{}/s", format_bytes(bytes_per_sec))
    }

    /// Registers a new active download at the front and returns its identifier.
    pub fn start_download(&mut self, name: impl Into<String>, url: impl Into<String>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.push(DownloadEntry {
            id,
            name: name.into(),
            url: url.into(),
            path: String::new(),
            status: DownloadStatus::Downloading {
                received_bytes: 0,
                total_bytes: None,
                bytes_per_sec: 0,
            },
        });
        id
    }

    /// Updates progress metrics on an active transfer.
    pub fn update_progress(
        &mut self,
        id: u64,
        received_bytes: u64,
        total_bytes: Option<u64>,
        bytes_per_sec: u64,
    ) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id)
            && entry.is_active()
        {
            entry.status = DownloadStatus::Downloading {
                received_bytes,
                total_bytes,
                bytes_per_sec,
            };
        }
    }

    /// Marks transfer `id` as completed on disk.
    pub fn mark_completed(
        &mut self,
        id: u64,
        name: impl Into<String>,
        path: impl Into<String>,
        total_bytes: u64,
    ) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.name = name.into();
            entry.path = path.into();
            entry.status = DownloadStatus::Completed { total_bytes };
        }
    }

    /// Marks transfer `id` as failed with `reason`.
    pub fn mark_failed(&mut self, id: u64, reason: impl Into<String>) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.status = DownloadStatus::Failed {
                reason: reason.into(),
            };
        }
    }

    /// Cancels an active download, returning `true` if its state changed.
    pub fn cancel(&mut self, id: u64) -> bool {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id)
            && entry.is_active()
        {
            entry.status = DownloadStatus::Cancelled;
            return true;
        }
        false
    }

    /// Number of transfers currently in progress.
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.entries.iter().filter(|e| e.is_active()).count()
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
        list.push(DownloadEntry::completed(
            1,
            "informe.pdf",
            "https://example.com/informe.pdf",
            "/tmp/informe.pdf",
            0,
        ));
        list.save(&path).expect("save");

        let loaded = Downloads::load(&path);
        assert_eq!(loaded.entries(), list.entries());
    }

    #[test]
    fn newest_entry_comes_first() {
        let mut list = Downloads::default();
        for (i, name) in ["a.txt", "b.txt"].into_iter().enumerate() {
            list.push(DownloadEntry::completed(
                i as u64 + 1,
                name,
                format!("https://example.com/{name}"),
                format!("/tmp/{name}"),
                0,
            ));
        }
        assert_eq!(list.entries()[0].name, "b.txt");
    }

    #[test]
    fn the_cap_drains_the_oldest() {
        let mut list = Downloads::default();
        for index in 0..MAX_ENTRIES + 5 {
            list.push(DownloadEntry::completed(
                index as u64 + 1,
                format!("f{index}"),
                "https://example.com",
                "/tmp",
                0,
            ));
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

    #[test]
    fn tracks_progress_speed_cancel_and_active_badge_count() {
        let mut list = Downloads::default();
        let id1 = list.start_download("video.mp4", "https://example.com/video.mp4");
        let id2 = list.start_download("notes.pdf", "https://example.com/notes.pdf");
        assert_eq!(list.active_count(), 2);

        list.update_progress(id1, 512 * 1024, Some(1024 * 1024), 256 * 1024);
        let first = list.entries().iter().find(|e| e.id == id1).unwrap();
        assert!((first.progress_fraction().unwrap() - 0.5).abs() < 0.01);
        assert_eq!(Downloads::format_speed(256 * 1024), "256 KB/s");
        assert!(first.status_label().contains("50%"));

        assert!(list.cancel(id2));
        assert_eq!(list.active_count(), 1);
        list.mark_completed(id1, "video.mp4", "/tmp/video.mp4", 1024 * 1024);
        assert_eq!(list.active_count(), 0);
        assert!(!list.cancel(id1), "completed downloads cannot be cancelled");
    }
}
