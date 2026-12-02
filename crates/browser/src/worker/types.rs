use super::*;

pub const RENDER_DEBOUNCE: Duration = Duration::from_millis(120);

#[derive(Clone, Debug, PartialEq)]
pub struct RenderRequest {
    pub generation: u64,
    /// Normalized document URL.
    pub input: String,
    /// CSS viewport width (`physical / scale`, clamped to the render cap).
    pub css_width: u32,
    /// CSS viewport height (`physical / scale`, clamped to the render cap).
    pub css_height: u32,
    /// Physical device pixels per CSS pixel for the raster pass (default `1.0`).
    ///
    /// The CSS viewport above is unchanged; this only scales the display list and
    /// the resulting frame. The window sets it from the winit `scale_factor`.
    pub raster_scale: f32,
    /// When set, relative resources resolve against this URL (used when `input` is a
    /// patched-DOM `data:` snapshot rendered for form editing).
    pub base_override: Option<String>,
    /// Whether page scripts run for this request (disabled for patched-DOM snapshots).
    pub scripting: bool,

    pub find_query: Option<String>,

    pub host_events: Vec<String>,
    /// Structured UI/DOM events (keyboard/input/focus/change/submit) forwarded from the
    /// shell into the page's live JS realm (#1504).
    pub host_dom_events: Vec<megi_webview::render::HostDomEvent>,

    pub form_post: Option<(String, Vec<u8>)>,
}

/// #1503/#2392: a same-document (fragment) history step can be handled by patching the
/// cached DOM and dispatching `hashchange`/`popstate` in **either** renderer backend.
/// The in-process worker pool and the `--ipc-render` process pool both support it.
#[cfg(test)]
pub(crate) fn can_patch_same_document(
    worker_pool: bool,
    process_render: bool,
    has_document: bool,
    same_document: bool,
    fragment_changed: bool,
) -> bool {
    has_document && same_document && fragment_changed && (worker_pool || process_render)
}

impl RenderRequest {
    /// Sets the raster scale (the browser window derives it from winit's
    /// `scale_factor`). CSS viewport geometry and hit regions stay untouched.
    pub fn with_raster_scale(mut self, raster_scale: f32) -> Self {
        self.raster_scale = raster_scale;
        self
    }
}

/// A finished page frame in physical-device-pixel resolution (`0RGB`, row-major).
///
/// `width`/`height` are raster dimensions (`css_width/height * raster_scale`);
/// `content_height`, link/form/find rectangles and hit regions remain in CSS px.
#[derive(Clone, Debug)]
pub struct RenderFrame {
    pub generation: u64,
    /// Frame width in physical pixels (CSS viewport width × raster scale).
    pub width: u32,

    pub height: u32,

    pub pixels: Vec<u32>,
    /// PNG bytes produced by the render pipeline (same bytes as `--screenshot`). Kept in the
    /// frame so downloads (`Ctrl+S`, `--save-png`) write them directly without re-encoding;
    /// memory trade-off: one extra compressed copy per frame (documented).
    pub png_bytes: Vec<u8>,
    /// Scrollable page height in CSS pixels (clamped to the render cap).
    ///
    /// Never scaled: pointer, scroll and hit-region math stay in CSS coordinates.
    pub content_height: u32,

    pub capped: bool,
    /// Clickable `<a href>` regions in page CSS coordinates, extracted from the same
    /// render pass as the pixels (so the hit map always matches the frame).
    pub links: Vec<LinkRegion>,
    /// Rendered `<img>` regions (page CSS coordinates) for the context menu's image actions.
    pub images: Vec<crate::images::ImageRegion>,

    pub title: Option<String>,
    /// Final document URL after HTTP redirects (the history entry is replaced with it).
    pub document_url: String,

    pub scripts_executed: usize,

    pub script_timers_pending: usize,
    /// Non-fatal render warnings (CORS denials, missing resources, ...).
    pub warnings: usize,

    pub script_errors: usize,
    /// Rendered form controls (page CSS coordinates) for the shell editor.
    pub forms: Vec<crate::forms::FormControl>,
    /// DOM snapshot of this frame (patched and re-rendered by the form editor).
    pub document: Arc<megi_webview::core::Document>,

    pub find_matches: Vec<crate::find::FindMatch>,
    /// Highlight rectangles (page CSS coordinates) for those hits, from the layout tree.
    pub find_rects: Vec<crate::links::CssRect>,

    pub location_actions: Vec<megi_webview::render::LocationAction>,
    /// History API navigation requests made by page scripts (#1828).
    pub history_actions: Vec<megi_webview::render::HistoryAction>,
}

/// Message sent from the worker back to the event loop.
///
/// `Frame` is intentionally much larger than `Failed`: it carries the page pixels, the DOM
/// snapshot, form/link/find maps and the render-produced PNG bytes, so downloads can write
/// them without re-encoding. Only one message per request is in flight (channel of two
/// variants), so boxing would add indirection without a real benefit.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum WorkerMessage {
    Frame(RenderFrame),

    Failed { generation: u64, message: String },
}

impl WorkerMessage {
    pub const fn generation(&self) -> u64 {
        match self {
            Self::Frame(frame) => frame.generation,
            Self::Failed { generation, .. } => *generation,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FrameStore {
    pub(crate) generation: u64,
    pub(crate) pending: bool,
    pub(crate) frame: Option<RenderFrame>,
    pub(crate) error: Option<String>,
}
