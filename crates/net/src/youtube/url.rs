//! Route and query parsing for YouTube URLs.

use crate::url::{Scheme, Url, percent_decode};

use super::parse::parse_video_id;

/// Recognized page route within YouTube (`youtube.com` / `youtu.be`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum YoutubeRoute {
    /// Home feed or category tab (`/` or `/?megi_cat=<cat>`).
    Home { category: Option<String> },
    /// Search results page (`/results?search_query=<query>`).
    Search { query: String },
    /// Standard video watch page (`/watch?v=<id>`, `youtu.be/<id>`, `/embed/<id>`, `/live/<id>`).
    Watch {
        video_id: String,
        start_secs: u64,
        quality: Option<u32>,
    },
    /// YouTube Shorts vertical video (`/shorts/<id>`).
    Shorts { video_id: String },
    /// Channel / handle page (`/@handle`, `/channel/UC...`, `/c/...`, `/user/...`).
    Channel { path: String },
}

/// Returns `true` when `host` belongs to a known YouTube web domain.
#[must_use]
pub fn is_youtube_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtu.be"
    )
}

/// Parses `url` into a structured [`YoutubeRoute`], or `None` for non-YouTube URLs.
#[must_use]
pub fn parse_youtube_route(url: &Url) -> Option<YoutubeRoute> {
    if !matches!(url.scheme(), Scheme::Http | Scheme::Https) {
        return None;
    }
    let host = url.host().to_ascii_lowercase();
    if !is_youtube_host(&host) {
        return None;
    }
    let path = url.path();
    let query = url.query().unwrap_or("");
    let start_secs = query_param(query, "t")
        .or_else(|| query_param(query, "start"))
        .map_or(0, |v| parse_start_seconds(&v));
    let quality = query_param(query, "megi_q")
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|&q| (144..=2160).contains(&q));

    if host == "youtu.be" {
        let candidate = path.trim_start_matches('/').split('/').next().unwrap_or("");
        if let Ok(video_id) = parse_video_id(candidate) {
            return Some(YoutubeRoute::Watch {
                video_id,
                start_secs,
                quality,
            });
        }
        return Some(YoutubeRoute::Home { category: None });
    }

    if path == "/results" {
        let query_text = query_param(query, "search_query").unwrap_or_default();
        return Some(YoutubeRoute::Search { query: query_text });
    }

    if let Some(rest) = path.strip_prefix("/shorts/") {
        let candidate = rest.split(['/', '?', '#']).next().unwrap_or("");
        if let Ok(video_id) = parse_video_id(candidate) {
            return Some(YoutubeRoute::Shorts { video_id });
        }
    }

    if path == "/watch"
        && let Some(raw_id) = query_param(query, "v")
        && let Ok(video_id) = parse_video_id(&raw_id)
    {
        return Some(YoutubeRoute::Watch {
            video_id,
            start_secs,
            quality,
        });
    }

    for prefix in ["/embed/", "/live/", "/v/"] {
        if let Some(rest) = path.strip_prefix(prefix) {
            let candidate = rest.split(['/', '?', '#']).next().unwrap_or("");
            if let Ok(video_id) = parse_video_id(candidate) {
                return Some(YoutubeRoute::Watch {
                    video_id,
                    start_secs,
                    quality,
                });
            }
        }
    }

    if path.starts_with("/@")
        || path.starts_with("/channel/")
        || path.starts_with("/c/")
        || path.starts_with("/user/")
    {
        return Some(YoutubeRoute::Channel {
            path: path.to_owned(),
        });
    }

    let category = query_param(query, "megi_cat").filter(|s| !s.is_empty());
    Some(YoutubeRoute::Home { category })
}

/// Parses YouTube timestamp expressions (`"90"`, `"90s"`, `"1m30s"`, `"1h2m3s"`) into seconds.
#[must_use]
pub fn parse_start_seconds(raw: &str) -> u64 {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return 0;
    }
    if let Ok(plain) = trimmed.trim_end_matches('s').parse::<u64>() {
        return plain;
    }
    let mut total: u64 = 0;
    let mut current: u64 = 0;
    let mut any_unit = false;
    for ch in trimmed.chars() {
        if let Some(d) = ch.to_digit(10) {
            current = current.saturating_mul(10).saturating_add(u64::from(d));
        } else {
            let mult = match ch {
                'h' | 'H' => 3600,
                'm' | 'M' => 60,
                's' | 'S' => 1,
                _ => return 0,
            };
            any_unit = true;
            total = total.saturating_add(current.saturating_mul(mult));
            current = 0;
        }
    }
    if any_unit {
        total.saturating_add(current)
    } else {
        0
    }
}

fn query_param(query: &str, name: &str) -> Option<String> {
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if k == name {
            let plus_decoded = v.replace('+', " ");
            return Some(percent_decode(&plus_decoded));
        }
    }
    None
}
