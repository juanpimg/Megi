//! Background render worker and Megi `WebView` communication channel.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use megi_webview::net::base64_encode;
use megi_webview::{ClickOutcome, CursorKind, KeyOutcome, WebEvent, WebView, WebViewOptions};

use super::urls::extract_document_title;
use crate::bridge::frame_to_pixels;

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

/// Cached initial start-page frame pixels and hit regions.
pub(crate) struct StartPageData {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub links: Vec<LinkRegion>,
    pub controls: Vec<InteractiveRegion>,
}

/// Renders the built-in start page once and caches its RGBA bytes and interactive regions.
pub(crate) fn start_page_data() -> &'static StartPageData {
    static CACHE: OnceLock<StartPageData> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut opts = WebViewOptions::new(PAGE_W, PAGE_H).expect("valid viewport dimensions");
        opts.full_page = true;
        let mut web = WebView::new(opts).expect("engine initialises");
        web.load(&start_url())
            .expect("the built-in start page always renders");
        let frame = web.frame().expect("frame just loaded");
        let pixels = frame_to_pixels(frame);
        let (width, height, rgba) = pixels.to_rgba().expect("the cached start page has pixels");
        let links = links_from_frame(frame);
        let controls = controls_from_frame(&web, frame);
        StartPageData {
            width,
            height,
            rgba,
            links,
            controls,
        }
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
    Close,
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
            *counter += 1;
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
                        (web.reload().is_some(), false, None)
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
                    NavTarget::Close => (false, false, None),
                };
                result.reset_scroll = reset_scroll;
                result.web_input_focused = web.has_focused_input();
                if changed && let Some(f) = web.frame() {
                    result.url = Some(f.url.clone());
                    result.title = extract_document_title(&f.document);
                    result.width = f.pixmap.width;
                    result.height = f.pixmap.height;
                    result.rgba = Some(f.pixmap.to_rgba_bytes());
                    result.links = links_from_frame(f);
                    result.controls = controls_from_frame(web, f);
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
