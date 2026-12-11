//! Public configuration types and resource caps for the render pipeline.
//!
//! Moved verbatim from `lib.rs`; re-exported at the crate root.

use std::sync::{Arc, Mutex};

use megi_display::RasterScale;
use megi_net::FetchOptions;

use crate::images::{
    DEFAULT_MAX_IMAGE_BYTES, DEFAULT_MAX_IMAGES, DEFAULT_MAX_TOTAL_DECODED_PIXELS,
    DEFAULT_MAX_TOTAL_IMAGE_BYTES,
};
use crate::inline_svg::DEFAULT_MAX_INLINE_SVGS;
use crate::{RenderError, RenderStorage, ScriptingLimits, backgrounds, webfonts};
// Intra-doc links moved out of scope when the pipeline was split into modules.
#[allow(unused_imports)]
use crate::{RenderOutput, render_url};

/// Largest accepted viewport dimension for a single render.
pub const MAX_VIEWPORT_DIMENSION: u32 = 8192;
/// Maximum viewport area in CSS pixels (16 Mi pixels ≈ 4096x4096, 64 MiB of RGBA).
///
/// The per-side cap alone allows 8192x8192, whose pixmap is 256 MiB before any image
/// budget applies — one render request could exhaust a modest host (#671). 16 Mi pixels is
/// still past any real display (a 5K screen is ~15 Mi device pixels at DPR 1) while keeping
/// the canvas allocation bounded.
pub const MAX_VIEWPORT_AREA: u64 = 16 * 1024 * 1024;
/// Default maximum document size (16 MiB, aligned with the `net` fetch cap).
pub const DEFAULT_MAX_DOCUMENT_BYTES: usize = 16 * 1024 * 1024;
/// Default maximum number of external stylesheets per page.
pub const DEFAULT_MAX_STYLESHEETS: usize = 32;
/// Default maximum size of one external stylesheet (8 MiB).
pub const DEFAULT_MAX_CSS_BYTES_PER_SHEET: usize = 8 * 1024 * 1024;
/// Default total author-CSS budget (8 MiB, inline + external + imports).
pub const DEFAULT_MAX_TOTAL_CSS_BYTES: usize = 8 * 1024 * 1024;
/// Default maximum `@import` nesting depth.
pub const DEFAULT_MAX_IMPORT_DEPTH: usize = 8;
/// Default maximum number of distinct background images loaded per page.
pub const DEFAULT_MAX_BACKGROUNDS: usize = backgrounds::DEFAULT_MAX_BACKGROUNDS;
/// Default maximum size of one background image (8 MiB).
pub const DEFAULT_MAX_BACKGROUND_BYTES: usize = backgrounds::DEFAULT_MAX_BACKGROUND_BYTES;
/// Default total background-image byte budget per page (16 MiB).
pub const DEFAULT_MAX_TOTAL_BACKGROUND_BYTES: usize =
    backgrounds::DEFAULT_MAX_TOTAL_BACKGROUND_BYTES;
/// Default maximum number of `@font-face` web fonts attempted per render (#531).
pub const DEFAULT_MAX_WEB_FONTS: usize = webfonts::MAX_WEB_FONTS;
/// Default maximum encoded bytes accepted for a single web font (#531).
pub const DEFAULT_MAX_WEB_FONT_BYTES: usize = webfonts::MAX_WEB_FONT_BYTES;
/// Default maximum encoded bytes accepted for all web fonts per render (#531).
pub const DEFAULT_MAX_TOTAL_WEB_FONT_BYTES: usize = webfonts::MAX_WEB_FONT_TOTAL_BYTES;

/// Output viewport in CSS pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    /// Width in CSS pixels (1..=8192).
    pub width: u32,
    /// Height in CSS pixels (1..=8192).
    pub height: u32,
}

impl Viewport {
    /// Creates a viewport, validating the render caps.
    pub fn new(width: u32, height: u32) -> Result<Self, RenderError> {
        if !(1..=MAX_VIEWPORT_DIMENSION).contains(&width)
            || !(1..=MAX_VIEWPORT_DIMENSION).contains(&height)
        {
            return Err(RenderError::InvalidViewport { width, height });
        }
        if u64::from(width) * u64::from(height) > MAX_VIEWPORT_AREA {
            return Err(RenderError::InvalidViewport { width, height });
        }
        Ok(Self { width, height })
    }
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 800,
            height: 600,
        }
    }
}

impl Viewport {
    /// Physical raster dimensions for an owned [`RasterScale`].
    ///
    /// The CSS viewport itself is never changed: this is only the size of the
    /// pixmap/display-list raster pass. The physical area is capped by the same
    /// [`MAX_VIEWPORT_AREA`] budget so a hostile scale cannot allocate a giant
    /// framebuffer (existing scale-1 renders keep their exact dimensions).
    pub fn raster_dimensions(&self, scale: RasterScale) -> Result<(u32, u32), RenderError> {
        let dimension = |css_px: u32| -> u32 {
            ((f64::from(css_px) * f64::from(scale.factor())).round() as u32).max(1)
        };
        let (width, height) = (dimension(self.width), dimension(self.height));
        if u64::from(width) * u64::from(height) > MAX_VIEWPORT_AREA {
            return Err(RenderError::InvalidViewport { width, height });
        }
        Ok((width, height))
    }
}

/// Whether the renderer executes the page's classic scripts.
///
/// The default is [`ScriptingMode::Enabled`] when the crate is compiled with its `js`
/// feature (the default features) and [`ScriptingMode::Disabled`] when built with
/// `--no-default-features`. Disabling scripting leaves the parsed DOM untouched (scripts
/// are ignored) and is exposed on the CLI as `--no-scripting`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptingMode {
    /// Execute classic `<script>` elements after parsing and re-render the mutated DOM.
    Enabled,
    /// Ignore scripts entirely (no fetch, no execution).
    Disabled,
}

impl Default for ScriptingMode {
    fn default() -> Self {
        if cfg!(feature = "js") {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}

/// A `location.assign/replace/reload` request made by a page script.
///
/// The renderer **does not navigate**: it records the requests in
/// [`RenderOutput::location_actions`] so the shell can decide to navigate or reload after the
/// render completes (the documented host channel for `location.*`). URLs are already
/// resolved against the document URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocationAction {
    /// `location.assign(url)` or an assignment to `location.href`.
    Assign(String),
    /// `location.replace(url)`.
    Replace(String),
    /// `location.reload()`.
    Reload,
}

/// A History API request made by a page script (queued in
/// [`RenderOutput::history_actions`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryAction {
    /// `history.pushState(state, title, url)` (state is JSON).
    Push { state: String, url: Option<String> },
    /// `history.replaceState(...)`.
    Replace { state: String, url: Option<String> },
    /// `history.back()`.
    Back,
    /// `history.forward()`.
    Forward,
    /// `history.go(delta)`.
    Go(i64),
}

/// A document response served by a service worker for an offline navigation.
///
/// Only the fields the document loader needs are carried across; the worker
/// realm itself stays inside the `megi-js` crate (M4#6).
#[derive(Clone, Debug)]
pub struct CachedDocument {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Execution profile controlling single-threaded reproducibility vs multi-core
/// stage parallelism (`M8`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExecutionProfile {
    /// Strict sequential execution across cascade, layout, paint, and raster
    /// (default for CI/goldens).
    #[default]
    Deterministic,
    /// Multi-threaded execution across independent subtrees and horizontal
    /// raster bands using `std::thread::scope`. Produces byte-identical output.
    Performance,
}

/// Configuration for [`render_url`].
#[derive(Clone, Debug)]
pub struct RenderOptions {
    /// Output viewport.
    pub viewport: Viewport,
    /// Vertical scroll offset in CSS pixels for band rasterization (default 0).
    ///
    /// The layout viewport is unchanged (the same width and height a full render would
    /// use); only the paint viewport starts at `scroll_y` and the raster canvas is
    /// translated by `-scroll_y`, so a band matches the corresponding full-page crop.
    pub scroll_y: f32,
    /// Height of the raster canvas in CSS pixels (defaults to the viewport height).
    ///
    /// Used together with [`Self::scroll_y`] to rasterize a band of a taller layout.
    pub raster_height: Option<u32>,
    /// Refuse all `http:`/`https:` document and stylesheet URLs (`--no-network`).
    pub no_network: bool,
    /// Preloaded main-document response for a cached offline reload.
    ///
    /// When present, the document navigation uses these bytes instead of the
    /// network. Subresources still follow `no_network` (M4#6 scope).
    pub offline_document: Option<CachedDocument>,
    /// Override the document base URL for relative resources (`--base URL`).
    ///
    /// Accepts an absolute URL or one resolved against the document URL.
    pub base_override: Option<String>,
    /// Maximum accepted main-document size.
    pub max_document_bytes: usize,
    /// Maximum number of external `<link rel="stylesheet">` sheets.
    pub max_stylesheets: usize,
    /// Maximum size of a single external stylesheet.
    pub max_css_bytes_per_sheet: usize,
    /// Maximum concatenated author CSS size (inline + external + imports).
    pub max_total_css_bytes: usize,
    /// Maximum `@import` nesting depth.
    pub max_import_depth: usize,
    /// Maximum number of `<img>` elements fetched and decoded.
    pub max_images: usize,
    /// Maximum number of inline `<svg>` elements replaced by synthetic `<img>` data URLs
    /// before layout.
    ///
    /// Independent of [`Self::max_images`]: the synthetic replacements are an internal
    /// detail, not page images, and counting them against the image budget silently starved
    /// real `<img>` elements on pages with many icons (#2250). Inline SVGs beyond this cap
    /// are left untouched with one warning and counted in
    /// [`RenderStats::inline_svgs_capped`](crate::RenderStats::inline_svgs_capped).
    pub max_inline_svgs: usize,
    /// Maximum downloaded size of a single image (bytes).
    pub max_image_bytes: usize,
    /// Maximum total downloaded image bytes for the page.
    pub max_total_image_bytes: usize,
    /// Decode images/backgrounds downscaled so neither side exceeds this many pixels
    /// (`--max-image-dim`).
    ///
    /// Additive performance option for large photos displayed much smaller than their
    /// intrinsic size: the `image` crate box-averages during/after decode (PNG while
    /// unfiltering; JPEG/GIF/WebP post-downsample, documented). The decoded dimensions
    /// reported to layout are the scaled ones, so use explicit CSS `width`/`height`
    /// (as the E2E fixture does) when relying on this option. `None` (default) decodes
    /// at full resolution.
    pub max_image_dim: Option<u32>,
    /// Maximum number of distinct `background-image`/`list-style-image` URLs loaded.
    pub max_backgrounds: usize,
    /// Maximum downloaded size of a single background image (bytes).
    pub max_background_bytes: usize,
    /// Maximum total downloaded background-image bytes for the page.
    pub max_total_background_bytes: usize,
    /// Maximum total decoded pixels across `<img>` and background bitmaps (#517).
    pub max_total_decoded_pixels: u64,
    /// Maximum number of `@font-face` web fonts attempted per render (#531).
    pub max_web_fonts: usize,
    /// Maximum encoded bytes accepted for a single web font (#531).
    pub max_web_font_bytes: usize,
    /// Maximum encoded bytes accepted for all web fonts per render (#531).
    pub max_total_web_font_bytes: usize,
    /// Opt-in Chrome-parity mode: load installed system faces into the per-render font
    /// database (bundled faces keep priority), so CSS generic families resolve like Chrome
    /// (`sans-serif` → Noto Sans on Linux, CSS Fonts 4 §3.1). Default `false`: bundled faces
    /// only, keeping deterministic goldens byte-identical. CLI: `--system-fonts`.
    pub system_fonts: bool,
    /// Time used to evaluate CSS animations/transitions, in milliseconds (`--time`).
    ///
    /// `0` (the initial state) is the default; a caller that wants a later animation frame
    /// sets it and re-renders. The pipeline is deterministic for a given value.
    pub time_ms: f64,
    /// Whether classic page scripts run and their DOM mutations are rendered.
    pub scripting: ScriptingMode,
    /// Script discovery/loading caps and execution budgets.
    pub scripting_limits: ScriptingLimits,
    /// HTML parser anti-DoS limits (depth/nodes/attributes/input size).
    pub parse_options: megi_html::ParseOptions,
    /// Networking options (timeouts, caps, TLS configuration, user agent).
    pub fetch_options: FetchOptions,
    /// Enable a **per-render cookie jar** (`--cookies`): the document's `Set-Cookie`
    /// headers are stored and sent to its subresources/redirects for this render only.
    /// Ignored when [`Self::cookie_jar`] is set.
    pub cookies: bool,
    /// Optional caller-owned cookie jar shared across renders (desktop shell session).
    /// Implies cookies are enabled; the jar also switches CORS to credentialed mode.
    pub cookie_jar: Option<Arc<Mutex<megi_net::CookieJar>>>,
    /// Optional explicit CORS `Origin` override for subresource fetches (`--origin`).
    ///
    /// When `None`, an `http(s)` document's own origin is used automatically; `file:`/
    /// `data:` documents send no `Origin`. Cross-origin subresource CORS failures are
    /// non-fatal warnings (the resource is skipped, the page still renders).
    pub origin: Option<String>,
    /// Opt-in streaming response path (R185): when enabled, the main `http(s)` document is
    /// fetched through [`megi_net::fetch_streaming`] (the body is delivered in chunks and
    /// accumulated), while subresources keep using the buffered path. Both paths produce
    /// byte-identical renders; future phases can stream large images/fonts here too.
    pub stream_responses: bool,
    /// Optional form POST body for the main document request (#1538): `(Content-Type, body)`.
    ///
    /// When set, the `http(s)` document is fetched with `megi_net::fetch_with_method("POST", …)` instead
    /// of `GET`. `None` (default) keeps the ordinary GET navigation unchanged.
    pub form_post: Option<(String, Vec<u8>)>,
    /// Accept HTTP/2 server pushes and preload images/stylesheets/scripts from the
    /// same-origin push cache of the document load (R177). Default `false`: the client
    /// advertises `SETTINGS_ENABLE_PUSH=0`. Pushes completing after the main response are
    /// cancelled; the cache is per render (see [`crate::RenderStats::pushed_used`]).
    pub accept_server_push: bool,
    /// Speculatively preload the document's subresources before parsing (default `false`).
    ///
    /// The HTML preload scanner (WHATWG HTML §13.2.7) reports `<script src>`,
    /// `<link rel="stylesheet">` and `<img src>` before the main document is parsed.
    /// Megi's implementation fetches them synchronously, so on a network page it blocks
    /// the parser for every subresource; disabling it lets the later stages use their
    /// own HTTP/2 batches and script/image overlap (tokio.rs: decode_parse 575 ms -> 3 ms,
    /// total 2.9 s -> 1.9 s, md5 unchanged). Kept as an opt-in for hosts that want the
    /// cache warmed despite the blocking behaviour. Speculative only: it never changes the
    /// DOM, the warnings or the rendered pixels.
    pub speculative_preload: bool,
    /// Optional shared Web Storage for `localStorage` across renders (R155).
    ///
    /// Pass the same `Arc<Mutex<RenderStorage>>` to two renders to emulate a browser
    /// profile: values written by one page are visible to the next. `sessionStorage` is
    /// always a fresh per-render area. `None` (default) keeps storage in memory for this
    /// render only.
    pub storage: Option<Arc<Mutex<RenderStorage>>>,
    /// Shared normalized-script-source cache across renders of one WebView.
    ///
    /// Boa compiled scripts are realm-bound, so each render still parses its own AST.
    /// Passing the same handle to successive renders avoids re-normalizing the bytes;
    /// clear it at a navigation boundary. `None` (default) keeps it per render.
    #[cfg(feature = "js")]
    pub script_source_cache: Option<Arc<megi_js::ScriptSourceCache>>,
    /// Events the host wants dispatched on `window` after `load` (R155), e.g.
    /// `"hashchange"` or `"popstate"`. Listeners can mutate the DOM and run timers; the
    /// final styles/layout/paint pass includes their effects. Empty by default.
    pub host_events: Vec<String>,
    /// Structured DOM/UI events (keyboard, input, focus, change, submit) forwarded from the
    /// host shell into the page's live JS realm after `load` (#1504).
    pub host_dom_events: Vec<HostDomEvent>,
    /// Origin-scoped permission grants `(name, "granted" | "denied" | "prompt")` forwarded
    /// into `navigator.permissions` and `Notification` (M11#2).
    pub permission_grants: Vec<(String, String)>,
    /// Enable deterministic cooperative Web Workers (R194). Default `true`; worker
    /// scripts are loaded from `file://` URLs only (the renderer owns all I/O).
    pub enable_workers: bool,
    /// Encode the deterministic PNG at the end of the pipeline (default `true`).
    ///
    /// Set to `false` when the caller will modify [`RenderOutput::pixmap`] before writing an
    /// image (the shell's `--chrome`/`--find` overlays do this): the pipeline then leaves
    /// [`RenderOutput::png`] empty and the caller encodes **once** after the overlay with
    /// [`RenderOutput::ensure_png`]. The pixmap, DOM, layout, stats and warnings are
    /// identical either way; only the eager PNG bytes are skipped (R201).
    pub encode_png: bool,
    /// Device pixel ratio used for responsive image selection (`srcset` / `<picture>`), default `1.0`.
    pub device_pixel_ratio: f32,
    /// Raster scale: physical device pixels per CSS pixel, default `1.0`.
    ///
    /// **Independent of layout**: the CSS viewport (and therefore media queries,
    /// `srcset`, `devicePixelRatio` and hit regions) stays in CSS pixels. Only the
    /// final display list geometry and the raster/pixmap dimensions are scaled.
    /// The browser window sets this from the winit `scale_factor`; headless renders
    /// and all existing callers keep `1.0`, which is byte-identical to the old path.
    pub raster_scale: f32,
    /// Optional previous-frame computed style snapshot used as the baseline for CSS
    /// transitions at [`Self::time_ms`]. When `None` (default), script-driven style
    /// changes within a single render still transition from pre-script styles.
    pub transition_from_styles:
        Option<Arc<std::collections::HashMap<megi_core::NodeId, megi_css::ComputedStyle>>>,
    /// Execution profile (`Deterministic` default vs opt-in `Performance` parallelism).
    pub execution_profile: ExecutionProfile,
    /// Optional explicit worker thread cap when `execution_profile == ExecutionProfile::Performance`.
    pub parallel_threads: Option<usize>,
    /// Decode `<img>` elements that the reader cannot reach, not just the visible ones.
    ///
    /// The default (`false`) is what a browser does with lazy images: only a reference whose
    /// laid-out box reaches the viewport grown by
    /// [`IMAGE_BAND_SCREENS`](crate::images::IMAGE_BAND_SCREENS) screens is fetched and
    /// decoded, and the rest stay as the documented gray placeholder
    /// (`megi_paint::IMAGE_PLACEHOLDER`), because paint culls them anyway (CSS 2.2 §9.9).
    /// A single-window raster — the shell's `--screenshot`, every headless render — is
    /// therefore complete as rendered, and long pages stop paying for images below the fold
    /// (WHATWG HTML §4.8.4.3.6, "distance from the viewport").
    ///
    /// Set it to `true` when the caller rasterizes a document that is not one scrolled
    /// window and every reference must be decoded: the shell's single-page PDF print
    /// (`crates/browser/src/pdf.rs`), or a host that pages through the document afterwards.
    /// A full-page render (`WebViewOptions::full_page`) already passes a document-tall
    /// viewport, so the band covers every image there either way.
    pub load_offscreen_images: bool,
}

impl ExecutionProfile {
    /// Effective parallel worker count resolved from this profile and `parallel_threads`.
    pub(crate) fn resolved_threads(self, parallel_threads: Option<usize>) -> usize {
        match self {
            Self::Deterministic => 1,
            Self::Performance => parallel_threads
                .unwrap_or_else(megi_css::default_parallel_threads)
                .clamp(1, megi_css::DEFAULT_MAX_PARALLEL_WORKERS),
        }
    }
}

pub use crate::host_events::{HostDomEvent, HostEventTarget, HostUiEventKind};

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            viewport: Viewport::default(),
            scroll_y: 0.0,
            raster_height: None,
            no_network: false,
            offline_document: None,
            base_override: None,
            max_document_bytes: DEFAULT_MAX_DOCUMENT_BYTES,
            max_stylesheets: DEFAULT_MAX_STYLESHEETS,
            max_css_bytes_per_sheet: DEFAULT_MAX_CSS_BYTES_PER_SHEET,
            max_total_css_bytes: DEFAULT_MAX_TOTAL_CSS_BYTES,
            max_import_depth: DEFAULT_MAX_IMPORT_DEPTH,
            max_images: DEFAULT_MAX_IMAGES,
            max_inline_svgs: DEFAULT_MAX_INLINE_SVGS,
            max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
            max_total_image_bytes: DEFAULT_MAX_TOTAL_IMAGE_BYTES,
            max_image_dim: None,
            max_backgrounds: DEFAULT_MAX_BACKGROUNDS,
            max_background_bytes: DEFAULT_MAX_BACKGROUND_BYTES,
            max_total_background_bytes: DEFAULT_MAX_TOTAL_BACKGROUND_BYTES,
            max_total_decoded_pixels: DEFAULT_MAX_TOTAL_DECODED_PIXELS,
            max_web_fonts: DEFAULT_MAX_WEB_FONTS,
            max_web_font_bytes: DEFAULT_MAX_WEB_FONT_BYTES,
            max_total_web_font_bytes: DEFAULT_MAX_TOTAL_WEB_FONT_BYTES,
            system_fonts: false,
            time_ms: 0.0,
            scripting: ScriptingMode::default(),
            scripting_limits: ScriptingLimits::default(),
            enable_workers: true,
            encode_png: true,
            parse_options: megi_html::ParseOptions::DEFAULT,
            fetch_options: FetchOptions::default(),
            cookies: false,
            cookie_jar: None,
            origin: None,
            stream_responses: false,
            form_post: None,
            accept_server_push: false,
            speculative_preload: false,
            storage: None,
            #[cfg(feature = "js")]
            script_source_cache: None,
            host_events: Vec::new(),
            device_pixel_ratio: 1.0,
            raster_scale: 1.0,
            transition_from_styles: None,
            execution_profile: ExecutionProfile::Deterministic,
            parallel_threads: None,
            host_dom_events: Vec::new(),
            permission_grants: Vec::new(),
            load_offscreen_images: false,
        }
    }
}

/// A desktop notification queued by `new Notification(...)` during script execution (M11#2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderNotification {
    pub title: String,
    pub body: String,
    pub tag: Option<String>,
}

impl RenderOptions {
    /// Whether the HTML "scripting is enabled" flag (WHATWG HTML §13.3) is on.
    ///
    /// Two conditions: the crate must be compiled with the `js` feature (without it no
    /// script can run) and the caller must not have disabled scripting. The flag drives
    /// the `<noscript>` raw-text parsing rule (§13.2.6.4.7) and its UA `display:none`,
    /// so a page whose `<noscript>` carries a `<style>` (Google) is not collapsed.
    pub fn scripting_enabled(&self) -> bool {
        cfg!(feature = "js") && self.scripting == ScriptingMode::Enabled
    }
}

#[cfg(test)]
mod doc_limit_tests {
    use super::DEFAULT_MAX_CSS_BYTES_PER_SHEET;

    #[test]
    fn docs_match_default_max_css_bytes_per_sheet() {
        let mib = DEFAULT_MAX_CSS_BYTES_PER_SHEET / (1024 * 1024);
        let options_src = include_str!("options.rs");
        let expected = format!("/// Default maximum size of one external stylesheet ({mib} MiB).");
        assert!(
            options_src.contains(&expected),
            "options.rs doc comment must match DEFAULT_MAX_CSS_BYTES_PER_SHEET ({mib} MiB)"
        );
    }
}
