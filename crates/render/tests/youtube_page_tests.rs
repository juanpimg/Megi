//! Offline TDD tests for fast YouTube HTML generation and StreamingMediaSource tracks.

use megi_net::youtube::{QualityStream, YtChannelPage, YtVideoCard, YtWatchMeta};
use megi_render::youtube::html::{
    build_channel_html, build_error_html, build_home_html, build_search_html, build_watch_html,
    escape_html,
};
use megi_render::{
    RenderOptions, RenderOutput, ScriptingMode, StreamQualityOption, StreamingMediaSource,
    Viewport, render_url,
};

fn sample_card(id: &str, title: &str) -> YtVideoCard {
    YtVideoCard {
        video_id: id.to_owned(),
        title: title.to_owned(),
        channel: "Megi <Dev> & Test".to_owned(),
        channel_url: "/@megi".to_owned(),
        thumbnail_url: String::new(),
        duration_text: "4:12".to_owned(),
        views_text: "12K views".to_owned(),
        published_text: "1 day ago".to_owned(),
    }
}

#[test]
fn html_escapes_untrusted_text_in_cards_and_watch_pages() {
    assert_eq!(
        escape_html(r#"<script>alert("x&'")</script>"#),
        "&lt;script&gt;alert(&quot;x&amp;&#39;&quot;)&lt;/script&gt;"
    );

    let card = sample_card("dQw4w9WgXcQ", "<img onerror=alert(1)>");
    let home = build_home_html(Some("music"), std::slice::from_ref(&card));
    assert!(!home.contains("<img onerror"), "{home}");
    assert!(home.contains("&lt;img onerror=alert(1)&gt;"), "{home}");
    assert!(home.contains("action=\"https://www.youtube.com/results\""));
    assert!(home.contains("href=\"https://www.youtube.com/watch?v=dQw4w9WgXcQ\""));

    let search = build_search_html("rust & \"wasm\"", std::slice::from_ref(&card));
    assert!(search.contains("value=\"rust &amp; &quot;wasm&quot;\""));
    assert!(search.contains("Megi &lt;Dev&gt; &amp; Test"));

    let channel = build_channel_html(&YtChannelPage {
        name: "Channel <One>".to_owned(),
        handle: "@chan".to_owned(),
        subscribers_text: "100K subscribers".to_owned(),
        description: "Desc <script>".to_owned(),
        videos: vec![card.clone()],
    });
    assert!(channel.contains("Channel &lt;One&gt;"));
    assert!(channel.contains("&lt;script&gt;"));

    let err = build_error_html("https://www.youtube.com/watch?v=bad", "Video <blocked>");
    assert!(err.contains("Video &lt;blocked&gt;"));
}

#[test]
fn watch_html_renders_clean_two_column_player_without_inline_js() {
    let meta = YtWatchMeta {
        title: "Rick Astley - Never Gonna Give You Up".to_owned(),
        channel: "Rick Astley".to_owned(),
        channel_url: "/channel/UCuAXFkgsw1L7xaCfnd5JJOw".to_owned(),
        subscribers_text: "4.2M subscribers".to_owned(),
        views_text: "1.8B views".to_owned(),
        date_text: "Oct 25, 2009".to_owned(),
        description: "Official video".to_owned(),
        related: vec![sample_card("yPYZpwSpKmA", "Together Forever")],
    };
    let qualities = vec![
        QualityStream {
            label: "720p".to_owned(),
            height: 720,
            fps: 25,
            video_url: "https://cdn.example/720".to_owned(),
            audio_url: Some("https://cdn.example/audio".to_owned()),
            video_mime: "video/webm".to_owned(),
        },
        QualityStream {
            label: "480p".to_owned(),
            height: 480,
            fps: 25,
            video_url: "https://cdn.example/480".to_owned(),
            audio_url: Some("https://cdn.example/audio".to_owned()),
            video_mime: "video/webm".to_owned(),
        },
    ];

    let html = build_watch_html("dQw4w9WgXcQ", &meta, &qualities, 480, 0);
    assert!(html.contains("<video id=\"megi-yt-player\""));
    assert!(html.contains("href=\"https://www.youtube.com/watch?v=yPYZpwSpKmA\""));
    assert!(html.contains("megi_q=720"));
    assert!(!html.contains("<script"));

    // Verify the generated Watch page renders cleanly in megi-render within viewport!
    let data_url = format!("data:text/html;charset=utf-8,{}", url_encode(&html));
    let out: RenderOutput = render_url(
        &data_url,
        &RenderOptions {
            viewport: Viewport::new(1120, 820).unwrap(),
            no_network: true,
            scripting: ScriptingMode::Disabled,
            ..RenderOptions::default()
        },
    )
    .expect("render watch html");

    assert!(!out.pixmap.pixels.is_empty());
    assert!(
        out.hit_regions.len() >= 5,
        "expected clickable regions in watch page, got {}",
        out.hit_regions.len()
    );

    // Ensure StreamingMediaSource types are publicly constructible from megi_render.
    let src = StreamingMediaSource {
        video_url: qualities[1].video_url.clone(),
        audio_url: qualities[1].audio_url.clone(),
        duration_secs: 213.0,
        start_secs: 0.0,
        width: 854,
        height: 480,
        fps: 25.0,
        qualities: vec![StreamQualityOption {
            label: "480p".to_owned(),
            height: 480,
            fps: 25,
            video_url: qualities[1].video_url.clone(),
            audio_url: qualities[1].audio_url.clone(),
        }],
        active_quality_index: 0,
    };
    assert_eq!(src.qualities[0].label, "480p");
}

#[test]
fn page_titles_are_escaped_exactly_once() {
    // wrap_page escapes its title/search arguments; callers must pass raw
    // text or titles end up double-escaped (`&amp;quot;`).
    let card = sample_card("dQw4w9WgXcQ", "x");
    let search = build_search_html("rust & \"wasm\"", std::slice::from_ref(&card));
    assert!(
        search.contains("<title>rust &amp; &quot;wasm&quot; - YouTube</title>"),
        "{search}"
    );
    assert!(!search.contains("&amp;amp;"), "{search}");
    assert!(!search.contains("&amp;quot;"), "{search}");

    let meta = YtWatchMeta {
        title: "A & B <test>".to_owned(),
        ..YtWatchMeta::default()
    };
    let watch = build_watch_html("dQw4w9WgXcQ", &meta, &[], 480, 0);
    assert!(
        watch.contains("<title>A &amp; B &lt;test&gt; - YouTube</title>"),
        "{watch}"
    );
    assert!(!watch.contains("&amp;amp;"), "{watch}");
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}
