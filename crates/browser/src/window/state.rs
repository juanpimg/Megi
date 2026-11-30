//! Window state and the leaf projections every other layer reads: viewport geometry,
//! the window title, repaints, the clipboard/dialog bridge and the focus model.
//!
//! Nothing here may call the render pipeline or a command module: this is the bottom of
//! the window DAG, so every layer above can depend on it without a cycle.

use super::*;

pub(super) struct WindowApp {
    pub(super) input: String,
    pub(super) title: String,
    pub(super) requested_width: u32,
    pub(super) requested_height: u32,
    pub(super) window: Option<Arc<Window>>,
    pub(super) context: Option<ShellContext>,
    pub(super) surface: Option<ShellSurface>,
    pub(super) proxy: EventLoopProxy<UserEvent>,
    /// Base render options for this session (cookie jar, CORS origin, scripting, ...).
    pub(super) render_options: megi_webview::render::RenderOptions,
    /// Real tab favicons decoded from applied frames, keyed by origin (#2384).
    pub(super) favicons: crate::favicon::FaviconCache,
    pub(super) metrics: WindowMetrics,
    pub(super) scale_factor: f64,
    pub(super) scroll: ScrollState,
    pub(super) store: FrameStore,
    /// Per-site renderer pool (ADR-004 phase 2).
    pub(super) render_pool: Option<RendererPool>,
    /// OS renderer process and its queued replies (ADR-004 phase 3).
    pub(super) process_pool: Option<crate::ipc::ProcessRenderPool>,
    pub(super) use_process_render: bool,
    pub(super) process_messages: std::collections::VecDeque<crate::worker::WorkerMessage>,
    pub(super) debounce: Debounce,
    /// Coalesces find-in-page query changes into one render (#1830).
    pub(super) find_render: crate::worker::FindRenderCoalescer,
    pub(super) pending_metrics: Option<WindowMetrics>,
    pub(super) error: Option<String>,
    pub(super) content_capped: bool,
    /// Session history for this window (click/back/forward/reload).
    pub(super) nav: NavigationState,
    /// Clickable link regions of the currently displayed frame (page CSS coordinates).
    pub(super) links: Vec<LinkRegion>,
    /// `<title>` of the currently displayed document.
    pub(super) doc_title: Option<String>,
    /// Latest physical cursor position over the window.
    pub(super) cursor: Option<(f64, f64)>,
    /// Shell control under the pointer, mirrored into `chrome::ShellView`.
    pub(super) shell_hover: Option<crate::chrome::ShellHit>,
    /// Keyboard-focused shell control, mirrored into `chrome::ShellView`.
    pub(super) shell_focus: Option<crate::chrome::ShellHit>,
    /// Phase 2 shell chrome state: compact band, rail peek, reduced motion.
    pub(super) chrome_mode: super::chrome_mode::ChromeMode,
    /// Current keyboard modifiers (for Alt+←/→ and Ctrl+zoom/L).
    pub(super) modifiers: ModifiersState,
    /// Current page zoom factor (50–300 %).
    pub(super) zoom: f64,
    /// Auto-refresh timer for pages with pending page timers.
    pub(super) refresh: RefreshTimer,
    /// Scripts executed by the frame on screen.
    pub(super) frame_scripts_executed: usize,
    /// Page timers left pending by the frame on screen (auto-refresh trigger).
    pub(super) frame_timers_pending: usize,
    /// Non-fatal render warnings of the frame on screen.
    pub(super) frame_warnings: usize,
    /// Script errors of the frame on screen.
    pub(super) frame_script_errors: usize,
    /// Form controls of the frame on screen (page CSS coordinates).
    pub(super) forms: Vec<FormControl>,
    /// Focus model over `focus_targets`.
    pub(super) focus: FocusState,
    /// Keyboard-focusable elements in document order (form controls and `<a href>`),
    /// rebuilt on every applied frame (#1517).
    pub(super) focus_targets: Vec<FocusTarget>,
    /// Text editor for the focused text control (`None` for buttons/checkboxes).
    pub(super) editor: Option<TextEdit>,
    /// Active IME composition state (#1519).
    pub(super) ime: crate::forms::ImeState,
    /// Visual Save-as dialog (F7-SAVE-AS), open when `Some`.
    pub(super) save_dialog: Option<super::types::SaveDialogState>,
    /// DOM snapshot of the frame on screen (source for editing re-renders).
    pub(super) document: Option<Arc<megi_webview::core::Document>>,
    /// O(1) in-place DOM form patcher and JS UI-event debouncer (#2199).
    pub(super) live_forms: crate::forms::LiveFormPatcher,
    /// Pending button id whose pressed state must be released after the next frame.
    pub(super) release_button: Option<u32>,
    /// Find-in-page state (query, hits, current hit).
    pub(super) find: FindState,
    /// Whether the find prompt is open (typing edits the query).
    pub(super) find_editing: bool,
    /// Open tabs and the active one.
    pub(super) tabs: TabsState,
    /// Highlight rectangles of the last frame (page CSS coordinates).
    pub(super) find_rects: Vec<crate::links::CssRect>,
    /// Address bar state (Ctrl+L).
    pub(super) address: AddressBar,
    /// Open `<select>` dropdown, if any.
    pub(super) dropdown: Option<DropdownState>,
    /// Session file to load/save (`None` = persistence disabled).
    pub(super) session_path: Option<std::path::PathBuf>,
    /// Download directory override.
    pub(super) download_dir: Option<std::path::PathBuf>,
    /// Debounced session save (dirty flag + timer, #36).
    pub(super) session_autosave: SessionAutosave,
    /// Transient status notice shown in the window title (downloads/session).
    pub(super) status: Option<String>,
    /// Render worker has a request in flight for the active tab (loading indicator).
    pub(super) render_pending: bool,
    /// Open overflow menu for hidden tabs.
    pub(super) overflow_menu: Option<crate::chrome::OverflowMenu>,
    /// URL of the link under the cursor (bottom status bar).
    pub(super) hover_url: Option<String>,
    /// Open right-click context menu.
    pub(super) context_menu: Option<ContextMenu>,
    /// Native OS clipboard bridge with bounded in-process fallback (M5#5).
    pub(super) clipboard: crate::platform::OsClipboard,
    /// Native OS file-picker/message dialog dispatcher (M5#5).
    pub(super) dialogs: crate::platform::OsDialogs,
    /// Platform accessibility adapter (ADR-002): publishes the shell snapshot to AT-SPI/UIA.
    #[cfg(feature = "a11y")]
    pub(super) accessibility_adapter: Option<accesskit_winit::Adapter>,
    /// Pure state tracking which tree signature was last published.
    #[cfg(feature = "a11y")]
    pub(super) accessibility_publisher: crate::a11y_backend::AccessibilityPublisher,
    /// Global recent history (newest first) for Ctrl+H and the internal history page.
    pub(super) recent_history: RecentHistory,
    /// Open Ctrl+H history menu.
    pub(super) history_menu: Option<HistoryMenu>,
    /// Download progress/last-download state shown in the status bar.
    pub(super) download: crate::download::DownloadProgress,
    /// Download manager + panel UI state (F7-SAVE-AS).
    pub(super) download_manager: crate::download::DownloadManager,
    pub(super) download_panel: super::types::DownloadPanelState,
    /// Last clicked option of a multi-select list (Shift range anchor).
    pub(super) multi_anchor: Option<(u32, usize)>,
    /// Form control under the mouse (native hover visual).
    pub(super) hover_form: Option<usize>,
    /// Per-origin zoom memory (persisted in the session when enabled).
    pub(super) site_zooms: Vec<(String, f64)>,
    /// Reader-mode data URL for the current `about:reader` view.
    pub(super) reader_html: Option<String>,
    /// Vertical tab rail visibility. Closed by default so legacy pixels are unchanged.
    pub(super) rail_open: bool,
    /// Whether the open rail shows titles and close targets. Phase 2 reuses this for
    /// hover-peek without changing the page viewport.
    pub(super) rail_expanded: bool,
    /// Whether the pointer is over a rail row (hover highlight).
    pub(super) rail_hover: bool,
    /// Cached tab titles for `RailView`, refreshed before layout and paint.
    pub(super) rail_labels: Vec<String>,
}

impl WindowApp {
    /// Writes text to the OS clipboard (or falls back to in-process cache).
    pub(super) fn write_clipboard(&mut self, text: &str) -> crate::platform::ClipboardWriteOutcome {
        self.clipboard.write_text(text)
    }

    /// Reads text from the OS clipboard (or falls back to in-process cache).
    pub(super) fn read_clipboard(&mut self) -> Option<String> {
        self.clipboard.read_text()
    }

    /// Opens a native "Save File" dialog if a desktop helper is active.
    pub(super) fn run_native_save_dialog(
        &self,
        req: &crate::platform::SaveFileRequest,
    ) -> crate::platform::NativeDialogOutcome {
        self.dialogs.save_file(req)
    }
    /// Handles a left click: resolves the link under the cursor and navigates to it.
    /// Converts a physical cursor position into page CSS coordinates (scroll/zoom aware).
    pub(super) fn page_viewport_height(&self) -> u32 {
        self.metrics
            .css_height
            .saturating_sub(chrome::CHROME_HEIGHT as u32)
            .max(1)
    }

    /// Page width available after the shell sidebar column is reserved.
    ///
    /// The dark shell paints a sidebar of `sidebar_width()` CSS pixels, not the
    /// legacy 168 px rail; the renderer and the blit must agree with it or the
    /// page is clipped under the sidebar (#UI-TARGET).
    pub fn page_viewport_width(&self) -> u32 {
        if self.rail_open {
            let sidebar = chrome::sidebar_width(self.metrics.css_width as f32).ceil() as u32;
            self.metrics.css_width.saturating_sub(sidebar).max(1)
        } else {
            rail_state::page_viewport_width_for(
                self.metrics.css_width,
                self.rail_open,
                self.rail_expanded,
            )
        }
    }

    /// CSS width of the rail column; zero while closed to preserve legacy pixels.
    pub fn rail_css_width(&self) -> f32 {
        rail_state::css_width_for(self.rail_open, self.rail_expanded)
    }

    pub(super) fn sync_rail_labels(&mut self) {
        self.rail_labels = workspace_chrome_titles(&self.tabs);
    }

    /// Rail view used by both hit-testing and painting; `None` while closed.
    pub fn rail_view(&self) -> Option<chrome::RailView<'_>> {
        let view = rail_state::view_for(
            self.rail_open,
            self.rail_expanded,
            &self.rail_labels,
            workspace_chrome_active(&self.tabs),
            None,
        )?;
        if !self.rail_hover {
            return Some(view);
        }
        let layout = chrome::layout_rail(
            self.metrics.css_width as f32,
            self.metrics.css_height as f32,
            self.metrics.scale as f32,
            &view,
        );
        let hover = self.cursor.and_then(|(physical_x, physical_y)| {
            let scale = self.metrics.scale;
            chrome::rail_hit(
                &layout,
                (physical_x / scale) as f32,
                (physical_y / scale) as f32,
            )
        });
        let hover = hover.and_then(|hit| match hit {
            chrome::RailHit::Activate(index) | chrome::RailHit::Close(index) => Some(index),
            _ => None,
        });
        Some(chrome::RailView { hover, ..view })
    }

    /// Updates the window title: document `<title>` + short URL, zoom/scroll percentages,
    /// warning/script-error counters, error text (errors take precedence) and the clipping
    /// marker.
    pub(super) fn update_title(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        let page = match self.nav.current() {
            Some(url) => title::page_title(self.doc_title.as_deref(), url),
            None => match megi_webview::net::Url::parse(&self.input) {
                Ok(url) => title::page_title(self.doc_title.as_deref(), &url),
                Err(_) => title::FALLBACK_NAME.to_owned(),
            },
        };
        let status = StatusSummary {
            zoom: self.zoom,
            scroll_percent: self.scroll.percent(),
            warnings: self.frame_warnings,
            script_errors: self.frame_script_errors,
        };
        let title = title::status_title(&page, &status, self.error.as_deref(), self.content_capped);
        let title = TabsState::indexed_title(
            self.tabs.visible_active_index(),
            self.tabs.visible_len(),
            &title,
        );
        window.set_title(&title);
    }

    /// Repaints the window without changing the title.
    pub(super) fn request_repaint(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Sets a transient status notice (downloads/session events) and echoes it to stdout.
    pub(super) fn notify(&mut self, message: String) {
        println!("megi: {message}");
        self.status = Some(message);
        self.update_title();
        self.request_repaint();
    }

    /// Unique URLs from the active workspace's tabs, newest first (autocomplete source).
    pub(super) fn address_history(&self) -> Vec<String> {
        let mut seen = std::collections::BTreeSet::new();
        let mut urls = Vec::new();
        for tab in self.tabs.visible_tabs() {
            for url in tab.navigation.history().iter().rev() {
                let value = url.as_str();
                if seen.insert(value.clone()) {
                    urls.push(value);
                }
            }
        }
        urls
    }

    /// URL text shown in the address bar (current history entry, else the input).
    pub(super) fn current_url_text(&self) -> String {
        self.nav.current_url().unwrap_or_else(|| self.input.clone())
    }

    pub(super) fn page_coordinates(&self, physical_x: f64, physical_y: f64) -> (f32, f32) {
        let chrome_px =
            f64::from(self.chrome_mode.state(Instant::now()).band_css) * self.metrics.scale;
        physical_to_page(
            // The rail occupies the leftmost physical columns; page hit-testing
            // must use the same shifted window as `present_region_with_insets`.
            physical_x
                - rail_state::physical_offset_for(
                    self.metrics.scale,
                    self.rail_open,
                    self.rail_expanded,
                ),
            (physical_y - chrome_px).max(0.0),
            // The effective scale includes page zoom: `present_region` maps CSS pixels
            // with device_scale * zoom, so hit-testing must use the same factor.
            self.metrics.scale,
            self.scroll.offset(),
        )
    }

    /// The form control currently focused, if the focus target is one.
    pub(super) fn focused_control(&self) -> Option<&FormControl> {
        let target = self.focus.focused()?;
        let FocusTarget::Control(form_id) = self.focus_targets.get(target)? else {
            return None;
        };
        self.forms
            .iter()
            .find(|control| control.form_id == *form_id)
    }

    /// The link region currently focused, if the focus target is one.
    pub(super) fn focused_link(&self) -> Option<&LinkRegion> {
        let target = self.focus.focused()?;
        let FocusTarget::Link(node) = self.focus_targets.get(target)? else {
            return None;
        };
        self.links.iter().find(|region| region.node == Some(*node))
    }

    /// Raster scale taken from winit's device `scale_factor` (**not** page zoom:
    /// zoom already changes the CSS viewport and is applied by presentation).
    pub(super) fn raster_scale(&self) -> f32 {
        crate::scale::sanitize_scale(self.scale_factor) as f32
    }
}
