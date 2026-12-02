//! # Megi browser library (`megi-browser`)
//!
//! Non-UI services for the Megi engine: headless rendering, PDF export, WebDriver BiDi,
//! DevTools, native OS integration, sessions, downloads, extensions and accessibility
//! snapshots. The interactive shell is `megi-rune`; this crate intentionally no longer
//! owns a window or an event loop.
//!
//! The library is `#![forbid(unsafe_code)]` and is exercised by the headless tests.

#![forbid(unsafe_code)]

/// Accessibility snapshot helpers shared with the headless renderer.
pub mod a11y;
pub mod audio;
pub mod chrome;
pub mod cli;
pub mod convert;
/// M7 foundation: DevTools protocol endpoint (HTTP discovery + WebSocket JSON-RPC).
#[cfg(feature = "full")]
pub mod devtools;
pub mod download;
pub mod error;
pub mod extensions;
/// Tab favicons and deterministic fallback dots.
pub use megi_webview::favicon;
pub mod find;
pub mod forms;
pub mod headless;
pub mod history;
pub mod i18n;
pub mod images;
pub mod ipc;
pub mod links;
pub mod native;
pub mod navigation;
pub mod pages;
pub mod pdf;
pub mod platform;
pub mod present;
pub mod reader;
pub mod refresh;
pub mod scale;
pub mod scroll;
pub mod session;
pub mod site;
pub mod sync;
pub mod tabs;
pub mod title;
/// M7 WebDriver BiDi endpoint (HTTP `/status` + WebSocket JSON-RPC).
#[cfg(feature = "full")]
pub mod webdriver;
pub mod worker;
pub mod zoom;

pub use a11y::{
    AccessNode, SnapshotNode, collect as collect_access, focus_order, is_hidden, name, role,
    serialize as accessibility_json, snapshot as accessibility_snapshot,
};
pub use chrome::{
    ADDRESS_BAR_HEIGHT, AddressBar, CHROME_HEIGHT, ChromeView, DropdownList, DropdownState,
    TAB_STRIP_HEIGHT, TabHit, TabRect, TabStripLayout, address_bar_rect, draw_chrome,
    dropdown_layout, in_chrome, layout_tabs, resolve_address, tab_strip_hit, truncate_title,
};
pub use cli::{CliArgs, LaunchMode, finish_args, parse_args, parse_cli};
pub use convert::{PIXEL_FORMAT, expected_buffer_len, pixmap_to_0rgb};
pub use download::{
    DOWNLOAD_PREFIX, DownloadKind, MAX_HOST_CHARS, SavedDownload, default_download_dir,
    download_file_name, is_png, next_download_path, resolve_download_dir, sanitize_host, save_html,
    save_png,
};
pub use error::ShellError;
pub use find::{
    FindMatch, FindState, HIGHLIGHT_ALPHA, HIGHLIGHT_CURRENT_ALPHA, HIGHLIGHT_RGB, highlight_rects,
    overlay_highlights_dest, overlay_highlights_dest_with_offset, overlay_highlights_pixmap,
    scroll_offset_for, search,
};
pub use forms::{
    ACTIVE_ATTR, FOCUS_ATTR, FORM_ID_ATTR, FocusState, FormControl, FormControlKind,
    FormSubmission, ImeState, TextEdit, assign_form_ids, collect_controls, control_at,
    form_get_target, form_submission, form_urlencode, form_urlencoded, patch_control,
    snapshot_data_url,
};
pub use headless::{
    ScreenshotInfo, accessibility_tree, render_target, render_target_with_chrome,
    render_target_with_chrome_compact, render_target_with_chrome_menu, render_target_with_find,
    render_target_with_options, save_screenshot, screenshot, screenshot_with_chrome,
    screenshot_with_chrome_compact, screenshot_with_find, screenshot_with_options,
};
pub use history::{
    HistoryEntry, HistoryLog, HistoryMenu, MAX_RECENT_HISTORY, MAX_TAB_HISTORY, RecentHistory,
    history_page_html, is_history_url,
};
pub use images::{ImageRegion, collect_image_regions, image_at};
pub use links::{
    CssRect, LinkError, LinkRegion, collect_link_regions, find_link_at, is_navigable, link_url_at,
    physical_to_page, resolve_href,
};
/// Terminal-safe filter for page-derived text printed by the shell (#2309).
pub use megi_webview::core::terminal_text::sanitize_terminal_text;
pub use navigation::{MAX_HISTORY, NavigationOutcome, NavigationState};
pub use pages::{
    ShellSetting, ShellSettingsState, about_kv_row, about_page_html, about_page_html_with_locale,
    about_shell, about_shell_with_locale, is_about_page_url, is_settings_url, settings_page_html,
    settings_page_html_with_locale, settings_page_html_with_state,
};
pub use pdf::{
    PdfInfo, PdfTextRun, build_pdf, build_pdf_with_text, print_pdf, print_pdf_with_options,
    write_pdf, write_pdf_with_text,
};
pub use present::{present_region, viewport_slice};
pub use reader::{Article, is_reader_url, reader_page};
pub use refresh::{DEFAULT_REFRESH_MS, MIN_REFRESH_MS, RefreshPolicy, RefreshTimer};
pub use scale::{
    WindowMetrics, logical_to_physical, physical_to_logical, window_metrics, window_metrics_zoomed,
};
pub use scroll::{MAX_CONTENT_HEIGHT, ScrollState};
pub use session::{
    LoadedSession, MAX_HISTORY_PER_TAB, MAX_SESSION_TABS, SCHEMA_VERSION, SESSION_FILE_NAME,
    Session, SessionLock, SessionTab, default_session_path, load as load_session,
    resolve_session_path, save as save_session,
};
pub use tabs::{
    BLANK_TAB_TITLE, BLANK_TAB_URL, CloseOutcome, MAX_TABS, MAX_WORKSPACES, Tab, TabsState,
    Workspace,
};
pub use title::{
    CAPPED_MARKER, FALLBACK_NAME, MAX_SHORT_URL_CHARS, MAX_TITLE_CHARS, document_title, page_title,
    short_url, window_title,
};
pub use worker::{FrameStore, RenderFrame, RenderRequest, WorkerMessage, spawn_worker};
pub use zoom::{
    DEFAULT_ZOOM, MAX_ZOOM, MIN_ZOOM, ZOOM_LEVELS, is_valid_cli_zoom, sanitize_zoom, zoom_in,
    zoom_label, zoom_out, zoom_reset, zoomed_viewport,
};
