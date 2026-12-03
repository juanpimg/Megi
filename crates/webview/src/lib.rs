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
mod error;
pub mod favicon;
pub mod find;
mod interact;
mod interact_api;
mod interact_form;
mod media_playback;
mod meta_refresh;
pub mod mobile;
mod page_load;
mod script_budget;
mod script_cache;
mod timeline;
pub mod video_layer;

use std::collections::VecDeque;

use std::sync::{Arc, Mutex};

use megi_core::Document;
use megi_display::{HitLink, HitRegion};
use megi_net::CookieJar;
use megi_raster::Pixmap;
use megi_render::{
    HostDomEvent, LocationAction, RenderCache, RenderError, RenderOptions, RenderStorage, Viewport,
    render_url_cached,
};

pub use download::Download;
pub use error::WebError;
pub use find::FindMatch;
pub use interact::{ClickOutcome, CursorKind, KeyOutcome};
pub use megi_render::{RenderedAudioTrack, RenderedVideoFrame, RenderedVideoTrack};
use meta_refresh::meta_refresh_target;
use page_load::RenderScope;
pub use timeline::{NavigationMark, NavigationTimeline};

/// Configuration for an embedded WebView.
#[derive(Clone, Debug)]
pub struct WebViewOptions {
    /// CSS viewport used for layout and rasterization.
    pub viewport: Viewport,
    /// Refuse `http:`/`https:` documents and subresources.
    pub no_network: bool,
    /// Render the full scrollable document height (capped at `MAX_VIEWPORT_DIMENSION`)
    /// so an embedding shell can scroll smoothly without re-rendering per wheel tick.
    pub full_page: bool,
    /// Virtual-time budget for the first viewport pass, in milliseconds.
    ///
    /// A page can schedule seconds of timers; the full render may honour them, but the first
    /// frame should not wait for them. 250 ms keeps 60 Hz interaction responsive while still
    /// running the timers that usually choose the initial layout.
    pub first_frame_virtual_time_ms: u64,
    /// Virtual-time budget for the full-page pass, in milliseconds.
    ///
    /// The full page may run more timers than the first viewport, but it must not replay a
    /// five-second SPA timer tail before the scroll surface is usable.
    pub full_page_virtual_time_ms: u64,
}

impl WebViewOptions {
    /// Creates options with validated dimensions.
    pub fn new(width: u32, height: u32) -> Result<Self, WebError> {
        let viewport = Viewport::new(width, height).map_err(WebError::Render)?;
        Ok(Self {
            viewport,
            no_network: false,
            full_page: false,
            first_frame_virtual_time_ms: 250,
            full_page_virtual_time_ms: 1_000,
        })
    }
}

pub use script_budget::VIEWPORT_MAX_SCRIPT_BYTES;

/// A rendered, owned frame ready for presentation by any backend.
pub struct WebFrame {
    /// Final document URL after redirects.
    pub url: String,
    /// RGBA8 pixels in CSS-pixel coordinates.
    pub pixmap: Pixmap,
    /// Deterministic PNG encoding of `pixmap`.
    pub png: Vec<u8>,
    /// Painting-order regions for hit-testing.
    pub hit_regions: Vec<HitRegion>,
    /// Parsed DOM of this frame (kept for link resolution).
    pub document: Document,
    /// Full document height in CSS pixels, even when the pixmap only holds the viewport.
    pub content_height: u32,
    /// Full document width in CSS pixels.
    pub content_width: u32,
    /// Whether this pixmap is the full document or only the first viewport.
    pub full_page: bool,
    /// Top of this band in document CSS pixels (0 for a frame that starts at the top).
    pub region_top: u32,
    /// Decoded `<video>`/`<audio>` tracks for host 60 fps playback and audio output.
    pub video_tracks: Vec<RenderedVideoTrack>,
    /// Observability data of the render that produced this frame.
    pub stats: megi_render::RenderStats,
}

/// An input event translated by the host from its native event system.
#[derive(Clone, Debug, PartialEq)]
pub enum WebEvent {
    /// Pointer moved to `(x, y)` in CSS pixels.
    PointerMove { x: f32, y: f32 },
    /// Primary button pressed at `(x, y)`.
    PointerDown { x: f32, y: f32 },
    /// Primary button released at `(x, y)`.
    PointerUp { x: f32, y: f32 },
    /// Scroll wheel delta in CSS pixels.
    Wheel { dx: f32, dy: f32 },
    /// Text input (already decoded to UTF-8).
    TextInput(String),
    /// Viewport resized by the host.
    Resize { width: u32, height: u32 },
}

/// An embeddable engine instance. `Send` state is owned; the host drives it.
pub struct WebView {
    options: WebViewOptions,
    /// Decoded tab icons per origin, shared by every frame of this view.
    favicons: std::cell::RefCell<favicon::FaviconCache>,
    cache: std::cell::RefCell<RenderCache>,
    history: Vec<String>,
    index: usize,
    frame: Option<WebFrame>,
    media: media_playback::MediaPlaybackState,
    timeline: Option<NavigationTimeline>,
    events: VecDeque<WebEvent>,
    cookie_jar: Arc<Mutex<CookieJar>>,
    storage: Arc<Mutex<RenderStorage>>,
    script_cache: script_cache::WebViewScriptCache,
}

/// Maximum number of host events retained in [`WebView`] before the oldest
/// un-drained events are dropped.
pub const MAX_QUEUED_EVENTS: usize = 4096;

/// How many `<meta http-equiv=refresh>` hops one load may follow.
const MAX_META_REFRESH_HOPS: usize = 5;

impl WebView {
    /// Creates a WebView with no loaded document.
    pub fn new(options: WebViewOptions) -> Result<Self, WebError> {
        Ok(Self {
            options,
            favicons: std::cell::RefCell::new(favicon::FaviconCache::default()),
            cache: std::cell::RefCell::new(RenderCache::new()),
            history: Vec::new(),
            index: 0,
            frame: None,
            media: media_playback::MediaPlaybackState::default(),
            timeline: None,
            events: VecDeque::new(),
            cookie_jar: Arc::new(Mutex::new(CookieJar::new())),
            storage: Arc::new(Mutex::new(RenderStorage::default())),
            #[allow(clippy::default_constructed_unit_structs)]
            script_cache: script_cache::WebViewScriptCache::default(),
        })
    }

    /// Renders a URL into an owned frame without touching navigation history.
    pub(crate) fn render_with(
        &self,
        url: &str,
        base_override: Option<&str>,
        host_dom_events: Vec<HostDomEvent>,
        form_post: Option<(String, Vec<u8>)>,
        scope: RenderScope,
    ) -> Result<(WebFrame, Vec<LocationAction>), WebError> {
        let mut scripting_limits = megi_render::ScriptingLimits::for_real_sites().clamped();
        if matches!(scope, RenderScope::Viewport) {
            scripting_limits.max_virtual_time_ms = scripting_limits
                .max_virtual_time_ms
                .min(self.options.first_frame_virtual_time_ms);
            // Progressive scripting: a first paint must not wait for multi-megabyte bundles.
            // YouTube's 840 KiB `ytcfg` inline script alone costs ~20 s in a release build;
            // deferring it to `render_full_page` keeps the viewport under the shell's 20 s
            // watchdog without dropping the script from the final document.
            scripting_limits.max_script_bytes = scripting_limits
                .max_script_bytes
                .min(VIEWPORT_MAX_SCRIPT_BYTES);
        } else {
            scripting_limits.max_virtual_time_ms = scripting_limits
                .max_virtual_time_ms
                .min(self.options.full_page_virtual_time_ms);
        }
        let mut base_opts = RenderOptions {
            viewport: self.options.viewport,
            no_network: self.options.no_network,
            cookie_jar: Some(Arc::clone(&self.cookie_jar)),
            storage: Some(Arc::clone(&self.storage)),
            base_override: base_override.map(str::to_owned),
            scripting_limits,
            execution_profile: megi_render::ExecutionProfile::Performance,
            ..RenderOptions::default()
        };
        self.script_cache.apply_to(&mut base_opts, url);

        let target_viewport = if matches!(scope, RenderScope::FullPage | RenderScope::Region { .. })
        {
            page_load::resolve_target_viewport(
                self.frame.as_ref().filter(|_| base_override.is_none()),
                url,
                &base_opts,
                self.options.viewport.width,
                self.options.viewport.height,
                &form_post,
            )?
        } else {
            self.options.viewport
        };
        base_opts.viewport = target_viewport;
        let document_height = self.frame.as_ref().map_or(target_viewport.height, |frame| {
            frame.content_height.max(target_viewport.height)
        });
        let region_top = page_load::apply_scope(scope, &mut base_opts, document_height);
        base_opts.host_dom_events = host_dom_events;
        base_opts.form_post = form_post;
        let output = render_url_cached(url, &base_opts, &mut self.cache.borrow_mut())
            .map_err(|e| WebError::Load(e.to_string()))?;
        let display_url = base_override
            .map(str::to_owned)
            .unwrap_or_else(|| output.document_url.as_str().to_owned());
        let content = output.layout.dimensions.margin_box();
        let content_width = content.width.ceil().max(1.0) as u32;
        let content_height = interact::scrollable_content_height(&output.layout)
            .max(content.height)
            .ceil()
            .max(1.0) as u32;
        let frame = WebFrame {
            url: display_url,
            pixmap: output.pixmap,
            png: output.png,
            hit_regions: output.hit_regions,
            document: output.document,
            content_height,
            content_width,
            full_page: matches!(scope, RenderScope::FullPage),
            region_top,
            video_tracks: output.video_tracks,
            stats: output.stats,
        };
        Ok((frame, output.location_actions))
    }

    fn render(&self, url: &str) -> Result<WebFrame, WebError> {
        let scope = if self.options.full_page {
            RenderScope::FullPage
        } else {
            RenderScope::Viewport
        };
        let (frame, _) = self.render_with(url, None, Vec::new(), None, scope)?;
        Ok(frame)
    }

    pub(crate) fn navigate_with_post(
        &mut self,
        url: &str,
        form_post: Option<(String, Vec<u8>)>,
    ) -> Result<&WebFrame, WebError> {
        self.script_cache.clear_for_navigation();
        let scope = if self.options.full_page {
            RenderScope::FullPage
        } else {
            RenderScope::Viewport
        };
        let (frame, _) = self.render_with(url, None, Vec::new(), form_post, scope)?;
        self.history.truncate(self.index + 1);
        self.history.push(url.to_owned());
        self.index = self.history.len() - 1;
        self.commit_frame(frame);
        Ok(self.frame.as_ref().expect("frame just stored"))
    }

    /// Renders `url` and makes it the current history entry.
    ///
    /// Immediate `<meta http-equiv=refresh>` hops are followed like HTTP redirects, up to
    /// [`MAX_META_REFRESH_HOPS`], so redirect pages that only have a meta tag do not leave the
    /// user on the intermediate document.
    pub fn load(&mut self, url: &str) -> Result<&WebFrame, WebError> {
        self.script_cache.clear_for_navigation();
        let mut timeline = NavigationTimeline::start();
        timeline.mark(NavigationMark::Requested);
        let mut target = url.to_owned();
        for _ in 0..=MAX_META_REFRESH_HOPS {
            let frame = self.render(&target)?;
            let next = meta_refresh_target(&frame);
            self.history.truncate(self.index + 1);
            self.history.push(target);
            self.index = self.history.len() - 1;
            self.commit_frame(frame);
            match next {
                Some(next) => target = next,
                None => {
                    timeline.mark(NavigationMark::DocumentReady);
                    timeline.mark(NavigationMark::FirstFrame);
                    timeline.mark(NavigationMark::FullPageReady);
                    self.timeline = Some(timeline);
                    return Ok(self.frame.as_ref().expect("frame just stored"));
                }
            }
        }
        Err(WebError::Load("too many meta refresh redirects".to_owned()))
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

    /// Timeline of the last navigation, when one has completed.
    #[must_use]
    pub fn timeline(&self) -> Option<&NavigationTimeline> {
        self.timeline.as_ref()
    }

    /// Observability data of the committed frame, for the shell's devtools panel.
    #[must_use]
    pub fn stats(&self) -> Option<&megi_render::RenderStats> {
        self.frame.as_ref().map(|frame| &frame.stats)
    }

    /// The tab icon of the current frame: the document's `<link rel="...icon...">` or the
    /// conventional `/favicon.ico`, decoded to 16x16, with the deterministic origin dot
    /// as fallback. Shells draw it in the tab strip (browser chrome and the Rune shell
    /// share this path so both agree on what a tab looks like).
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

    /// Nearest `<a href>` under `(x, y)`.
    pub fn link_at(&self, x: f32, y: f32) -> Option<HitLink> {
        let frame = self.frame.as_ref()?;
        megi_display::find_link_at(&frame.document, &frame.hit_regions, x, y)
    }

    /// Enqueues a host-translated event for the next `tick()`.
    ///
    /// The queue is bounded to [`MAX_QUEUED_EVENTS`]; if the host does not call
    /// [`WebView::drain_events`], the oldest queued event is dropped.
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

    /// Drains queued events. The host uses them to drive scrolling/focus state.
    pub fn drain_events(&mut self) -> Vec<WebEvent> {
        self.events.drain(..).collect()
    }

    /// Advances the engine (timers/event loop). Currently a no-op: the renderer
    /// runs its bounded virtual event loop as part of `load`.
    pub fn tick(&mut self) {}

    /// Current history URL.
    pub fn current_url(&self) -> Option<&str> {
        self.history.get(self.index).map(String::as_str)
    }

    /// Whether a previous history entry exists.
    pub fn can_back(&self) -> bool {
        self.index > 0
    }

    /// Whether a newer history entry exists.
    pub fn can_forward(&self) -> bool {
        self.index + 1 < self.history.len()
    }

    /// Navigates to the previous entry.
    pub fn back(&mut self) -> Option<&WebFrame> {
        if !self.can_back() {
            return None;
        }
        let target = self.index - 1;
        let url = self.history[target].clone();
        // #1720: render before moving the cursor so a failed navigation cannot
        // leave current_url()/can_back() describing a page that is not displayed.
        let frame = self.render(&url).ok()?;
        self.index = target;
        self.commit_frame(frame);
        self.frame.as_ref()
    }

    /// Navigates to the next entry.
    pub fn forward(&mut self) -> Option<&WebFrame> {
        if !self.can_forward() {
            return None;
        }
        let target = self.index + 1;
        let url = self.history[target].clone();
        let frame = self.render(&url).ok()?;
        self.index = target;
        self.commit_frame(frame);
        self.frame.as_ref()
    }

    /// Reloads the current entry.
    pub fn reload(&mut self) -> Option<&WebFrame> {
        self.script_cache.clear_for_navigation();
        let url = self.history.get(self.index)?.clone();
        let frame = self.render(&url).ok()?;
        self.commit_frame(frame);
        self.frame.as_ref()
    }
}

/// Engine crates exposed through the facade. Embedders use these re-exports
/// instead of depending on individual engine crates.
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
