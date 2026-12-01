//! Background render worker and Megi `WebView` communication channel.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use megi_webview::net::base64_encode;
use megi_webview::{WebEvent, WebView, WebViewOptions};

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

/// Renders the built-in start page once and caches its raw RGBA bytes.
pub(crate) fn start_page_bytes() -> &'static (u32, u32, Vec<u8>) {
    static CACHE: OnceLock<(u32, u32, Vec<u8>)> = OnceLock::new();
    CACHE.get_or_init(|| {
        let opts = WebViewOptions::new(PAGE_W, PAGE_H).expect("valid viewport dimensions");
        let mut web = WebView::new(opts).expect("engine initialises");
        let frame = web
            .load(&start_url())
            .expect("the built-in start page always renders");
        let pixels = frame_to_pixels(frame);
        let (w, h, rgba) = pixels.to_rgba().expect("the cached start page has pixels");
        (w, h, rgba)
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

#[derive(Clone)]
pub(crate) enum NavTarget {
    Url(String),
    Back,
    Forward,
    Reload,
    Resize(u32, u32),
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
        .spawn(move || {
            let mut views: HashMap<u64, WebView> = HashMap::new();
            while let Ok(req) = requests.recv() {
                if matches!(req.target, NavTarget::Close) {
                    views.remove(&req.tab_id);
                    continue;
                }
                let web = views.entry(req.tab_id).or_insert_with(|| {
                    let opts =
                        WebViewOptions::new(PAGE_W, PAGE_H).expect("valid viewport dimensions");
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
                    error: None,
                };
                let (frame, error): (Option<&megi_webview::WebFrame>, Option<String>) =
                    match &req.target {
                        NavTarget::Url(url) => match web.load(url) {
                            Ok(f) => (Some(f), None),
                            Err(e) => (None, Some(format!("{e}"))),
                        },
                        NavTarget::Back => (web.back(), None),
                        NavTarget::Forward => (web.forward(), None),
                        NavTarget::Reload => (web.reload(), None),
                        NavTarget::Resize(w, h) => {
                            web.enqueue_event(WebEvent::Resize {
                                width: *w,
                                height: *h,
                            });
                            (web.reload(), None)
                        }
                        NavTarget::Close => (None, None),
                    };
                match frame {
                    Some(f) => {
                        result.url = Some(f.url.clone());
                        result.title = extract_document_title(&f.document);
                        result.width = f.pixmap.width;
                        result.height = f.pixmap.height;
                        result.rgba = Some(f.pixmap.to_rgba_bytes());
                        result.links = links_from_frame(f);
                    }
                    None => {
                        if let Some(e) = error {
                            result.error = Some(e);
                        }
                    }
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
