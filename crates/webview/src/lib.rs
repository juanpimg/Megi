//! # Megi WebView (`megi-webview`)
//!
//! Platform-agnostic, embeddable engine API. It renders pages into an owned
//! RGBA frame and exposes hit-testing and navigation state, but knows nothing
//! about windows, event loops, chrome or a graphics backend.
//!
//! ```no_run
//! use megi_webview::{WebView, WebViewOptions};
//! let mut view = WebView::new(WebViewOptions::new(800, 600)?).unwrap();
//! let frame = view.load("data:text/html,<h1>Hello</h1>").unwrap();
//! assert_eq!(frame.png[1..4], *b"PNG");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![forbid(unsafe_code)]

pub mod download;
pub mod favicon;
pub mod find;
mod interact;
mod interact_api;
mod interact_form;
pub mod mobile;
pub mod video_layer;

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};

use megi_core::Document;
use megi_display::{HitLink, HitRegion};
use megi_net::CookieJar;
use megi_raster::Pixmap;
use megi_render::{
    HostDomEvent, LocationAction, MAX_VIEWPORT_DIMENSION, RenderError, RenderOptions,
    RenderStorage, ScriptingMode, Viewport, render_url,
};

pub use download::Download;
pub use find::FindMatch;
pub use interact::{ClickOutcome, CursorKind, KeyOutcome};

#[derive(Clone, Debug)]
pub struct WebViewOptions {
    /// CSS viewport used for layout and rasterization.
    pub viewport: Viewport,

    pub no_network: bool,

    pub full_page: bool,
}

impl WebViewOptions {
    pub fn new(width: u32, height: u32) -> Result<Self, WebError> {
        let viewport = Viewport::new(width, height).map_err(WebError::Render)?;
        Ok(Self {
            viewport,
            no_network: false,
            full_page: false,
        })
    }
}

#[derive(Debug)]
pub enum WebError {
    Render(RenderError),

    Load(String),
}

impl fmt::Display for WebError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Render(e) => write!(f, "invalid viewport: {e}"),
            Self::Load(msg) => write!(f, "load failed: {msg}"),
        }
    }
}

impl std::error::Error for WebError {}

pub struct WebFrame {
    /// Final document URL after redirects.
    pub url: String,
    /// RGBA8 pixels in CSS-pixel coordinates.
    pub pixmap: Pixmap,
    /// Deterministic PNG encoding of `pixmap`.
    pub png: Vec<u8>,

    pub hit_regions: Vec<HitRegion>,
    /// Parsed DOM of this frame (kept for link resolution).
    pub document: Document,

    pub stats: megi_render::RenderStats,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WebEvent {
    /// Pointer moved to `(x, y)` in CSS pixels.
    PointerMove {
        x: f32,
        y: f32,
    },

    PointerDown {
        x: f32,
        y: f32,
    },

    PointerUp {
        x: f32,
        y: f32,
    },
    /// Scroll wheel delta in CSS pixels.
    Wheel {
        dx: f32,
        dy: f32,
    },
    /// Text input (already decoded to UTF-8).
    TextInput(String),

    Resize {
        width: u32,
        height: u32,
    },
}

pub struct WebView {
    options: WebViewOptions,

    favicons: std::cell::RefCell<favicon::FaviconCache>,
    history: Vec<String>,
    index: usize,
    frame: Option<WebFrame>,
    events: VecDeque<WebEvent>,
    cookie_jar: Arc<Mutex<CookieJar>>,
    storage: Arc<Mutex<RenderStorage>>,
}

pub const MAX_QUEUED_EVENTS: usize = 4096;

impl WebView {
    pub fn new(options: WebViewOptions) -> Result<Self, WebError> {
        Ok(Self {
            options,
            favicons: std::cell::RefCell::new(favicon::FaviconCache::default()),
            history: Vec::new(),
            index: 0,
            frame: None,
            events: VecDeque::new(),
            cookie_jar: Arc::new(Mutex::new(CookieJar::new())),
            storage: Arc::new(Mutex::new(RenderStorage::default())),
        })
    }

    /// Renders a URL into an owned frame without touching navigation history.
    pub(crate) fn render_with(
        &self,
        url: &str,
        base_override: Option<&str>,
        host_dom_events: Vec<HostDomEvent>,
        form_post: Option<(String, Vec<u8>)>,
    ) -> Result<(WebFrame, Vec<LocationAction>), WebError> {
        let mut base_opts = RenderOptions {
            viewport: self.options.viewport,
            no_network: self.options.no_network,
            cookie_jar: Some(Arc::clone(&self.cookie_jar)),
            storage: Some(Arc::clone(&self.storage)),
            base_override: base_override.map(str::to_owned),
            ..RenderOptions::default()
        };

        let target_viewport = if self.options.full_page {
            let mut probe_opts = base_opts.clone();
            probe_opts.scripting = ScriptingMode::Disabled;
            probe_opts.encode_png = false;
            probe_opts.form_post = form_post.clone();
            let probe = render_url(url, &probe_opts).map_err(|e| WebError::Load(e.to_string()))?;
            let layout_h = interact::scrollable_content_height(&probe.layout)
                .max(probe.layout.dimensions.margin_box().height);
            let target_h = (layout_h.ceil() as u32)
                .max(self.options.viewport.height)
                .clamp(1, MAX_VIEWPORT_DIMENSION);
            Viewport::new(self.options.viewport.width, target_h).map_err(WebError::Render)?
        } else {
            self.options.viewport
        };

        base_opts.viewport = target_viewport;
        base_opts.host_dom_events = host_dom_events;
        base_opts.form_post = form_post;
        let output = render_url(url, &base_opts).map_err(|e| WebError::Load(e.to_string()))?;
        let display_url = base_override
            .map(str::to_owned)
            .unwrap_or_else(|| output.document_url.as_str().to_owned());
        let frame = WebFrame {
            url: display_url,
            pixmap: output.pixmap,
            png: output.png,
            hit_regions: output.hit_regions,
            document: output.document,
            stats: output.stats,
        };
        Ok((frame, output.location_actions))
    }

    fn render(&self, url: &str) -> Result<WebFrame, WebError> {
        let (frame, _) = self.render_with(url, None, Vec::new(), None)?;
        Ok(frame)
    }

    pub(crate) fn navigate_with_post(
        &mut self,
        url: &str,
        form_post: Option<(String, Vec<u8>)>,
    ) -> Result<&WebFrame, WebError> {
        let (frame, _) = self.render_with(url, None, Vec::new(), form_post)?;
        self.history.truncate(self.index + 1);
        self.history.push(url.to_owned());
        self.index = self.history.len() - 1;
        self.frame = Some(frame);
        Ok(self.frame.as_ref().expect("frame just stored"))
    }

    pub fn load(&mut self, url: &str) -> Result<&WebFrame, WebError> {
        let frame = self.render(url)?;
        self.history.truncate(self.index + 1);
        self.history.push(url.to_owned());
        self.index = self.history.len() - 1;
        self.frame = Some(frame);
        Ok(self.frame.as_ref().expect("frame just stored"))
    }

    /// Reads the current frame, if any page has been loaded.
    ///
    /// `read` sees the frame through a borrow that lives only for this call:
    /// the engine keeps ownership of what it rendered, and a host that wants
    /// to keep pixels or DOM data pulls out the owned values it needs while
    /// it is looking. There is no second copy for callers that only sample.
    pub fn with_frame<R>(&self, read: impl FnOnce(&WebFrame) -> R) -> Option<R> {
        self.frame.as_ref().map(read)
    }

    #[must_use]
    pub fn stats(&self) -> Option<&megi_render::RenderStats> {
        self.frame.as_ref().map(|frame| &frame.stats)
    }

    #[must_use]
    pub fn find(&self, query: &str) -> Vec<FindMatch> {
        let Some(frame) = self.frame.as_ref() else {
            return Vec::new();
        };
        find::find_matches(&frame.document, &frame.hit_regions, query)
    }

    pub fn favicon(&self) -> Option<favicon::Favicon> {
        let frame = self.frame.as_ref()?;
        let document_url = crate::net::Url::parse(&frame.url).ok()?;
        let options = RenderOptions {
            viewport: self.options.viewport,
            no_network: self.options.no_network,
            cookie_jar: Some(Arc::clone(&self.cookie_jar)),
            storage: Some(Arc::clone(&self.storage)),
            ..RenderOptions::default()
        };
        Some(favicon::for_page_cached(
            &mut self.favicons.borrow_mut(),
            &frame.document,
            &document_url,
            &options,
        ))
    }

    /// Fetches `href` so the shell can save it.
    ///
    /// The reference resolves against the committed page, and the transfer reuses the
    /// page's fetch options (cookies, networking switch, referrer policy).
    ///
    /// # Errors
    ///
    /// Returns the reason when the reference is not a URL, the page has no frame, or the
    /// transfer fails.
    pub fn download(&self, href: &str) -> Result<Download, String> {
        let frame = self
            .frame
            .as_ref()
            .ok_or_else(|| "la página todavía no se ha pintado".to_owned())?;
        let document_url = crate::net::Url::parse(&frame.url).map_err(|error| error.to_string())?;
        let resolved = document_url
            .join(href)
            .map_err(|error| format!("no es una URL: {error}"))?;
        let options = RenderOptions {
            viewport: self.options.viewport,
            no_network: self.options.no_network,
            cookie_jar: Some(Arc::clone(&self.cookie_jar)),
            storage: Some(Arc::clone(&self.storage)),
            ..RenderOptions::default()
        };
        download::fetch(&resolved, &options)
    }

    /// Topmost DOM node under `(x, y)`, in CSS pixels.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<megi_core::NodeId> {
        let frame = self.frame.as_ref()?;
        megi_display::hit_test(&frame.hit_regions, x, y)
    }

    pub fn link_at(&self, x: f32, y: f32) -> Option<HitLink> {
        let frame = self.frame.as_ref()?;
        megi_display::find_link_at(&frame.document, &frame.hit_regions, x, y)
    }

    pub fn enqueue_event(&mut self, event: WebEvent) {
        if let WebEvent::Resize { width, height } = event
            && let Ok(viewport) = Viewport::new(width, height)
        {
            self.options.viewport = viewport;
        }
        if self.events.len() >= MAX_QUEUED_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }

    pub fn drain_events(&mut self) -> Vec<WebEvent> {
        self.events.drain(..).collect()
    }

    pub fn tick(&mut self) {}

    /// Current history URL.
    pub fn current_url(&self) -> Option<&str> {
        self.history.get(self.index).map(String::as_str)
    }

    pub fn can_back(&self) -> bool {
        self.index > 0
    }

    pub fn can_forward(&self) -> bool {
        self.index + 1 < self.history.len()
    }

    pub fn back(&mut self) -> Option<&WebFrame> {
        if !self.can_back() {
            return None;
        }
        let target = self.index - 1;
        let url = self.history[target].clone();

        let frame = self.render(&url).ok()?;
        self.index = target;
        self.frame = Some(frame);
        self.frame.as_ref()
    }

    pub fn forward(&mut self) -> Option<&WebFrame> {
        if !self.can_forward() {
            return None;
        }
        let target = self.index + 1;
        let url = self.history[target].clone();
        let frame = self.render(&url).ok()?;
        self.index = target;
        self.frame = Some(frame);
        self.frame.as_ref()
    }

    pub fn reload(&mut self) -> Option<&WebFrame> {
        let url = self.history.get(self.index)?.clone();
        let frame = self.render(&url).ok()?;
        self.frame = Some(frame);
        self.frame.as_ref()
    }
}

pub use megi_core as core;
pub use megi_css as css;
pub use megi_display as display;
pub use megi_fonts as fonts;
pub use megi_html as html;
pub use megi_image as image;
pub use megi_layout as layout;
pub use megi_net as net;
pub use megi_paint as paint;
pub use megi_raster as raster;
pub use megi_render as render;
