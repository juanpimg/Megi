//! Background render worker and Megi `WebView` communication channel.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use megi_webview::{
    ClickOutcome, CursorKind, KeyOutcome, WebEvent, WebFrame, WebView, WebViewOptions,
};

use super::audio::AudioPlayer;
use super::dom_outline::{DomNode, dom_outline};
use super::media_loop::{controls_from_frame, links_from_frame, step_active_videos};
use super::static_pages::start_url;
use super::urls::extract_document_title;

/// Default engine viewport dimensions when a tab opens.
pub const PAGE_W: u32 = 1120;
pub const PAGE_H: u32 = 820;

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
    pub dom: Vec<DomNode>,
    /// Full document height in CSS pixels.
    pub content_height: u32,
    /// Whether this frame is the full-page raster or only the first viewport.
    pub full_page: bool,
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
            dom: dom_outline(frame),
            content_height: frame.content_height,
            full_page: frame.full_page,
        }
    }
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
    Find(String, bool),
    Download(String),
    /// Rasterize a vertical band of the committed document (on-demand scroll).
    Region {
        top: u32,
        height: u32,
    },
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
    /// DOM outline of the frame that just committed.
    pub dom: Vec<DomNode>,
    /// Full document height in CSS pixels.
    pub content_height: u32,
    /// Whether this result is the full-page raster or only the first viewport.
    pub full_page: bool,
    /// Whether this result is a scroll band.
    pub band: bool,
    /// Whether this result is an in-place 60 fps video pixel update.
    pub video_frame: bool,
    /// First document row of a band (0 for normal frames).
    pub region_top: u32,
    /// Timeline of the last navigation, when the engine recorded one.
    pub timeline: Option<megi_webview::NavigationTimeline>,
    /// Observability data of the frame that just committed.
    pub devtools: Option<super::report::DevToolsReport>,
}

impl NavTarget {
    /// True when processing this target replaces the document the tab is waiting for.
    pub(crate) fn supersedes(&self) -> bool {
        matches!(
            self,
            NavTarget::Url(_) | NavTarget::Back | NavTarget::Forward | NavTarget::Reload
        )
    }
}

pub(crate) fn spawn_worker(
    results: Sender<NavResult>,
    requests: Receiver<NavRequest>,
    latest: Arc<Mutex<HashMap<u64, u64>>>,
) {
    thread::Builder::new()
        .name("megi-render".to_owned())
        // The engine's layout/JS recursion needs more than the 2 MiB default
        // thread stack (megi-js tests run with 64 MiB for the same reason).
        .stack_size(64 * 1024 * 1024)
        .spawn(move || {
            let mut views: HashMap<u64, WebView> = HashMap::new();
            let mut audio_players: HashMap<u64, AudioPlayer> = HashMap::new();
            let mut last_video_tick = Instant::now();
            loop {
                let has_video = views.values().any(WebView::has_active_video);
                let req = if has_video {
                    match requests.recv_timeout(Duration::from_millis(16)) {
                        Ok(req) => req,
                        Err(RecvTimeoutError::Timeout) => {
                            let dt = last_video_tick.elapsed().as_secs_f64();
                            last_video_tick = Instant::now();
                            if !step_active_videos(&mut views, &latest, &results, dt) {
                                break;
                            }
                            continue;
                        }
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                } else {
                    match requests.recv() {
                        Ok(req) => {
                            last_video_tick = Instant::now();
                            req
                        }
                        Err(_) => break,
                    }
                };
                if matches!(req.target, NavTarget::Close) {
                    views.remove(&req.tab_id);
                    audio_players.remove(&req.tab_id);
                    continue;
                }
                let is_fresh_nav =
                    req.target.supersedes() || matches!(req.target, NavTarget::Click { .. });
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
                    dom: Vec::new(),
                    content_height: 0,
                    full_page: false,
                    band: false,
                    video_frame: false,
                    region_top: 0,
                    timeline: None,
                    devtools: None,
                };
                let (changed, reset_scroll, error, needs_full_page): (
                    bool,
                    bool,
                    Option<String>,
                    bool,
                ) = match &req.target {
                    NavTarget::Url(url) => match web.load_viewport(url) {
                        Ok(_) => (true, true, None, true),
                        Err(e) => (false, false, Some(format!("{e}")), false),
                    },
                    NavTarget::Back => (web.back().is_some(), true, None, false),
                    NavTarget::Forward => (web.forward().is_some(), true, None, false),
                    NavTarget::Reload => (web.reload().is_some(), false, None, false),
                    NavTarget::Resize(w, h) => {
                        web.enqueue_event(WebEvent::Resize {
                            width: *w,
                            height: *h,
                        });
                        if web.has_focused_input() {
                            // Re-rendering would drop the caret and the text typed into
                            // the page; the resize is applied by the next render instead.
                            (false, false, None, false)
                        } else {
                            (web.reload().is_some(), false, None, false)
                        }
                    }
                    NavTarget::Click { x, y } => match web.click_at(*x, *y) {
                        Ok(ClickOutcome::NavigateLink(url)) => match web.load_viewport(&url) {
                            Ok(_) => (true, true, None, true),
                            Err(e) => (false, false, Some(format!("{e}")), false),
                        },
                        Ok(ClickOutcome::Navigated(_)) => (true, true, None, true),
                        Ok(ClickOutcome::Updated | ClickOutcome::FocusedInput) => {
                            (true, false, None, false)
                        }
                        Ok(ClickOutcome::None) => (false, false, None, false),
                        Err(e) => (false, false, Some(format!("{e}")), false),
                    },
                    NavTarget::TypeText(text) => match web.type_text(text) {
                        Ok(true) => (true, false, None, false),
                        Ok(false) => (false, false, None, false),
                        Err(e) => (false, false, Some(format!("{e}")), false),
                    },
                    NavTarget::KeyDown {
                        key,
                        code,
                        ctrl,
                        shift,
                        alt,
                        meta,
                    } => match web.key_down(key, code, *ctrl, *shift, *alt, *meta) {
                        Ok(KeyOutcome::Navigated(_)) => (true, true, None, false),
                        Ok(KeyOutcome::Updated) => (true, false, None, false),
                        Ok(KeyOutcome::Ignored) => (false, false, None, false),
                        Err(e) => (false, false, Some(format!("{e}")), false),
                    },
                    NavTarget::Find(query, whole_word) => {
                        result.find_matches = web
                            .find_whole_word(query, *whole_word)
                            .into_iter()
                            .map(|hit| [hit.rect.x, hit.rect.y, hit.rect.width, hit.rect.height])
                            .collect();
                        (false, false, None, false)
                    }
                    NavTarget::Download(href) => {
                        result.download = Some(match web.download(href) {
                            Ok(saved) => DownloadPayload::Ready {
                                name: saved.name,
                                bytes: saved.bytes,
                            },
                            Err(reason) => DownloadPayload::Failed { reason },
                        });
                        (false, false, None, false)
                    }
                    NavTarget::Region { top, height } => match web.render_region(*top, *height) {
                        Ok(frame) => {
                            result.band = true;
                            result.region_top = frame.region_top;
                            result.width = frame.pixmap.width;
                            result.height = frame.pixmap.height;
                            result.rgba = Some(frame.pixmap.to_rgba_bytes());
                            (false, false, None, false)
                        }
                        Err(error) => (false, false, Some(format!("{error}")), false),
                    },
                    NavTarget::Close => (false, false, None, false),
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
                    result.dom = parts.dom;
                    result.content_height = parts.content_height;
                    result.full_page = parts.full_page;
                    result.timeline = web.timeline().cloned();
                    result.favicon = web.favicon().map(|icon| {
                        let rgba = icon
                            .pixels
                            .map(|pixels| pixels.to_vec())
                            .unwrap_or_default();
                        (rgba, icon.color)
                    });
                    result.devtools = web.stats().map(super::report::DevToolsReport::from_stats);
                } else if let Some(ref e) = error {
                    result.error = Some(e.clone());
                }
                result.can_back = web.can_back();
                result.can_forward = web.can_forward();
                if changed {
                    let tracks = web.take_audio_tracks();
                    if !tracks.is_empty() {
                        audio_players
                            .entry(req.tab_id)
                            .or_default()
                            .play_tracks(tracks);
                    } else if is_fresh_nav && let Some(player) = audio_players.get_mut(&req.tab_id)
                    {
                        player.stop();
                    }
                }
                if results.send(result).is_err() {
                    break;
                }
                if needs_full_page && error.is_none() {
                    let current = latest
                        .lock()
                        .expect("latest mutex poisoned")
                        .get(&req.tab_id)
                        .copied()
                        .unwrap_or(0)
                        == req.generation;
                    if current && web.render_full_page().is_ok() {
                        let still_current = latest
                            .lock()
                            .expect("latest mutex poisoned")
                            .get(&req.tab_id)
                            .copied()
                            .unwrap_or(0)
                            == req.generation;
                        if still_current {
                            let mut full = NavResult {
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
                                web_input_focused: web.has_focused_input(),
                                reset_scroll: false,
                                error: None,
                                favicon: None,
                                find_matches: Vec::new(),
                                download: None,
                                dom: Vec::new(),
                                content_height: 0,
                                full_page: true,
                                band: false,
                                video_frame: false,
                                region_top: 0,
                                timeline: web.timeline().cloned(),
                                devtools: None,
                            };
                            if let Some(parts) =
                                web.with_frame(|frame| FrameParts::read(web, frame))
                            {
                                full.url = Some(parts.url);
                                full.title = parts.title;
                                full.width = parts.width;
                                full.height = parts.height;
                                full.rgba = Some(parts.rgba);
                                full.links = parts.links;
                                full.controls = parts.controls;
                                full.dom = parts.dom;
                                full.content_height = parts.content_height;
                                full.full_page = true;
                                full.devtools =
                                    web.stats().map(super::report::DevToolsReport::from_stats);
                            }
                            if results.send(full).is_err() {
                                break;
                            }
                            let tracks = web.take_audio_tracks();
                            let already_playing = audio_players
                                .get(&req.tab_id)
                                .is_some_and(AudioPlayer::is_playing);
                            if !tracks.is_empty() && !already_playing {
                                audio_players
                                    .entry(req.tab_id)
                                    .or_default()
                                    .play_tracks(tracks);
                            }
                        }
                    }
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
