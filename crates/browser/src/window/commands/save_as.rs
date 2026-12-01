use super::super::*;

/// Appends the filename characters allowed in the visual Save-as dialog.
///
/// `MAX_SAVE_AS_CHARS` is a cap on the whole name, not on a single keystroke:
/// holding a key (or an IME commit) must not grow the buffer without bound.
fn append_save_name(name: &mut String, text: &str) {
    let used = name.chars().count();
    let remaining = crate::download::MAX_SAVE_AS_CHARS.saturating_sub(used);
    name.extend(
        text.chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | ' '))
            .take(remaining),
    );
}

impl WindowApp {
    /// Opens a native OS Save-as dialog when available, falling back cleanly to the
    /// visual in-window Save-as dialog (F7-SAVE-AS / M5#5) in headless/CI or when
    /// no desktop helper exists.
    pub(in crate::window) fn open_save_dialog(&mut self, html: bool) {
        let host = self
            .nav
            .current()
            .map(|url| url.host().to_owned())
            .unwrap_or_default();
        let base = if host.is_empty() {
            "page".to_owned()
        } else {
            host
        };
        let extension = if html { "html" } else { "png" };
        let name = crate::download::sanitize_save_as_name(&base, extension);
        let dir = crate::download::resolve_download_dir(self.download_dir.as_deref());
        let req = crate::platform::SaveFileRequest {
            title: if html {
                "Save Page As HTML".to_owned()
            } else {
                "Save Page As PNG".to_owned()
            },
            default_dir: Some(dir),
            default_name: name.clone(),
            filters: vec![crate::platform::FileFilter {
                label: if html { "HTML" } else { "PNG" }.to_owned(),
                extensions: vec![extension.to_owned()],
            }],
        };
        match self.run_native_save_dialog(&req) {
            crate::platform::NativeDialogOutcome::Selected(path) => {
                self.save_to_path(path, html);
                return;
            }
            crate::platform::NativeDialogOutcome::SelectedMany(mut paths) => {
                if let Some(path) = paths.pop() {
                    self.save_to_path(path, html);
                }
                return;
            }
            crate::platform::NativeDialogOutcome::Cancelled => {
                self.notify("save cancelled".to_string());
                return;
            }
            crate::platform::NativeDialogOutcome::Unavailable => {}
        }
        self.save_dialog = Some(SaveDialogState { name, html });
        self.request_repaint();
    }

    /// Handles a key while the Save-as dialog is open; returns `true` when consumed.
    pub(in crate::window) fn handle_save_dialog_key(
        &mut self,
        key: &Key,
        ctrl: bool,
        alt: bool,
        _shift: bool,
    ) -> bool {
        if self.save_dialog.is_none() {
            return false;
        }
        if matches!(key, Key::Named(NamedKey::Escape)) {
            self.save_dialog = None;
            self.request_repaint();
            return true;
        }
        if ctrl || alt {
            return false;
        }
        match key {
            Key::Named(NamedKey::Enter) => {
                if let Some(dialog) = self.save_dialog.take() {
                    self.confirm_save(dialog);
                }
                self.request_repaint();
                true
            }
            Key::Named(NamedKey::Tab) => {
                if let Some(dialog) = self.save_dialog.as_mut() {
                    dialog.toggle_format();
                }
                self.request_repaint();
                true
            }
            Key::Named(NamedKey::Backspace) => {
                if let Some(dialog) = self.save_dialog.as_mut() {
                    dialog.name.pop();
                }
                self.request_repaint();
                true
            }
            Key::Character(text) => {
                if let Some(dialog) = self.save_dialog.as_mut() {
                    append_save_name(&mut dialog.name, text);
                }
                self.request_repaint();
                true
            }
            _ => false,
        }
    }

    /// Writes the selected download with the user-provided file name.
    fn confirm_save(&mut self, dialog: SaveDialogState) {
        let dir = crate::download::resolve_download_dir(self.download_dir.as_deref());
        let name = crate::download::sanitize_save_as_name(
            &dialog.name,
            if dialog.html { "html" } else { "png" },
        );
        let path = crate::download::next_named_download_path(&dir, &name);
        self.save_to_path(path, dialog.html);
    }

    fn save_to_path(&mut self, path: std::path::PathBuf, html: bool) {
        let kind = if html {
            crate::download::DownloadKind::Html
        } else {
            crate::download::DownloadKind::Png
        };
        let result = if html {
            let Some(document) = self.document.as_deref() else {
                self.notify("no page to save yet".to_string());
                return;
            };
            let html_text = crate::download::serialize_document(document);
            crate::download::write_atomic(&path, html_text.as_bytes()).map(|bytes| {
                crate::download::SavedDownload {
                    path: path.clone(),
                    bytes,
                    kind,
                }
            })
        } else {
            let Some(frame) = self.store.frame() else {
                self.notify("no page to save yet".to_string());
                return;
            };
            crate::download::write_atomic(&path, &frame.png_bytes).map(|bytes| {
                crate::download::SavedDownload {
                    path: path.clone(),
                    bytes,
                    kind,
                }
            })
        };
        self.finish_download(result);
    }
}

impl WindowApp {
    /// Fetches and saves the page's CSS/JS/font/image subresources as a bounded batch
    /// (F7-SAVE-AS / #988), tracking every job in the bounded download manager.
    pub(in crate::window) fn save_page_resources(&mut self) {
        let urls = {
            let Some(document) = self.document.as_deref() else {
                self.notify("no page to save yet".to_string());
                return;
            };
            let mut urls = Vec::new();
            for (tag, attribute) in [
                ("link", "href"),
                ("script", "src"),
                ("img", "src"),
                ("source", "src"),
            ] {
                for node in document.get_elements_by_tag_name(tag) {
                    if let Some(value) = document
                        .try_node(node)
                        .and_then(|node| node.as_element())
                        .and_then(|element| element.get_attribute(attribute))
                    {
                        urls.push(value.to_owned());
                    }
                }
            }
            urls
        };
        let base_owned = self.nav.current().map(|url| url.as_str());
        let base = base_owned.as_deref();
        let plan =
            crate::download::plan_batch_downloads(&urls, base, crate::download::DEFAULT_MAX_JOBS);
        if plan.is_empty() {
            self.notify("no downloadable resources on this page".to_string());
            return;
        }
        let dir =
            crate::download::resolve_download_dir(self.download_dir.as_deref()).join("resources");
        let mut saved = 0usize;
        let mut failed = 0usize;
        for item in plan.items {
            let Ok(url) = megi_webview::net::Url::parse(&item.url) else {
                failed += 1;
                continue;
            };
            if let Ok(id) = self.download_manager.enqueue(&item.url, item.kind, None)
                && self.download_manager.start(id).is_ok()
            {
                // #1829: reuse the session's cookies/Origin when saving page resources;
                // a bare loader re-fetches anonymously and stores the login page.
                let document_url = self.nav.current().cloned();
                let mut loader = crate::images::loader_for_session_save(
                    &self.render_options,
                    document_url.as_ref(),
                );
                let outcome = loader
                    .load(&url)
                    .map_err(|error| error.to_string())
                    .and_then(|resource| {
                        let size = resource.bytes.len() as u64;
                        let _ = self.download_manager.progress(id, size);
                        crate::download::write_atomic(&dir.join(&item.filename), &resource.bytes)
                    });
                match outcome {
                    Ok(_) => {
                        let _ = self.download_manager.complete(id);
                        saved += 1;
                    }
                    Err(_) => {
                        let _ = self.download_manager.fail(id, "resource download failed");
                        failed += 1;
                    }
                }
            }
        }
        self.notify(format!(
            "saved {saved} resources ({failed} failed, {} skipped)",
            plan.skipped
        ));
    }
}

#[cfg(test)]
mod save_as_tests {
    use super::super::*;

    #[test]
    fn toggling_format_updates_the_filename_extension() {
        let mut dialog = SaveDialogState {
            name: "page.png".to_owned(),
            html: false,
        };
        dialog.toggle_format();
        assert!(dialog.html, "toggle must select HTML export");
        assert_eq!(dialog.name, "page.html", "extension must follow the format");

        dialog.toggle_format();
        assert!(!dialog.html, "toggle must return to PNG export");
        assert_eq!(dialog.name, "page.png");
    }

    #[test]
    fn toggling_format_preserves_an_unrelated_name() {
        let mut dialog = SaveDialogState {
            name: "my-page.txt".to_owned(),
            html: false,
        };
        dialog.toggle_format();
        assert_eq!(dialog.name, "my-page.html");
    }
}

#[cfg(test)]
mod save_name_tests {
    use super::*;

    #[test]
    fn appends_allowed_characters() {
        let mut name = String::new();
        append_save_name(&mut name, "page-01_final.png");
        assert_eq!(name, "page-01_final.png");
    }

    #[test]
    fn filters_path_separators_and_control_characters() {
        let mut name = String::new();
        append_save_name(&mut name, "../a/b\\c\n.html");
        assert_eq!(name, "..abc.html");
    }

    #[test]
    fn caps_the_whole_name_not_each_keystroke() {
        let mut name = String::new();
        append_save_name(&mut name, &"a".repeat(200));
        assert_eq!(name.chars().count(), crate::download::MAX_SAVE_AS_CHARS);
        append_save_name(&mut name, "more");
        assert_eq!(name.chars().count(), crate::download::MAX_SAVE_AS_CHARS);
    }

    #[test]
    fn a_near_full_name_accepts_only_the_remaining_characters() {
        let mut name = "x".repeat(crate::download::MAX_SAVE_AS_CHARS - 2);
        append_save_name(&mut name, "abcd");
        assert_eq!(name.chars().count(), crate::download::MAX_SAVE_AS_CHARS);
        assert!(name.ends_with("ab"));
    }
}
