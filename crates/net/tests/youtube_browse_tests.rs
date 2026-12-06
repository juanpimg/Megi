//! Offline TDD tests for YouTube route parsing, format quality selection,
//! and Innertube/ytInitialData card extraction.

use megi_net::Url;
use megi_net::youtube::{
    YoutubeRoute, extract_initial_data_from_html, parse_player_response, parse_start_seconds,
    parse_video_cards, parse_watch_meta, parse_youtube_route,
};

const PLAYER_FIXTURE: &str =
    include_str!("../../../tests/fixtures/net/youtube/player_response.json");

#[test]
fn parses_all_youtube_url_routes_and_rejects_other_origins() {
    let home = Url::parse("https://www.youtube.com/").unwrap();
    assert_eq!(
        parse_youtube_route(&home),
        Some(YoutubeRoute::Home { category: None })
    );

    let cat = Url::parse("https://www.youtube.com/?megi_cat=music").unwrap();
    assert_eq!(
        parse_youtube_route(&cat),
        Some(YoutubeRoute::Home {
            category: Some("music".to_owned())
        })
    );

    let search = Url::parse("https://www.youtube.com/results?search_query=rust+browser").unwrap();
    assert_eq!(
        parse_youtube_route(&search),
        Some(YoutubeRoute::Search {
            query: "rust browser".to_owned()
        })
    );

    let watch =
        Url::parse("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1m30s&megi_q=480").unwrap();
    assert_eq!(
        parse_youtube_route(&watch),
        Some(YoutubeRoute::Watch {
            video_id: "dQw4w9WgXcQ".to_owned(),
            start_secs: 90,
            quality: Some(480),
        })
    );

    let short_link = Url::parse("https://youtu.be/dQw4w9WgXcQ?t=45").unwrap();
    assert_eq!(
        parse_youtube_route(&short_link),
        Some(YoutubeRoute::Watch {
            video_id: "dQw4w9WgXcQ".to_owned(),
            start_secs: 45,
            quality: None,
        })
    );

    let shorts = Url::parse("https://www.youtube.com/shorts/dQw4w9WgXcQ").unwrap();
    assert_eq!(
        parse_youtube_route(&shorts),
        Some(YoutubeRoute::Shorts {
            video_id: "dQw4w9WgXcQ".to_owned()
        })
    );

    let channel = Url::parse("https://www.youtube.com/@RickAstleyYT").unwrap();
    assert_eq!(
        parse_youtube_route(&channel),
        Some(YoutubeRoute::Channel {
            path: "/@RickAstleyYT".to_owned()
        })
    );

    let non_yt = Url::parse("https://example.com/watch?v=dQw4w9WgXcQ").unwrap();
    assert_eq!(parse_youtube_route(&non_yt), None);
}

#[test]
fn parses_youtube_start_time_expressions() {
    assert_eq!(parse_start_seconds("42"), 42);
    assert_eq!(parse_start_seconds("42s"), 42);
    assert_eq!(parse_start_seconds("2m15s"), 135);
    assert_eq!(parse_start_seconds("1h2m3s"), 3723);
    assert_eq!(parse_start_seconds("invalid"), 0);
}

#[test]
fn extracts_cards_from_video_renderer_and_lockup_view_model() {
    let html = r#"<html><script>var ytInitialData = {
      "contents": {
        "videoRenderer": {
          "videoId": "Lb2X_uQHENs",
          "thumbnail": {"thumbnails": [{"url": "https://i.ytimg.com/vi/Lb2X_uQHENs/hqdefault.jpg"}]},
          "title": {"runs": [{"text": "C vs Rust"}]},
          "longBylineText": {"runs": [{"text": "Thom Code", "navigationEndpoint": {"commandMetadata": {"webCommandMetadata": {"url": "/@thomcode"}}}}]},
          "lengthText": {"simpleText": "20:10"},
          "shortViewCountText": {"simpleText": "120K views"},
          "publishedTimeText": {"simpleText": "2 days ago"}
        },
        "lockupViewModel": {
          "contentId": "yPYZpwSpKmA",
          "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
          "contentImage": {
            "thumbnailViewModel": {
              "image": {"sources": [{"url": "https://i.ytimg.com/vi/yPYZpwSpKmA/hqdefault.jpg"}]},
              "overlays": [{"thumbnailBottomOverlayViewModel": {"badges": [{"thumbnailBadgeViewModel": {"text": "3:24"}}]}}]
            }
          },
          "metadata": {
            "lockupMetadataViewModel": {
              "title": {"content": "Together Forever"},
              "metadata": {
                "contentMetadataViewModel": {
                  "metadataRows": [
                    {"metadataParts": [{"text": {"content": "Rick Astley"}}]},
                    {"metadataParts": [{"text": {"content": "500M views"}}, {"text": {"content": "15 years ago"}}]}
                  ]
                }
              }
            }
          }
        }
      }
    };</script></html>"#;

    let data = extract_initial_data_from_html(html).expect("ytInitialData");
    let cards = parse_video_cards(&data, 10);
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].video_id, "Lb2X_uQHENs");
    assert_eq!(cards[0].title, "C vs Rust");
    assert_eq!(cards[0].channel, "Thom Code");
    assert_eq!(cards[0].duration_text, "20:10");
    assert_eq!(cards[1].video_id, "yPYZpwSpKmA");
    assert_eq!(cards[1].title, "Together Forever");
    assert_eq!(cards[1].channel, "Rick Astley");
    assert_eq!(cards[1].duration_text, "3:24");
}

#[test]
fn extracts_watch_meta_primary_secondary_and_related() {
    let json: serde_json::Value = serde_json::from_str(
        r#"{
          "contents": {
            "videoPrimaryInfoRenderer": {
              "title": {"runs": [{"text": "Never Gonna Give You Up"}]},
              "viewCount": {"videoViewCountRenderer": {"viewCount": {"simpleText": "1,844,415,593 views"}}},
              "dateText": {"simpleText": "Oct 25, 2009"}
            },
            "videoSecondaryInfoRenderer": {
              "owner": {"videoOwnerRenderer": {
                "title": {"runs": [{"text": "Rick Astley", "navigationEndpoint": {"commandMetadata": {"webCommandMetadata": {"url": "/channel/UCuAXFkgsw1L7xaCfnd5JJOw"}}}}]},
                "subscriberCountText": {"simpleText": "4.2M subscribers"}
              }},
              "attributedDescription": {"content": "Official 4K video description"}
            },
            "compactVideoRenderer": {
              "videoId": "yPYZpwSpKmA",
              "title": {"simpleText": "Together Forever"},
              "shortBylineText": {"runs": [{"text": "Rick Astley"}]},
              "lengthText": {"simpleText": "3:24"},
              "shortViewCountText": {"simpleText": "250M views"}
            }
          }
        }"#,
    )
    .unwrap();
    let meta = parse_watch_meta(&json, 10);
    assert_eq!(meta.title, "Never Gonna Give You Up");
    assert_eq!(meta.channel, "Rick Astley");
    assert_eq!(meta.subscribers_text, "4.2M subscribers");
    assert_eq!(meta.description, "Official 4K video description");
    assert_eq!(meta.related.len(), 1);
    assert_eq!(meta.related[0].video_id, "yPYZpwSpKmA");
}

#[test]
fn available_qualities_lists_direct_streams_descending() {
    let json = PLAYER_FIXTURE.replacen(
        r#""itag": 247,"#,
        r#""itag": 244, "mimeType": "video/webm; codecs=\"vp9\"", "width": 854, "height": 480, "bitrate": 450000, "qualityLabel": "480p", "fps": 25, "url": "https://rr9.sn.example/videoplayback?itag=244" }, { "itag": 247,"#,
        1,
    );
    let response = parse_player_response(&json).unwrap();
    let qualities = response.available_qualities();
    assert!(qualities.iter().any(|q| q.height == 720), "{qualities:?}");
    assert!(qualities.iter().any(|q| q.height == 480), "{qualities:?}");
    assert_eq!(qualities[0].height, 720);
    assert_eq!(
        qualities[0].audio_url.as_deref(),
        Some("https://rr9.sn.example/videoplayback?itag=251")
    );
    let picked = response.select_quality(480).unwrap();
    assert_eq!(picked.height, 480);
}
