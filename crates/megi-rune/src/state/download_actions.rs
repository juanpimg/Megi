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
        let name = href
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("descarga");
        let _ = self.downloads.start_download(name, href);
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
        let active_id = self
            .downloads
            .entries()
            .iter()
            .find(|e| e.is_active())
            .map(|e| e.id);
        match payload {
            DownloadPayload::Failed { reason } => {
                if let Some(id) = active_id {
                    self.downloads.mark_failed(id, reason.clone());
                }
                self.downloads_error = Some(reason);
            }
            DownloadPayload::Ready { name, bytes } => {
                let dir = self.downloads_dir.clone();
                let total_bytes = bytes.len() as u64;
                match write_unique(&dir, &name, &bytes) {
                    Ok(path) => {
                        let url = self.tab().loaded_url.clone();
                        let saved_name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or(name);
                        let saved_path = path.display().to_string();
                        if let Some(id) = active_id {
                            self.downloads.update_progress(
                                id,
                                total_bytes,
                                Some(total_bytes),
                                total_bytes,
                            );
                            self.downloads.mark_completed(
                                id,
                                saved_name.clone(),
                                saved_path,
                                total_bytes,
                            );
                        } else {
                            let next_id = self.downloads.entries().len() as u64 + 1;
                            self.downloads.push(DownloadEntry::completed(
                                next_id,
                                saved_name.clone(),
                                url,
                                saved_path,
                                total_bytes,
                            ));
                        }
                        self.persist_downloads();
                        self.downloads_error = None;
                        self.downloads_open = true;
                        self.show_toast(&format!("Descarga completa: {saved_name}"), 0.0, 2.5);
                    }
                    Err(error) => {
                        if let Some(id) = active_id {
                            self.downloads.mark_failed(id, error.to_string());
                        }
                        self.downloads_error = Some(format!("no se pudo guardar: {error}"));
                    }
                }
            }
        }
    }

    /// Opens a completed download with the system handler (`xdg-open`).
    pub fn open_download_file(&mut self, index: usize) {
        let Some(path) = self.downloads.entries().get(index).map(|e| e.path.clone()) else {
            return;
        };
        launch_xdg_open(self, Path::new(&path), "archivo");
    }

    /// Opens the parent directory containing the downloaded file.
    pub fn reveal_download_folder(&mut self, index: usize) {
        let Some(parent) = self
            .downloads
            .entries()
            .get(index)
            .and_then(|e| Path::new(&e.path).parent().map(PathBuf::from))
        else {
            return;
        };
        launch_xdg_open(self, &parent, "carpeta");
    }

    /// Cancels an active transfer by identifier.
    pub fn cancel_download(&mut self, id: u64) {
        if self.downloads.cancel(id) {
            self.show_toast("Descarga cancelada", 0.0, 2.0);
        }
    }

    /// Count of in-progress downloads shown in the toolbar badge.
    #[must_use]
    pub fn active_downloads_count(&self) -> usize {
        self.downloads.active_count()
    }
}

fn launch_xdg_open(state: &mut State, target: &Path, kind: &str) {
    if !target.exists() {
        state.show_toast(
            &format!("No existe el {kind}: {}", target.display()),
            0.0,
            2.5,
        );
        return;
    }
    match std::process::Command::new("xdg-open").arg(target).spawn() {
        Ok(_) => state.show_toast(&format!("Abriendo {kind}"), 0.0, 1.5),
        Err(err) => state.show_toast(&format!("No se pudo abrir: {err}"), 0.0, 2.5),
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

    #[test]
    fn active_download_can_cancel_and_missing_file_open_never_panics() {
        let mut state = State::default();
        let id = state
            .downloads
            .start_download("clip.mp4", "https://example.com/clip.mp4");
        assert_eq!(state.active_downloads_count(), 1);
        state.cancel_download(id);
        assert_eq!(state.active_downloads_count(), 0);
        state.open_download_file(0);
        state.reveal_download_folder(0);
    }
}
