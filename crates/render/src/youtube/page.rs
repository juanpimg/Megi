//! Live YouTube resolution, bounded two-pass caching, and `<video>` track attachment.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use megi_core::NodeId;
use megi_image::media::external;
use megi_image::media::stream_player::{StreamMediaConfig, StreamMediaSession};
use megi_net::youtube::{
    YoutubeRoute, YtVideoCard, YtWatchMeta, parse_youtube_route, resolve_channel,
    resolve_home_feed, resolve_player_best, resolve_search, resolve_watch_next,
};
use megi_net::{FetchOptions, Url};

use crate::media_mse::{
    RenderedVideoFrame, RenderedVideoTrack, StreamQualityOption, StreamingMediaSource,
    draw_controls_bar, finalize_video_tracks,
};
use crate::{RenderError, RenderOptions, RenderOutput, ScriptingMode};

use super::html::{
    build_channel_html, build_error_html, build_home_html, build_search_html, build_watch_html,
};

const CACHE_TTL: Duration = Duration::from_secs(120);
const CACHE_CAPACITY: usize = 8;

/// Resolved YouTube HTML document paired with optional streaming video metadata.
#[derive(Clone)]
pub(crate) struct ResolvedYoutubePage {
    pub url: Url,
    pub html_bytes: Vec<u8>,
    pub stream: Option<StreamingMediaSource>,
    pub initial_frame: Option<RenderedVideoFrame>,
}

struct CachedEntry {
    stored_at: Instant,
    page: ResolvedYoutubePage,
}

fn cache() -> &'static Mutex<HashMap<String, CachedEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CachedEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Resolves a YouTube URL into a fast native HTML page + [`StreamingMediaSource`] if matched.
///
/// Returns `None` for non-YouTube URLs or when offline/cached-document modes are active.
pub(crate) fn try_resolve_youtube_page(
    url: &Url,
    options: &RenderOptions,
    fetch_options: &FetchOptions,
) -> Option<Result<ResolvedYoutubePage, RenderError>> {
    if options.no_network || options.offline_document.is_some() {
        return None;
    }
    let route = parse_youtube_route(url)?;
    let cache_key = url.as_str();
    if let Some(hit) = lookup_cached(&cache_key) {
        return Some(Ok(hit));
    }

    let resolved = resolve_route(url, route, fetch_options);
    if resolved.stream.is_some() || !resolved.html_bytes.is_empty() {
        store_cached(cache_key, resolved.clone());
    }
    Some(Ok(resolved))
}

/// Returns a script-free clone of `options` for rendering our native YouTube HTML cleanly.
pub(crate) fn youtube_render_options(options: &RenderOptions) -> RenderOptions {
    let mut cloned = options.clone();
    cloned.scripting = ScriptingMode::Disabled;
    cloned
}

/// Attaches the resolved [`StreamingMediaSource`] track and initial video pixels to `output`.
pub(crate) fn attach_youtube_video_track(
    output: &mut RenderOutput,
    resolved: &ResolvedYoutubePage,
    options: &RenderOptions,
) {
    let Some(stream) = resolved.stream.clone() else {
        return;
    };
    let Some(node_id) = find_video_element_id(&output.document) else {
        return;
    };

    let frames = resolved.initial_frame.iter().cloned().collect::<Vec<_>>();
    let mut tracks = vec![RenderedVideoTrack {
        node_id: node_id.get() as u64,
        rect_x: 0,
        rect_y: 0,
        rect_width: 0,
        rect_height: 0,
        duration_secs: stream.duration_secs,
        width: stream.width,
        height: stream.height,
        frames,
        audio: None,
        stream: Some(stream),
    }];
    let band_top = options.scroll_y.max(0.0);
    finalize_video_tracks(&output.layout, band_top, &mut tracks);

    if let Some(track) = tracks.first()
        && track.rect_width > 0
        && track.rect_height > 0
        && let Some(first) = track.frames.first()
        && !is_mostly_black(first)
    {
        paint_preview_frame_onto(
            &mut output.pixmap,
            track.rect_x,
            track.rect_y,
            track.rect_width,
            track.rect_height,
            first,
            track.duration_secs,
        );
        if options.encode_png {
            let png = output.pixmap.to_png();
            if !png.is_empty() {
                output.png = png;
            }
        }
    }
    output.video_tracks.extend(tracks);
}

fn resolve_route(
    url: &Url,
    route: YoutubeRoute,
    fetch_options: &FetchOptions,
) -> ResolvedYoutubePage {
    match route {
        YoutubeRoute::Home { category } => {
            let cards = resolve_home_feed(category.as_deref(), fetch_options)
                .unwrap_or_else(|_| Vec::new());
            let html = build_home_html(category.as_deref(), &cards);
            text_page(url, html)
        }
        YoutubeRoute::Search { query } => {
            let cards: Vec<YtVideoCard> = if query.trim().is_empty() {
                Vec::new()
            } else {
                resolve_search(&query, fetch_options).unwrap_or_default()
            };
            let html = build_search_html(&query, &cards);
            text_page(url, html)
        }
        YoutubeRoute::Channel { path } => match resolve_channel(&path, fetch_options) {
            Ok(chan) => text_page(url, build_channel_html(&chan)),
            Err(err) => text_page(url, build_error_html(&url.as_str(), &err.to_string())),
        },
        YoutubeRoute::Watch {
            video_id,
            start_secs,
            quality,
        } => resolve_watch_page(
            url,
            &video_id,
            start_secs,
            quality.unwrap_or(480),
            fetch_options,
        ),
        YoutubeRoute::Shorts { video_id } => {
            resolve_watch_page(url, &video_id, 0, 480, fetch_options)
        }
    }
}

fn resolve_watch_page(
    url: &Url,
    video_id: &str,
    start_secs: u64,
    target_height: u32,
    fetch_options: &FetchOptions,
) -> ResolvedYoutubePage {
    let (player_res, next_res) = std::thread::scope(|scope| {
        let h1 = scope.spawn(|| resolve_player_best(video_id, fetch_options));
        let h2 = scope.spawn(|| resolve_watch_next(video_id, fetch_options));
        (
            h1.join()
                .unwrap_or(Err(megi_net::YoutubeError::NoUsableFormat)),
            h2.join().unwrap_or_else(|_| Ok(YtWatchMeta::default())),
        )
    });

    let player = match player_res {
        Ok(p) => p,
        Err(err) => {
            return text_page(url, build_error_html(&url.as_str(), &err.to_string()));
        }
    };

    let mut meta = next_res.unwrap_or_default();
    let details = player.video_details();
    if meta.title.is_empty() {
        meta.title.clone_from(&details.title);
    }
    if meta.channel.is_empty() {
        meta.channel.clone_from(&details.author);
    }
    if meta.description.is_empty() {
        meta.description.clone_from(&details.short_description);
    }
    if meta.views_text.is_empty() && !details.view_count.is_empty() {
        meta.views_text = format!("{} views", details.view_count);
    }

    let qualities = player.available_qualities();
    let selected = match player.select_quality(target_height) {
        Ok(q) => q,
        Err(err) => {
            return text_page(url, build_error_html(&url.as_str(), &err.to_string()));
        }
    };

    let stream_qualities: Vec<StreamQualityOption> = qualities
        .iter()
        .map(|q| StreamQualityOption {
            label: q.label.clone(),
            height: q.height,
            fps: q.fps,
            video_url: q.video_url.clone(),
            audio_url: q.audio_url.clone(),
        })
        .collect();
    let active_quality_index = stream_qualities
        .iter()
        .position(|q| q.height == selected.height)
        .unwrap_or(0);

    let html = build_watch_html(video_id, &meta, &qualities, selected.height, start_secs);
    let initial_frame = grab_initial_frame(&selected.video_url, start_secs as f64);

    let stream = StreamingMediaSource {
        video_url: selected.video_url,
        audio_url: selected.audio_url,
        duration_secs: details.length_seconds as f64,
        start_secs: start_secs as f64,
        width: 740,
        height: 416,
        fps: f64::from(selected.fps.clamp(15, 60)),
        qualities: stream_qualities,
        active_quality_index,
    };

    ResolvedYoutubePage {
        url: url.clone(),
        html_bytes: html.into_bytes(),
        stream: Some(stream),
        initial_frame,
    }
}

fn grab_initial_frame(video_url: &str, start_secs: f64) -> Option<RenderedVideoFrame> {
    if !external::available() {
        return None;
    }
    let cfg = StreamMediaConfig {
        video_source: video_url.to_owned(),
        audio_source: None,
        start_secs,
        target_width: 740,
        target_height: 416,
        fps: 25.0,
        user_agent: None,
    };
    let mut session = StreamMediaSession::start(cfg).ok()?;
    let frame = session.recv_frame_timeout(Duration::from_millis(1800))?;
    session.stop();
    Some(RenderedVideoFrame {
        pts_secs: frame.pts_secs,
        width: frame.width,
        height: frame.height,
        rgba: Arc::from(frame.rgba),
    })
}

fn is_mostly_black(frame: &RenderedVideoFrame) -> bool {
    if frame.rgba.len() < 4 {
        return true;
    }
    let step = (frame.rgba.len() / 4 / 64).max(1) * 4;
    let mut non_black = 0usize;
    let mut sampled = 0usize;
    for px in frame.rgba.chunks(step) {
        sampled += 1;
        if px.len() >= 3 && (px[0] > 18 || px[1] > 18 || px[2] > 18) {
            non_black += 1;
        }
    }
    sampled > 0 && non_black * 10 < sampled
}

fn find_video_element_id(doc: &megi_core::Document) -> Option<NodeId> {
    doc.get_element_by_id("megi-yt-player").or_else(|| {
        doc.descendants(doc.root()).find(|&id| {
            doc.node(id)
                .as_element()
                .is_some_and(|el| el.local_name == "video")
        })
    })
}

fn paint_preview_frame_onto(
    pixmap: &mut megi_raster::Pixmap,
    rect_x: u32,
    rect_y: u32,
    rect_w: u32,
    rect_h: u32,
    frame: &RenderedVideoFrame,
    duration_secs: f64,
) {
    if frame.width == 0 || frame.height == 0 || rect_w == 0 || rect_h == 0 {
        return;
    }
    let dst_w = pixmap.width;
    let dst_h = pixmap.height;
    let x1 = rect_x.saturating_add(rect_w).min(dst_w);
    let y1 = rect_y.saturating_add(rect_h).min(dst_h);
    let mut overlay = vec![0u8; (rect_w as usize) * (rect_h as usize) * 4];
    for ry in 0..rect_h {
        let sy = (ry as usize * frame.height as usize) / rect_h as usize;
        for rx in 0..rect_w {
            let sx = (rx as usize * frame.width as usize) / rect_w as usize;
            let si = (sy * frame.width as usize + sx) * 4;
            let di = (ry as usize * rect_w as usize + rx as usize) * 4;
            if let Some(px) = frame.rgba.get(si..si + 4) {
                overlay[di..di + 4].copy_from_slice(px);
            }
        }
    }
    let progress = if duration_secs > 0.0 {
        (frame.pts_secs / duration_secs).clamp(0.0, 1.0)
    } else {
        0.0
    };
    draw_controls_bar(&mut overlay, rect_w, rect_h, progress, false);

    for dy in rect_y..y1 {
        let ry = (dy - rect_y) as usize;
        for dx in rect_x..x1 {
            let rx = (dx - rect_x) as usize;
            let si = (ry * rect_w as usize + rx) * 4;
            let di = dy as usize * dst_w as usize + dx as usize;
            if let (Some(px), Some(dst)) = (overlay.get(si..si + 4), pixmap.pixels.get_mut(di)) {
                *dst = megi_display::Color::new(px[0], px[1], px[2], 255);
            }
        }
    }
}

fn text_page(url: &Url, html: String) -> ResolvedYoutubePage {
    ResolvedYoutubePage {
        url: url.clone(),
        html_bytes: html.into_bytes(),
        stream: None,
        initial_frame: None,
    }
}

fn lookup_cached(key: &str) -> Option<ResolvedYoutubePage> {
    let mut map = cache().lock().ok()?;
    if let Some(entry) = map.get(key) {
        if entry.stored_at.elapsed() <= CACHE_TTL {
            return Some(entry.page.clone());
        }
        map.remove(key);
    }
    None
}

fn store_cached(key: String, page: ResolvedYoutubePage) {
    let Ok(mut map) = cache().lock() else {
        return;
    };
    if map.len() >= CACHE_CAPACITY {
        map.clear();
    }
    map.insert(
        key,
        CachedEntry {
            stored_at: Instant::now(),
            page,
        },
    );
}
