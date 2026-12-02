use std::sync::{Arc, Mutex};

use megi_display::RasterScale;
use megi_net::FetchOptions;

use crate::images::{
    DEFAULT_MAX_IMAGE_BYTES, DEFAULT_MAX_IMAGES, DEFAULT_MAX_TOTAL_DECODED_PIXELS,
    DEFAULT_MAX_TOTAL_IMAGE_BYTES,
};
use crate::inline_svg::DEFAULT_MAX_INLINE_SVGS;
use crate::{RenderError, RenderStorage, ScriptingLimits, backgrounds, webfonts};

#[allow(unused_imports)]
use crate::{RenderOutput, render_url};

pub const MAX_VIEWPORT_DIMENSION: u32 = 8192;
/// Maximum viewport area in CSS pixels (16 Mi pixels ≈ 4096x4096, 64 MiB of RGBA).
///
/// The per-side cap alone allows 8192x8192, whose pixmap is 256 MiB before any image
/// budget applies — one render request could exhaust a modest host (#671). 16 Mi pixels is
/// still past any real display (a 5K screen is ~15 Mi device pixels at DPR 1) while keeping
/// the canvas allocation bounded.
pub const MAX_VIEWPORT_AREA: u64 = 16 * 1024 * 1024;

pub const DEFAULT_MAX_DOCUMENT_BYTES: usize = 16 * 1024 * 1024;

pub const DEFAULT_MAX_STYLESHEETS: usize = 32;

pub const DEFAULT_MAX_CSS_BYTES_PER_SHEET: usize = 8 * 1024 * 1024;
/// Default total author-CSS budget (8 MiB, inline + external + imports).
pub const DEFAULT_MAX_TOTAL_CSS_BYTES: usize = 8 * 1024 * 1024;

pub const DEFAULT_MAX_IMPORT_DEPTH: usize = 8;

pub const DEFAULT_MAX_BACKGROUNDS: usize = backgrounds::DEFAULT_MAX_BACKGROUNDS;

pub const DEFAULT_MAX_BACKGROUND_BYTES: usize = backgrounds::DEFAULT_MAX_BACKGROUND_BYTES;

pub const DEFAULT_MAX_TOTAL_BACKGROUND_BYTES: usize =
    backgrounds::DEFAULT_MAX_TOTAL_BACKGROUND_BYTES;

pub const DEFAULT_MAX_WEB_FONTS: usize = webfonts::MAX_WEB_FONTS;

pub const DEFAULT_MAX_WEB_FONT_BYTES: usize = webfonts::MAX_WEB_FONT_BYTES;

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
    Assign(String),

    Replace(String),

    Reload,
}

/// A History API request made by a page script (queued in
/// [`RenderOutput::history_actions`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryAction {
    /// `history.pushState(state, title, url)` (state is JSON).
    Push {
        state: String,
        url: Option<String>,
    },

    Replace {
        state: String,
        url: Option<String>,
    },

    Back,

    Forward,

    Go(i64),
}

#[derive(Clone, Debug)]
pub struct CachedDocument {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExecutionProfile {
    #[default]
    Deterministic,

    Performance,
}

#[derive(Clone, Debug)]
pub struct RenderOptions {
    pub viewport: Viewport,

    pub no_network: bool,

    pub offline_document: Option<CachedDocument>,
    /// Override the document base URL for relative resources (`--base URL`).
    ///
    /// Accepts an absolute URL or one resolved against the document URL.
    pub base_override: Option<String>,

    pub max_document_bytes: usize,

    pub max_stylesheets: usize,

    pub max_css_bytes_per_sheet: usize,
    /// Maximum concatenated author CSS size (inline + external + imports).
    pub max_total_css_bytes: usize,

    pub max_import_depth: usize,

    pub max_images: usize,

    pub max_inline_svgs: usize,

    pub max_image_bytes: usize,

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

    pub max_backgrounds: usize,

    pub max_background_bytes: usize,

    pub max_total_background_bytes: usize,

    pub max_total_decoded_pixels: u64,

    pub max_web_fonts: usize,

    pub max_web_font_bytes: usize,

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

    pub scripting_limits: ScriptingLimits,
    /// HTML parser anti-DoS limits (depth/nodes/attributes/input size).
    pub parse_options: megi_html::ParseOptions,
    /// Networking options (timeouts, caps, TLS configuration, user agent).
    pub fetch_options: FetchOptions,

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

    pub stream_responses: bool,

    pub form_post: Option<(String, Vec<u8>)>,
    /// Accept HTTP/2 server pushes and preload images/stylesheets/scripts from the
    /// same-origin push cache of the document load (R177). Default `false`: the client
    /// advertises `SETTINGS_ENABLE_PUSH=0`. Pushes completing after the main response are
    /// cancelled; the cache is per render (see [`crate::RenderStats::pushed_used`]).
    pub accept_server_push: bool,
    /// Optional shared Web Storage for `localStorage` across renders (R155).
    ///
    /// Pass the same `Arc<Mutex<RenderStorage>>` to two renders to emulate a browser
    /// profile: values written by one page are visible to the next. `sessionStorage` is
    /// always a fresh per-render area. `None` (default) keeps storage in memory for this
    /// render only.
    pub storage: Option<Arc<Mutex<RenderStorage>>>,
    /// Events the host wants dispatched on `window` after `load` (R155), e.g.
    /// `"hashchange"` or `"popstate"`. Listeners can mutate the DOM and run timers; the
    /// final styles/layout/paint pass includes their effects. Empty by default.
    pub host_events: Vec<String>,
    /// Structured DOM/UI events (keyboard, input, focus, change, submit) forwarded from the
    /// host shell into the page's live JS realm after `load` (#1504).
    pub host_dom_events: Vec<HostDomEvent>,

    pub permission_grants: Vec<(String, String)>,

    pub enable_workers: bool,
    /// Encode the deterministic PNG at the end of the pipeline (default `true`).
    ///
    /// Set to `false` when the caller will modify [`RenderOutput::pixmap`] before writing an
    /// image (the shell's `--chrome`/`--find` overlays do this): the pipeline then leaves
    /// [`RenderOutput::png`] empty and the caller encodes **once** after the overlay with
    /// [`RenderOutput::ensure_png`]. The pixmap, DOM, layout, stats and warnings are
    /// identical either way; only the eager PNG bytes are skipped (R201).
    pub encode_png: bool,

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

    pub execution_profile: ExecutionProfile,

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
            storage: None,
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
