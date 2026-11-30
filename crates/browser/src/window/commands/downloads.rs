//! Downloads panel key dispatch (F7-SAVE-AS).

use super::super::*;

impl WindowApp {
    /// Handles download-panel keys. `Ctrl+J` toggles the panel; while open, arrows move the
    /// selection, `p` pauses/resumes and `c` cancels the selected job (F7-SAVE-AS).
    pub(in crate::window) fn handle_download_panel_key(&mut self, key: &Key, ctrl: bool) -> bool {
        if ctrl && matches!(key, Key::Character(text) if text.eq_ignore_ascii_case("j")) {
            self.download_panel.toggle();
            self.request_repaint();
            return true;
        }
        if !self.download_panel.open {
            return false;
        }
        let count = self.download_manager.jobs().len();
        self.download_panel.clamp_selection(count);
        let action = match key {
            Key::Named(NamedKey::Escape) => DownloadAction::Close,
            Key::Named(NamedKey::ArrowUp) => DownloadAction::Move(-1),
            Key::Named(NamedKey::ArrowDown) => DownloadAction::Move(1),
            Key::Character(text) if text.eq_ignore_ascii_case("p") => DownloadAction::PauseResume,
            Key::Character(text) if text.eq_ignore_ascii_case("c") => DownloadAction::Cancel,
            _ => return false,
        };
        match action {
            DownloadAction::Close => self.download_panel.toggle(),
            DownloadAction::Move(delta) => self.download_panel.move_selection(delta, count),
            DownloadAction::PauseResume => {
                if let Some(job) = self
                    .download_manager
                    .jobs()
                    .get(self.download_panel.selected)
                {
                    let (id, state) = (job.id, job.state);
                    let result = match state {
                        crate::download::DownloadState::Downloading => {
                            self.download_manager.pause(id)
                        }
                        crate::download::DownloadState::Paused => self.download_manager.resume(id),
                        _ => Ok(()),
                    };
                    if let Err(error) = result {
                        self.notify(format!("cannot toggle download: {error}"));
                    }
                }
            }
            DownloadAction::Cancel => {
                if let Some(job) = self
                    .download_manager
                    .jobs()
                    .get(self.download_panel.selected)
                    && let Err(error) = self.download_manager.cancel(job.id)
                {
                    self.notify(format!("cannot cancel download: {error}"));
                }
            }
        }
        self.request_repaint();
        true
    }
}
