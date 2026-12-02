use super::*;

pub const DEFAULT_WIDTH: u32 = 800;
/// Default window/screenshot height in CSS pixels.
pub const DEFAULT_HEIGHT: u32 = 600;

pub const DEFAULT_TITLE: &str = "Megi";

pub const MAX_DIMENSION: u32 = megi_webview::render::MAX_VIEWPORT_DIMENSION;

pub const USAGE: &str = "\
usage: megi-native <url|file> [options]

  <url|file>          absolute http(s)/file/data URL, or a local HTML file path

options:
  --width W           screenshot/page width in CSS pixels (default 800, max 8192)
  --height H          screenshot/page height in CSS pixels (default 600, max 8192)
  --window            retired: interactive mode moved to `megi-rune` (returns an error)
  --rail              headless chrome screenshot: vertical tab rail layout
  --compact           headless chrome screenshot: compact chrome band
  --remote-debugging-port PORT
                      start the DevTools HTTP/WebSocket endpoint on 127.0.0.1:PORT
                      (JSON-RPC Runtime.evaluate; requires the `full` feature)
  --screenshot PATH   headless mode: render once and write a PNG (no window/display)
  --print-to-pdf PATH headless mode: render once and write PDF 1.4 with the page
                      as an image plus a selectable text layer (no window/display)
  --title T           initial window title (default \"Megi\"; replaced by page title)
  --cookies           enable the session cookie jar (Set-Cookie shared between the
                      document, subresources, redirects and navigations)
  --origin URL        CORS Origin override for subresource fetches (default: the
                      document origin; cross-origin CORS failures are non-fatal)
  --zoom FACTOR       page zoom, 0.5–3.0 (default 1.0); the CSS viewport is
                      physical/(device_scale*zoom) and the title shows the percentage
  --refresh-ms [MS]   auto-refresh pages whose scripts leave timers pending
  --time MS           evaluate CSS animations at MS milliseconds (default 0)
                      (setInterval); MS defaults to 250, 0/disabling flag = off
  --find QUERY        highlight case-insensitive matches of QUERY in the
                      rendered page (headless screenshots; window: Ctrl+F); the
                      PNG is encoded once after the overlay
  --chrome            include the shell chrome (tab strip + address bar) in the
                      headless --screenshot output (window always shows chrome);
                      the page PNG is skipped and encoded once after the overlay
  --chrome-menu       with --chrome, also draw a deterministic open context menu (tests)
  --reader            render the deterministic reader-mode extraction of the page
                      (headless; window: Ctrl+Shift+R)
  --no-session        do not load/save the persistent session
  --session-file PATH session JSON path (default: $XDG_DATA_HOME/megi/session.json)
  --download-dir PATH directory for Ctrl+S PNG / Ctrl+Shift+S HTML downloads
  --save-png PATH     headless: also write the rendered PNG to PATH
  --save-html PATH    headless: also write the serialized DOM (doctype) to PATH
  --tabs URL          open URL as an extra tab (repeatable, max 32); the positional
                      URL is the first tab
  --active-tab N      headless: render tab N (0-based, default 0) instead of the first
  -h, --help          print this help

window keys:
  left click on a link       navigate (history push)
  left click on the tab strip  activate tab; click x to close; click + for a new tab
  left click on a form control: focus; type to edit text (Backspace deletes); a select
                             opens its option dropdown (click/Enter chooses)
  Tab                        next form control; Enter never submits; Esc blurs
  Ctrl+F                     find in page: type to search, Enter next, Shift+Enter
                             previous, Esc closes; matches are highlighted in yellow
  Ctrl+T / Ctrl+W            new tab / close tab (last tab resets to New Tab)
  Ctrl+B                     toggle the tab rail;  Ctrl+Shift+B  toggle the compact band
  Ctrl+Tab / Ctrl+Shift+Tab  next / previous tab;  Alt+1..9   activate tab by index
  Enter                      ignored (no backend: forms never submit); Esc blurs
  Alt+Left / Backspace / b   back;  Alt+Right / n   forward
  Ctrl+= / Ctrl++ / = / +    zoom in;  Ctrl+- / -   zoom out;  Ctrl+0 / 0   reset zoom
  Ctrl+L                     edit the address bar: Enter navigates (Url::join), Esc cancels
  r / g / F5                 reload;  Alt+Home   go to the first (home) history entry
  Ctrl+D                     print the final URL and the page title
  q / Esc                    quit
  wheel / arrows / PageUp / PageDown / Home / End   scroll
  (left click only; right/middle click ignored)";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchMode {
    Window,
    /// Headless: render once and write the PNG at this path.
    Screenshot(PathBuf),

    PrintPdf(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CliArgs {
    /// Normalized absolute URL (local paths become `file://` URLs).
    pub input: String,

    pub title: String,

    pub width: u32,

    pub height: u32,

    pub mode: LaunchMode,

    pub print_to_pdf: Option<PathBuf>,

    pub cookies: bool,
    /// Explicit CORS `Origin` override for subresource fetches (`--origin`).
    pub origin: Option<String>,

    pub zoom: f64,

    pub find: Option<String>,
    /// Initial tabs (first = positional URL, then each `--tabs` in order).
    pub tabs: Vec<String>,

    pub active_tab: usize,

    pub chrome: bool,

    pub chrome_menu: bool,

    pub chrome_compact: bool,

    pub rail: bool,

    pub compact: bool,

    pub reduced_motion: bool,

    pub reader: bool,

    pub no_session: bool,

    pub session_file: Option<PathBuf>,

    pub download_dir: Option<PathBuf>,
    /// Headless: also write the rendered PNG to this path (`--save-png`).
    pub save_png: Option<PathBuf>,
    /// Headless: also write the serialized DOM to this path (`--save-html`).
    pub save_html: Option<PathBuf>,

    pub refresh_ms: Option<u64>,
    /// CSS animation time in milliseconds (`--time`; default 0).
    pub time_ms: f64,

    pub ipc_render: bool,

    pub remote_debugging_port: Option<u16>,

    pub webdriver_bidi_port: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawArgs {
    /// Positional input (URL or path), if provided.
    pub input: Option<String>,

    pub width: Option<u32>,

    pub height: Option<u32>,

    pub screenshot: Option<PathBuf>,

    pub print_to_pdf: Option<PathBuf>,

    pub title: Option<String>,

    pub cookies: bool,

    pub origin: Option<String>,

    pub zoom: Option<f64>,

    pub find: Option<String>,

    pub tabs: Vec<String>,

    pub active_tab: Option<usize>,

    pub chrome: bool,

    pub chrome_menu: bool,

    pub chrome_compact: bool,

    pub rail: bool,

    pub compact: bool,

    pub reduced_motion: bool,

    pub reader: bool,

    pub no_session: bool,

    pub session_file: Option<PathBuf>,

    pub download_dir: Option<PathBuf>,

    pub save_png: Option<PathBuf>,

    pub save_html: Option<PathBuf>,

    pub refresh_ms: Option<u64>,

    pub time_ms: Option<f64>,

    pub ipc_render: bool,

    pub remote_debugging_port: Option<u16>,

    pub webdriver_bidi_port: Option<u16>,

    pub window: bool,

    pub help: bool,
}
