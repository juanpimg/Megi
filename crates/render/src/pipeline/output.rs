use std::collections::HashMap;
use std::time::Duration;

use megi_core::{Document, NodeId};
use megi_css::ComputedStyle;
use megi_net::{NetworkEvent, Url};

use crate::{ConsoleMessage, HistoryAction, LocationAction};

#[allow(unused_imports)]
use crate::{RenderOptions, render_url_cached};

#[derive(Clone, Copy, Debug, Default)]
pub struct RenderTimings {
    /// Main-document fetch (network, file or data URL).
    pub fetch: Duration,
    /// Charset detection/decoding + HTML parsing.
    pub decode_parse: Duration,

    pub styles: Duration,

    pub styles_pre_script: Duration,
    /// Wall time the pre-script pass spent inside the resource loader acquiring stylesheets
    /// (network, TLS, pooled reuse). `styles_pre_script + styles_fetch` is the wall time of
    /// the whole pre-script window.
    pub styles_fetch: Duration,

    pub fonts: Duration,

    pub layout: Duration,

    pub images: Duration,

    pub backgrounds: Duration,

    pub scripting: Duration,

    pub event_loop: Duration,

    pub paint: Duration,
    /// Rasterization (and PNG encoding happens after this measurement).
    pub raster: Duration,

    pub total: Duration,
}

#[derive(Clone, Debug)]
pub struct RenderStats {
    pub network: Vec<NetworkEvent>,

    pub document_bytes: usize,
    /// Encoding actually used (`utf-8` or `windows-1252`).
    pub charset: String,
    /// HTTP status of the document, when loaded over `http(s)`.
    pub status: Option<u16>,

    pub external_stylesheets: usize,

    pub inline_stylesheets: usize,
    /// Total author CSS bytes (inline + external + imported).
    pub css_bytes: usize,

    pub imports_loaded: usize,

    pub imports_skipped: usize,

    pub max_import_depth: usize,

    pub media_skipped: usize,

    pub images_loaded: usize,

    pub images_failed: usize,
    /// Real page `<img>` references discarded solely by the `max_images` cap (#2250).
    ///
    /// Synthetic `<img>` nodes produced by the inline-SVG replacement pass are **not**
    /// page images: they have their own budget (`RenderOptions::max_inline_svgs`) and are
    /// never counted here.
    pub images_capped: usize,
    /// Image references left undecoded because their box is outside the viewport band
    /// ([`IMAGE_BAND_SCREENS`](crate::images::IMAGE_BAND_SCREENS) screens around the
    /// viewport), real `<img>` elements and synthetic inline-SVG replacements alike.
    /// Lazy, like a browser: not a failure and not a cap, and
    /// [`crate::RenderOptions::load_offscreen_images`] turns the band off.
    pub images_deferred: usize,

    pub image_bytes: usize,

    pub background_images_loaded: usize,
    /// Distinct background URLs that failed (missing, blocked, too large, non-PNG, ...).
    pub background_images_failed: usize,

    pub background_bytes: usize,
    /// SVG images (from `<img>` or CSS backgrounds) rasterized through the `svg` crate.
    pub svgs_rendered: usize,

    pub inline_svgs: usize,
    /// Inline `<svg>` elements left untouched because a defensive limit fired (#2250):
    /// the inline-SVG budget (`RenderOptions::max_inline_svgs`), the per-SVG byte cap, the
    /// document byte cap, or the depth/node caps. Independent of [`Self::images_capped`].
    pub inline_svgs_capped: usize,

    pub fonts_loaded: usize,

    pub fonts_failed: usize,

    pub font_bytes: usize,

    pub scripts_executed: usize,

    pub scripts_failed: usize,

    pub script_bytes: usize,

    pub console: Vec<ConsoleMessage>,

    pub console_errors: usize,

    pub script_tasks: usize,

    pub script_loop_iterations: usize,

    pub script_virtual_time_ms: u64,

    pub script_events: usize,

    pub script_timers_pending: usize,

    pub location_actions: usize,

    pub script_limited: bool,
    /// History API requests captured during scripting (see
    /// [`RenderOutput::history_actions`]).
    pub history_actions: usize,
    /// HTTP/2 server-pushed resources actually consumed by the render (images,
    /// stylesheets, scripts) from the per-load preload cache (R177).
    pub pushed_used: usize,

    pub pushed_discarded: usize,

    pub display_items: usize,
    /// Additive hit-testing regions recorded while painting (same display list: the PNG is
    /// unchanged; regions feed link hit-testing in the shell).
    pub hit_regions: usize,

    pub cookies_stored: usize,
    /// `Content-Encoding` of the main document response after transparent decoding
    /// (`Some("gzip")`/`Some("deflate")` prove the body was compressed on the wire).
    pub content_encoding: Option<String>,

    pub referrer_policy: Option<String>,
    /// HTML parser anti-DoS limits that fired (should be empty for normal pages).
    pub limit_violations: megi_html::LimitViolations,

    pub cache_layout_hit: bool,

    pub timings: RenderTimings,

    pub warnings: Vec<String>,
}

pub struct RenderOutput {
    /// Deterministic PNG bytes, or **empty** when [`RenderOptions::encode_png`] was `false`.
    ///
    /// Call [`RenderOutput::ensure_png`] (or [`RenderOutput::png_bytes`]) after mutating the
    /// pixmap to encode lazily exactly once.
    pub png: Vec<u8>,

    pub pixmap: megi_raster::Pixmap,
    /// Parsed DOM document.
    pub document: Document,

    pub styles: HashMap<NodeId, ComputedStyle>,

    pub layout: megi_layout::LayoutBox,

    pub display_list: megi_display::DisplayList,
    /// Additive hit-testing regions (paint order) produced by the same paint pass as
    /// [`Self::display_list`]; the PNG is byte-identical with or without them.
    pub hit_regions: Vec<megi_display::HitRegion>,
    /// Final document URL (after HTTP redirects).
    pub document_url: Url,

    pub location_actions: Vec<LocationAction>,
    /// History API requests made by page scripts, in execution order (see
    /// [`HistoryAction`]; the in-page `history.length`/`history.state` already reflect
    /// push/replace).
    pub history_actions: Vec<HistoryAction>,

    pub notifications: Vec<crate::RenderNotification>,
    /// True if page scripts invoked `window.print()` (WHATWG HTML §8.9.2, M11#3).
    pub print_requested: bool,

    pub stats: RenderStats,
}

impl RenderOutput {
    /// Encodes the PNG lazily when [`RenderOptions::encode_png`] skipped it (idempotent).
    ///
    /// This is the single re-encode entry point for callers that painted overlays on
    /// [`Self::pixmap`] (the shell chrome/find highlights): call it once at the end.
    pub fn ensure_png(&mut self) {
        if self.png.is_empty() {
            self.png = self.pixmap.to_png();
        }
    }

    /// Returns the PNG bytes, encoding them lazily if the eager pass was skipped.
    pub fn png_bytes(&mut self) -> &[u8] {
        self.ensure_png();
        &self.png
    }

    /// Convenience accessor for the PNG dimensions.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.pixmap.width, self.pixmap.height)
    }
}

impl std::fmt::Debug for RenderOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderOutput")
            .field("width", &self.pixmap.width)
            .field("height", &self.pixmap.height)
            .field("png_bytes", &self.png.len())
            .field("document_url", &self.document_url.as_str())
            .field("display_items", &self.display_list.items.len())
            .field("hit_regions", &self.hit_regions.len())
            .field("stats", &self.stats)
            .finish()
    }
}
