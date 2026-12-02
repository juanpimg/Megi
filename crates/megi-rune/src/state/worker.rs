//! Background render worker and Megi `WebView` communication channel.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use megi_webview::net::base64_encode;
use megi_webview::{
    ClickOutcome, CursorKind, KeyOutcome, WebEvent, WebFrame, WebView, WebViewOptions,
};

use super::urls::extract_document_title;

/// Default engine viewport dimensions when a tab opens.
pub const PAGE_W: u32 = 1120;
pub const PAGE_H: u32 = 820;

/// Built-in offline start HTML page.
pub const START_HTML: &str = include_str!("../start.html");

/// Wraps [`START_HTML`] in a base64 `data:` URL so Unicode/symbols never break `load()`.
pub(crate) fn start_url() -> String {
    format!(
        "data:text/html;base64,{}",
        base64_encode(START_HTML.as_bytes())
    )
}

/// What the shell keeps from one rendered frame: its identity, its pixels, and
/// the regions it hit-tests. Owned on purpose: the engine lends the frame only
/// for the call that renders it, so everything drawn from it is pulled out here.
pub(crate) struct FrameParts {
    pub url: String,
    pub title: Option<String>,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub links: Vec<LinkRegion>,
    pub controls: Vec<InteractiveRegion>,
}

impl FrameParts {
    /// Projects the frame `web` is lending inside [`WebView::with_frame`].
    pub(crate) fn read(web: &WebView, frame: &WebFrame) -> Self {
        FrameParts {
            url: frame.url.clone(),
            title: extract_document_title(&frame.document),
            width: frame.pixmap.width,
            height: frame.pixmap.height,
            rgba: frame.pixmap.to_rgba_bytes(),
            links: links_from_frame(frame),
            controls: controls_from_frame(web, frame),
        }
    }
}

/// Renders the built-in start page once and caches its pixels and interactive regions.
pub(crate) fn start_page_data() -> &'static FrameParts {
    static CACHE: OnceLock<FrameParts> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut opts = WebViewOptions::new(PAGE_W, PAGE_H).expect("valid viewport dimensions");
        opts.full_page = true;
        let mut web = WebView::new(opts).expect("engine initialises");
        web.load(&start_url())
            .expect("the built-in start page always renders");
        web.with_frame(|frame| FrameParts::read(&web, frame))
            .expect("frame just loaded")
    })
}

/// A clickable link region in CSS pixels extracted from a rendered frame.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkRegion {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub href: String,
}

/// A non-link interactive element region (input, button, checkbox, etc.) for cursor feedback.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InteractiveRegion {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub cursor: CursorKind,
}

/// Collects `<a href>` painted rectangles from a rendered `WebFrame`.
pub(crate) fn links_from_frame(frame: &megi_webview::WebFrame) -> Vec<LinkRegion> {
    let doc = &frame.document;
    let regions = &frame.hit_regions;
    let mut links = Vec::new();
    for region in regions {
        let Some(node) = region.node_id else { continue };
        if region.rect.width <= 0.0 || region.rect.height <= 0.0 {
            continue;
        }
        let cx = region.rect.x + region.rect.width * 0.5;
        let cy = region.rect.y + region.rect.height * 0.5;
        let Some(link) = megi_webview::display::find_link_at(doc, regions, cx, cy) else {
            continue;
        };
        let mut cur = Some(node);
        let mut belongs = false;
        while let Some(n) = cur {
            if n == link.node_id {
                belongs = true;
                break;
            }
            let parent = doc.node(n).parent;
            cur = parent.filter(|p| doc.node(*p).as_element().is_some());
        }
        if !belongs {
            continue;
        }
        let href = link.href.trim().to_owned();
        let lower = href.to_ascii_lowercase();
        if href.is_empty()
            || href.starts_with('#')
            || lower.starts_with("javascript:")
            || lower.starts_with("mailto:")
        {
            continue;
        }
        links.push(LinkRegion {
            x: region.rect.x,
            y: region.rect.y,
            w: region.rect.width,
            h: region.rect.height,
            href,
        });
    }
    links
}

/// Collects interactive control rectangles (`<input>`, `<button>`, `<select>`, `<textarea>`, `onclick`)
/// from a rendered `WebFrame` so the UI thread can update the cursor without blocking on the worker.
pub(crate) fn controls_from_frame(
    web: &WebView,
    frame: &megi_webview::WebFrame,
) -> Vec<InteractiveRegion> {
    let mut out = Vec::new();
    for region in &frame.hit_regions {
        if region.rect.width <= 0.0 || region.rect.height <= 0.0 {
            continue;
        }
        let cx = region.rect.x + region.rect.width * 0.5;
        let cy = region.rect.y + region.rect.height * 0.5;
        let cursor = web.cursor_at(cx, cy);
        if cursor != CursorKind::Default {
            out.push(InteractiveRegion {
                x: region.rect.x,
                y: region.rect.y,
                w: region.rect.width,
                h: region.rect.height,
                cursor,
            });
        }
    }
    out
}

#[derive(Clone)]
pub(crate) enum NavTarget {
    Url(String),
    Back,
    Forward,
    Reload,
    Resize(u32, u32),
    Click {
        x: f32,
        y: f32,
    },
    TypeText(String),
    KeyDown {
        key: String,
        code: String,
        ctrl: bool,
        shift: bool,
        alt: bool,
        meta: bool,
    },
    Find(String),
    Download(String),
    Close,
}

/// Outcome of a download request.
#[derive(Clone, Debug)]
pub enum DownloadPayload {
    /// The bytes and the file name to save them under.
    Ready { name: String, bytes: Vec<u8> },
    /// Why the transfer did not produce a file.
    Failed { reason: String },
}

#[derive(Clone)]
pub(crate) struct NavRequest {
    pub tab_id: u64,
    pub target: NavTarget,
    pub generation: u64,
}

pub(crate) struct NavResult {
    pub tab_id: u64,
    pub generation: u64,
    pub url: Option<String>,
    pub title: Option<String>,
    pub can_back: bool,
    pub can_forward: bool,
    pub rgba: Option<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub links: Vec<LinkRegion>,
    pub controls: Vec<InteractiveRegion>,
    pub web_input_focused: bool,
    pub reset_scroll: bool,
    pub error: Option<String>,
    /// Tab icon: RGBA8 16x16 pixels and the fallback dot colour.
    pub favicon: Option<(Vec<u8>, [u8; 3])>,
    /// Find-in-page hits as `(x, y, width, height)` in CSS pixels.
    pub find_matches: Vec<[f32; 4]>,
    /// Payload of a requested download: name, bytes, or the failure reason.
    pub download: Option<DownloadPayload>,
    /// Observability data of the frame that just committed.
    pub devtools: Option<super::report::DevToolsReport>,
}

impl NavTarget {
    /// True when processing this target replaces the document the tab is waiting for.
    fn supersedes(&self) -> bool {
        matches!(
            self,
            NavTarget::Url(_) | NavTarget::Back | NavTarget::Forward | NavTarget::Reload
        )
    }
}

/// Cloneable handle used by UI callbacks to enqueue async renders on the worker.
#[derive(Clone)]
pub struct NavSender {
    pub(crate) tx: Arc<Mutex<Sender<NavRequest>>>,
    pub(crate) generations: Arc<Mutex<HashMap<u64, u64>>>,
}

impl NavSender {
    fn send(&self, tab_id: u64, target: NavTarget) {
        let generation = {
            let mut map = self.generations.lock().expect("generation mutex poisoned");
            let counter = map.entry(tab_id).or_insert(0);
            // Only a navigation supersedes what came before it; a click, a keystroke or
            // a resize must not invalidate the document a navigation is about to deliver.
            if target.supersedes() {
                *counter += 1;
            }
            *counter
        };
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(NavRequest {
                tab_id,
                target,
                generation,
            });
        }
    }

    /// Newest generation already enqueued for `tab_id`; results older than it are stale.
    pub fn current(&self, tab_id: u64) -> u64 {
        self.generations
            .lock()
            .expect("generation mutex poisoned")
            .get(&tab_id)
            .copied()
            .unwrap_or(0)
    }
    pub fn request(&self, tab_id: u64, url: &str) {
        self.send(tab_id, NavTarget::Url(url.to_owned()));
    }
    pub fn back(&self, tab_id: u64) {
        self.send(tab_id, NavTarget::Back);
    }
    pub fn forward(&self, tab_id: u64) {
        self.send(tab_id, NavTarget::Forward);
    }
    pub fn reload(&self, tab_id: u64) {
        self.send(tab_id, NavTarget::Reload);
    }
    pub fn resize(&self, tab_id: u64, width: u32, height: u32) {
        self.send(tab_id, NavTarget::Resize(width, height));
    }
    /// Asks the worker to search the committed document of `tab_id`.
    /// Fetches `href` for the shell to save.
    pub fn download(&self, tab_id: u64, href: String) {
        self.send(tab_id, NavTarget::Download(href));
    }

    pub fn find(&self, tab_id: u64, query: &str) {
        self.send(tab_id, NavTarget::Find(query.to_owned()));
    }
    pub fn click(&self, tab_id: u64, x: f32, y: f32) {
        self.send(tab_id, NavTarget::Click { x, y });
    }
    pub fn type_text(&self, tab_id: u64, text: &str) {
        self.send(tab_id, NavTarget::TypeText(text.to_owned()));
    }
    pub fn key_down(&self, tab_id: u64, key: &str, code: &str, mods: rune::Mods) {
        self.send(
            tab_id,
            NavTarget::KeyDown {
                key: key.to_owned(),
                code: code.to_owned(),
                ctrl: mods.ctrl,
                shift: mods.shift,
                alt: mods.alt,
                meta: mods.cmd,
            },
        );
    }
    pub fn close(&self, tab_id: u64) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(NavRequest {
                tab_id,
                target: NavTarget::Close,
                generation: 0,
            });
        }
    }
}

pub(crate) fn spawn_worker(results: Sender<NavResult>, requests: Receiver<NavRequest>) {
    thread::Builder::new()
        .name("megi-render".to_owned())
        // The engine's layout/JS recursion needs more than the 2 MiB default
        // thread stack (megi-js tests run with 64 MiB for the same reason).
        .stack_size(64 * 1024 * 1024)
        .spawn(move || {
            let mut views: HashMap<u64, WebView> = HashMap::new();
            while let Ok(req) = requests.recv() {
                if matches!(req.target, NavTarget::Close) {
                    views.remove(&req.tab_id);
                    continue;
                }
                let web = views.entry(req.tab_id).or_insert_with(|| {
                    let mut opts =
                        WebViewOptions::new(PAGE_W, PAGE_H).expect("valid viewport dimensions");
                    opts.full_page = true;
                    let mut web = WebView::new(opts).expect("engine initialises");
                    let _ = web.load(&start_url());
                    web
                });
                let mut result = NavResult {
                    tab_id: req.tab_id,
                    generation: req.generation,
                    url: None,
                    title: None,
                    can_back: web.can_back(),
                    can_forward: web.can_forward(),
                    rgba: None,
                    width: PAGE_W,
                    height: PAGE_H,
                    links: Vec::new(),
                    controls: Vec::new(),
                    web_input_focused: false,
                    reset_scroll: false,
                    error: None,
                    favicon: None,
                    find_matches: Vec::new(),
                    download: None,
                    devtools: None,
                };
                let (changed, reset_scroll, error): (bool, bool, Option<String>) = match &req.target
                {
                    NavTarget::Url(url) => match web.load(url) {
                        Ok(_) => (true, true, None),
                        Err(e) => (false, false, Some(format!("{e}"))),
                    },
                    NavTarget::Back => (web.back().is_some(), true, None),
                    NavTarget::Forward => (web.forward().is_some(), true, None),
                    NavTarget::Reload => (web.reload().is_some(), false, None),
                    NavTarget::Resize(w, h) => {
                        web.enqueue_event(WebEvent::Resize {
                            width: *w,
                            height: *h,
                        });
                        if web.has_focused_input() {
                            // Re-rendering would drop the caret and the text typed into
                            // the page; the resize is applied by the next render instead.
                            (false, false, None)
                        } else {
                            (web.reload().is_some(), false, None)
                        }
                    }
                    NavTarget::Click { x, y } => match web.click_at(*x, *y) {
                        Ok(ClickOutcome::NavigateLink(url)) => match web.load(&url) {
                            Ok(_) => (true, true, None),
                            Err(e) => (false, false, Some(format!("{e}"))),
                        },
                        Ok(ClickOutcome::Navigated(_)) => (true, true, None),
                        Ok(ClickOutcome::Updated | ClickOutcome::FocusedInput) => {
                            (true, false, None)
                        }
                        Ok(ClickOutcome::None) => (false, false, None),
                        Err(e) => (false, false, Some(format!("{e}"))),
                    },
                    NavTarget::TypeText(text) => match web.type_text(text) {
                        Ok(true) => (true, false, None),
                        Ok(false) => (false, false, None),
                        Err(e) => (false, false, Some(format!("{e}"))),
                    },
                    NavTarget::KeyDown {
                        key,
                        code,
                        ctrl,
                        shift,
                        alt,
                        meta,
                    } => match web.key_down(key, code, *ctrl, *shift, *alt, *meta) {
                        Ok(KeyOutcome::Navigated(_)) => (true, true, None),
                        Ok(KeyOutcome::Updated) => (true, false, None),
                        Ok(KeyOutcome::Ignored) => (false, false, None),
                        Err(e) => (false, false, Some(format!("{e}"))),
                    },
                    NavTarget::Find(query) => {
                        result.find_matches = web
                            .find(query)
                            .into_iter()
                            .map(|hit| [hit.rect.x, hit.rect.y, hit.rect.width, hit.rect.height])
                            .collect();
                        (false, false, None)
                    }
                    NavTarget::Download(href) => {
                        result.download = Some(match web.download(href) {
                            Ok(saved) => DownloadPayload::Ready {
                                name: saved.name,
                                bytes: saved.bytes,
                            },
                            Err(reason) => DownloadPayload::Failed { reason },
                        });
                        (false, false, None)
                    }
                    NavTarget::Close => (false, false, None),
                };
                result.reset_scroll = reset_scroll;
                result.web_input_focused = web.has_focused_input();
                if changed && let Some(parts) = web.with_frame(|frame| FrameParts::read(web, frame))
                {
                    result.url = Some(parts.url);
                    result.title = parts.title;
                    result.width = parts.width;
                    result.height = parts.height;
                    result.rgba = Some(parts.rgba);
                    result.links = parts.links;
                    result.controls = parts.controls;
                    result.favicon = web.favicon().map(|icon| {
                        let rgba = icon
                            .pixels
                            .map(|pixels| pixels.to_vec())
                            .unwrap_or_default();
                        (rgba, icon.color)
                    });
                    result.devtools = web.stats().map(super::report::DevToolsReport::from_stats);
                } else if let Some(e) = error {
                    result.error = Some(e);
                }
                result.can_back = web.can_back();
                result.can_forward = web.can_forward();
                if results.send(result).is_err() {
                    break;
                }
            }
        })
        .expect("render worker thread spawns");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loaded_frame_projects_owned_pixels_and_regions() {
        let opts = WebViewOptions::new(320, 200).expect("viewport");
        let mut web = WebView::new(opts).expect("engine");
        web.load("data:text/html,<h1>Hola</h1>").expect("render");

        let parts = web
            .with_frame(|frame| FrameParts::read(&web, frame))
            .expect("a loaded frame is projected");
        assert_eq!((parts.width, parts.height), (320, 200));
        assert_eq!(parts.rgba.len(), 320 * 200 * 4);
        assert!(parts.url.starts_with("data:text/html"));
    }
}
