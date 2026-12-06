//! Hit-region extraction and 60 fps active video stepping helpers for the render worker.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use megi_webview::{CursorKind, WebView};

use super::audio::AudioPlayer;
use super::worker::{InteractiveRegion, LinkRegion, NavResult, PAGE_H, PAGE_W};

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

/// Synchronizes queued streaming audio commands and legacy static audio tracks for `tab_id`.
pub(crate) fn sync_tab_audio(
    tab_id: u64,
    web: &mut WebView,
    audio_players: &mut HashMap<u64, AudioPlayer>,
    stop_if_idle: bool,
) {
    let cmds = web.take_audio_commands();
    if !cmds.is_empty() {
        audio_players
            .entry(tab_id)
            .or_default()
            .apply_commands(cmds);
    }
    let tracks = web.take_audio_tracks();
    let already_playing = audio_players
        .get(&tab_id)
        .is_some_and(AudioPlayer::is_playing);
    if !tracks.is_empty() && !already_playing {
        audio_players.entry(tab_id).or_default().play_tracks(tracks);
    } else if stop_if_idle
        && !web.has_video_player()
        && let Some(player) = audio_players.get_mut(&tab_id)
    {
        player.stop();
    }
}

/// Advances playback on every tab with active video layers and pushes updated RGBA + PCM audio.
///
/// Returns `false` if the UI receiver disconnected.
pub(crate) fn step_active_videos(
    views: &mut HashMap<u64, WebView>,
    audio_players: &mut HashMap<u64, AudioPlayer>,
    latest: &Arc<Mutex<HashMap<u64, u64>>>,
    results: &Sender<NavResult>,
    dt_secs: f64,
) -> bool {
    for (&tab_id, web) in views.iter_mut() {
        let updated = web.has_active_video() && web.advance_video(dt_secs);
        sync_tab_audio(tab_id, web, audio_players, false);
        if !updated {
            continue;
        }
        let generation = latest
            .lock()
            .expect("latest mutex poisoned")
            .get(&tab_id)
            .copied()
            .unwrap_or(0);
        let Some(frame_result) = web.with_frame(|frame| NavResult {
            tab_id,
            generation,
            url: None,
            title: None,
            can_back: web.can_back(),
            can_forward: web.can_forward(),
            rgba: Some(frame.pixmap.to_rgba_bytes()),
            width: frame.pixmap.width.max(1),
            height: frame.pixmap.height.max(1),
            links: Vec::new(),
            controls: Vec::new(),
            web_input_focused: web.has_focused_input(),
            has_video: web.has_video_player(),
            reset_scroll: false,
            error: None,
            favicon: None,
            find_matches: Vec::new(),
            download: None,
            dom: Vec::new(),
            content_height: frame.content_height,
            full_page: frame.full_page,
            band: false,
            video_frame: true,
            region_top: 0,
            timeline: None,
            devtools: None,
        }) else {
            let _ = (PAGE_W, PAGE_H);
            continue;
        };
        if results.send(frame_result).is_err() {
            return false;
        }
    }
    true
}
