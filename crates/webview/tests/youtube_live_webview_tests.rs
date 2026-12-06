//! Live YouTube end-to-end verification in [`WebView`]:
//! Home feed, Search results, Watch page playback, changing RGBA video frames,
//! real PCM audio commands, pause/resume, seek, mute, and fullscreen toggle.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use megi_image::media::external::available;
use megi_webview::{AudioStreamCommand, KeyOutcome, WebView, WebViewOptions};

#[test]
#[ignore = "live YouTube network + ffmpeg required"]
fn live_youtube_home_search_and_watch_playback_work_end_to_end() {
    if !available() {
        return;
    }

    let mut opts = WebViewOptions::new(1120, 820).expect("viewport");
    opts.full_page = true;
    let mut view = WebView::new(opts).expect("view");

    // 1. Live Home page -> clickable video links + search form.
    let t0 = Instant::now();
    let home = view.load("https://www.youtube.com/").expect("load home");
    assert!(
        t0.elapsed() < Duration::from_secs(15),
        "YouTube Home took too long: {:?}",
        t0.elapsed()
    );
    assert!(
        home.hit_regions.len() >= 10,
        "expected clickable regions on YouTube Home, got {}",
        home.hit_regions.len()
    );

    // 2. Live Search -> clickable /watch?v= results.
    let search = view
        .load("https://www.youtube.com/results?search_query=rust+programming")
        .expect("load search");
    let has_watch_link = search
        .document
        .descendants(search.document.root())
        .any(|id| {
            search
                .document
                .node(id)
                .as_element()
                .and_then(|el| el.get_attribute("href"))
                .is_some_and(|h| h.contains("/watch?v="))
        });
    assert!(has_watch_link, "expected /watch?v= links in search results");

    // 3. Live Watch page -> streaming video + real changing pixels + real audio + controls.
    let t_watch = Instant::now();
    let watch = view
        .load("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        .expect("load watch");
    let watch_load_ms = t_watch.elapsed().as_millis();
    assert!(
        !watch.video_tracks.is_empty(),
        "expected RenderedVideoTrack on live YouTube Watch page"
    );
    let track_rect = (
        watch.video_tracks[0].rect_x,
        watch.video_tracks[0].rect_y,
        watch.video_tracks[0].rect_width,
        watch.video_tracks[0].rect_height,
    );
    assert!(
        track_rect.2 >= 320 && track_rect.3 >= 180,
        "expected visible video box, got {track_rect:?}"
    );
    assert!(view.has_video_player());
    assert!(view.has_active_video());

    // Sample video frames + PCM audio over up to 5 seconds of wall-clock time.
    let sample_x0 = track_rect.0 + 40;
    let sample_y = track_rect.1 + track_rect.3 / 2;
    let mut distinct_rows: HashSet<Vec<u8>> = HashSet::new();
    let mut audio_samples_total = 0usize;
    let mut non_silent_audio = false;

    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline && (distinct_rows.len() < 3 || !non_silent_audio) {
        if view.advance_video(0.05) {
            let row = view
                .with_frame(|f| {
                    let mut out = Vec::with_capacity(240);
                    for x in sample_x0..(sample_x0 + 80) {
                        let px = f.pixmap.pixel(x, sample_y);
                        out.extend_from_slice(&[px.r, px.g, px.b]);
                    }
                    out
                })
                .unwrap();
            distinct_rows.insert(row);
        }
        for cmd in view.take_audio_commands() {
            if let AudioStreamCommand::Samples(s) = cmd {
                audio_samples_total += s.len();
                if s.iter().any(|&v| v.abs() > 0.005) {
                    non_silent_audio = true;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }

    assert!(
        distinct_rows.len() >= 2,
        "expected multiple live changing video frames, got {}",
        distinct_rows.len()
    );
    assert!(
        audio_samples_total > 0 && non_silent_audio,
        "expected real non-silent live YouTube audio PCM (samples={audio_samples_total})"
    );

    // Pause, resume, seek forward, mute, fullscreen + Escape.
    assert_eq!(
        view.key_down(" ", "Space", false, false, false, false)
            .expect("pause"),
        KeyOutcome::Updated
    );
    assert!(!view.has_active_video());
    assert_eq!(
        view.key_down("k", "KeyK", false, false, false, false)
            .expect("resume"),
        KeyOutcome::Updated
    );
    assert!(view.has_active_video());
    assert_eq!(
        view.key_down("l", "KeyL", false, false, false, false)
            .expect("seek"),
        KeyOutcome::Updated
    );
    assert!(
        view.take_audio_commands()
            .iter()
            .any(|c| matches!(c, AudioStreamCommand::Reset { .. }))
    );
    assert_eq!(
        view.key_down("m", "KeyM", false, false, false, false)
            .expect("mute"),
        KeyOutcome::Updated
    );
    assert_eq!(
        view.key_down("f", "KeyF", false, false, false, false)
            .expect("fs"),
        KeyOutcome::Updated
    );
    assert!(view.is_video_fullscreen());
    assert_eq!(
        view.key_down("Escape", "Escape", false, false, false, false)
            .expect("esc"),
        KeyOutcome::Updated
    );
    assert!(!view.is_video_fullscreen());

    eprintln!(
        "LIVE_YOUTUBE_WEBVIEW_OK watch_load_ms={watch_load_ms} distinct_frames={} audio_samples={audio_samples_total}",
        distinct_rows.len()
    );
}
