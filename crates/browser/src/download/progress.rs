#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownloadProgress {
    saving: Option<String>,

    last: Option<String>,
}

impl DownloadProgress {
    pub const fn new() -> Self {
        Self {
            saving: None,
            last: None,
        }
    }

    pub fn begin(&mut self, name: impl Into<String>) {
        self.saving = Some(name.into());
    }

    pub fn complete(&mut self, name: impl Into<String>) {
        self.saving = None;
        self.last = Some(name.into());
    }

    pub fn finish(&mut self) {
        if let Some(name) = self.saving.take() {
            self.last = Some(name);
        }
    }

    pub fn status_text(&self) -> Option<String> {
        if let Some(name) = &self.saving {
            Some(format!("guardando… {name}"))
        } else {
            self.last
                .as_ref()
                .map(|name| format!("última descarga: {name}"))
        }
    }

    pub fn last(&self) -> Option<&str> {
        self.last.as_deref()
    }
}

#[cfg(test)]
mod progress_tests {
    use super::*;

    #[test]
    fn download_progress_complete_uses_the_actual_name() {
        let mut progress = DownloadProgress::new();
        progress.begin("hint");
        progress.complete("megi-example-com-1.png");
        assert_eq!(progress.last(), Some("megi-example-com-1.png"));
        assert_eq!(
            progress.status_text().as_deref(),
            Some("última descarga: megi-example-com-1.png")
        );
    }

    #[test]
    fn download_progress_state_is_deterministic() {
        let mut progress = DownloadProgress::new();
        assert_eq!(progress.status_text(), None);
        progress.begin("megi-example-1.png");
        assert_eq!(
            progress.status_text().as_deref(),
            Some("guardando… megi-example-1.png")
        );
        progress.finish();
        assert_eq!(
            progress.status_text().as_deref(),
            Some("última descarga: megi-example-1.png")
        );
        assert_eq!(progress.last(), Some("megi-example-1.png"));
        progress.begin("file.bin");
        progress.finish();
        assert_eq!(progress.last(), Some("file.bin"));
    }
}
