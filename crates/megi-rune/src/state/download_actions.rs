//! Saving a page's resource to disk and remembering it in the downloads panel.

use std::path::{Path, PathBuf};

use super::worker::DownloadPayload;
use super::{State, downloads::DownloadEntry};
use crate::state::downloads::Downloads;

impl State {
    /// Loads the persisted download list into the shell.
    pub fn load_downloads(&mut self) {
        self.downloads = Downloads::load(&self.downloads_path);
    }
}

impl State {
    /// Asks the worker to fetch `href` for the active tab.
    pub fn start_download(&mut self, href: &str) {
        let tab_id = self.tab().id;
        self.downloads_error = None;
        self.nav.download(tab_id, href.to_owned());
    }
}

impl State {
    /// Downloads the page currently shown.
    pub fn download_current_page(&mut self) {
        let href = self.tab().loaded_url.clone();
        if href.is_empty() {
            self.downloads_error = Some("no hay página que descargar".to_owned());
            return;
        }
        self.start_download(&href);
    }
}

impl State {
    /// Writes a finished transfer to the download directory and records it.
    pub fn apply_download(&mut self, payload: DownloadPayload) {
        match payload {
            DownloadPayload::Failed { reason } => self.downloads_error = Some(reason),
            DownloadPayload::Ready { name, bytes } => {
                let dir = self.downloads_dir.clone();
                match write_unique(&dir, &name, &bytes) {
                    Ok(path) => {
                        let url = self.tab().loaded_url.clone();
                        self.downloads.push(DownloadEntry {
                            name: path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or(name),
                            url,
                            path: path.display().to_string(),
                        });
                        self.persist_downloads();
                        self.downloads_error = None;
                        self.downloads_open = true;
                    }
                    Err(error) => {
                        self.downloads_error = Some(format!("no se pudo guardar: {error}"));
                    }
                }
            }
        }
    }
}

impl State {
    /// Toggles the downloads panel.
    pub fn toggle_downloads_panel(&mut self) {
        self.downloads_open = !self.downloads_open;
    }
}

impl State {
    /// Closes the downloads panel.
    pub fn close_downloads_panel(&mut self) {
        self.downloads_open = false;
    }
}

impl State {
    /// Forgets the list (the files stay on disk).
    pub fn clear_downloads(&mut self) {
        self.downloads.clear();
        self.persist_downloads();
    }

    fn persist_downloads(&self) {
        // A read-only home must not break the browser: the list is a convenience.
        let _ = self.downloads.save(&self.downloads_path);
    }
}

/// Writes `bytes` into `dir` under `name`, adding ` (n)` before the extension when taken.
fn write_unique(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem.to_owned(), format!(".{extension}")),
        _ => (name.to_owned(), String::new()),
    };
    for attempt in 0..1000 {
        let candidate = if attempt == 0 {
            format!("{stem}{extension}")
        } else {
            format!("{stem} ({attempt}){extension}")
        };
        let path = dir.join(candidate);
        if path.exists() {
            continue;
        }
        std::fs::write(&path, bytes)?;
        return Ok(path);
    }
    Err(std::io::Error::other(
        "no hay un nombre libre en el directorio",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("megi-save-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    #[test]
    fn a_taken_name_gets_a_counter() {
        let dir = temp_dir("unique");
        let first = write_unique(&dir, "nota.txt", b"uno").expect("first");
        let second = write_unique(&dir, "nota.txt", b"dos").expect("second");

        assert_eq!(first.file_name().unwrap(), "nota.txt");
        assert_eq!(second.file_name().unwrap(), "nota (1).txt");
        assert_eq!(std::fs::read(&second).unwrap(), b"dos");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_without_extension_still_counts_up() {
        let dir = temp_dir("noext");
        let _ = write_unique(&dir, "LEEME", b"uno").expect("first");
        let second = write_unique(&dir, "LEEME", b"dos").expect("second");
        assert_eq!(second.file_name().unwrap(), "LEEME (1)");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod action_tests {
    use super::*;
    use crate::state::worker::DownloadPayload;

    #[test]
    fn a_failed_transfer_reports_the_reason() {
        let mut state = State::default();
        state.apply_download(DownloadPayload::Failed {
            reason: "no se pudo descargar: timeout".to_owned(),
        });
        assert_eq!(
            state.downloads_error.as_deref(),
            Some("no se pudo descargar: timeout")
        );
        assert!(state.downloads.entries().is_empty());
    }

    #[test]
    fn a_ready_payload_is_written_and_listed() {
        let dir = std::env::temp_dir().join(format!("megi-apply-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut state = State {
            downloads_dir: dir.clone(),
            downloads_path: dir.join("downloads.tsv"),
            ..State::default()
        };

        state.apply_download(DownloadPayload::Ready {
            name: "nota.txt".to_owned(),
            bytes: b"hola".to_vec(),
        });

        assert_eq!(state.downloads.entries().len(), 1);
        assert_eq!(state.downloads.entries()[0].name, "nota.txt");
        assert!(state.downloads_open);
        assert_eq!(std::fs::read(dir.join("nota.txt")).unwrap(), b"hola");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
