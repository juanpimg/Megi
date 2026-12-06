//! Live Innertube `POST /youtubei/v1/{player,search,next,browse}` calls.

use serde_json::Value;

use crate::http::{self, FetchOptions};
use crate::url::Url;

use super::browse::{
    YtChannelPage, YtVideoCard, YtWatchMeta, extract_initial_data_from_html, parse_channel_page,
    parse_video_cards, parse_watch_meta,
};
use super::error::YoutubeError;
use super::parse::{PlayerResponse, parse_player_response, parse_video_id};
use super::types::YtClientProfile;

/// Public Innertube key shipped in YouTube's web client (not a secret).
const INNERTUBE_KEY: &str = "AIzaSyAO_FJ2SlqU8Q4STEHLGCilw_Y9_11qcW8";
const INNERTUBE_BASE: &str = "https://www.youtube.com/youtubei/v1";
const WEB_CLIENT_VERSION: &str = "2.20250101.00.00";
const WEB_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Calls Innertube `POST /youtubei/v1/player` and parses the response.
pub fn resolve_player(
    video_id: &str,
    profile: YtClientProfile,
    options: &FetchOptions,
) -> Result<PlayerResponse, YoutubeError> {
    let id = parse_video_id(video_id)?;
    let url = Url::parse(&format!(
        "{INNERTUBE_BASE}/player?key={INNERTUBE_KEY}&prettyPrint=false"
    ))
    .map_err(|e| YoutubeError::InvalidUrl(e.to_string()))?;
    let body = serde_json::json!({
        "context": {
            "client": {
                "clientName": profile.client_name(),
                "clientVersion": profile.client_version(),
                "hl": "en",
                "gl": "US"
            }
        },
        "videoId": id,
        "contentCheckOk": true,
        "racyCheckOk": true
    })
    .to_string();
    let client_id = profile.client_id().to_string();
    let headers = [
        ("Content-Type", "application/json"),
        ("X-YouTube-Client-Name", client_id.as_str()),
        ("X-YouTube-Client-Version", profile.client_version()),
        ("Origin", "https://www.youtube.com"),
    ];
    let mut options = options.clone();
    options.user_agent = profile.user_agent().to_string();
    let response = http::fetch_with_method(&url, &options, "POST", &headers, Some(body.as_bytes()))
        .map_err(|e| YoutubeError::Http(e.to_string()))?;
    if !response.is_success() {
        return Err(YoutubeError::BadStatus {
            status: response.status,
            reason: response.reason.clone(),
        });
    }
    let text =
        std::str::from_utf8(&response.body).map_err(|e| YoutubeError::Json(e.to_string()))?;
    parse_player_response(text)
}

/// Cascades across direct-URL Innertube profiles (`Visionos` -> `Android` -> `Ios`)
/// and returns the first playable [`PlayerResponse`] with usable stream qualities.
pub fn resolve_player_best(
    video_id: &str,
    options: &FetchOptions,
) -> Result<PlayerResponse, YoutubeError> {
    let mut last_err = YoutubeError::NoUsableFormat;
    for profile in [
        YtClientProfile::Visionos,
        YtClientProfile::Android,
        YtClientProfile::Ios,
    ] {
        match resolve_player(video_id, profile, options) {
            Ok(resp) => {
                if let Err(err) = resp.check_playable() {
                    last_err = err;
                    continue;
                }
                if !resp.available_qualities().is_empty() {
                    return Ok(resp);
                }
                last_err = YoutubeError::NoUsableFormat;
            }
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}

/// Searches YouTube videos via Innertube `POST /youtubei/v1/search`.
pub fn resolve_search(
    query: &str,
    options: &FetchOptions,
) -> Result<Vec<YtVideoCard>, YoutubeError> {
    let payload = serde_json::json!({ "query": query });
    let json = post_web_innertube("search", payload, options)?;
    Ok(parse_video_cards(&json, 24))
}

/// Fetches watch metadata and related video cards via Innertube `POST /youtubei/v1/next`.
pub fn resolve_watch_next(
    video_id: &str,
    options: &FetchOptions,
) -> Result<YtWatchMeta, YoutubeError> {
    let id = parse_video_id(video_id)?;
    let payload = serde_json::json!({ "videoId": id });
    let json = post_web_innertube("next", payload, options)?;
    Ok(parse_watch_meta(&json, 18))
}

/// Fetches a Home / category feed via Innertube `browse` with search fallback.
pub fn resolve_home_feed(
    category: Option<&str>,
    options: &FetchOptions,
) -> Result<Vec<YtVideoCard>, YoutubeError> {
    let cat = category.unwrap_or("all").trim().to_ascii_lowercase();
    let (browse_id, fallback_query) = match cat.as_str() {
        "music" => (Some("UC-9-kyTW8ZkZNDHQJ6FgpwQ"), "music official video"),
        "gaming" => (Some("UCOpNcN46UbXVtpKMrmU4Abg"), "gaming highlights"),
        "news" => (Some("UCYfdidRxbB8Qhf0Nx7ioOYw"), "world news today"),
        "sports" => (Some("UCEgdi0XIXXZ-qJOFPf4JSKw"), "sports highlights"),
        "tech" => (None, "technology programming software"),
        "science" => (None, "science documentary space physics"),
        _ => (Some("UC-9-kyTW8ZkZNDHQJ6FgpwQ"), "popular music videos"),
    };
    if let Some(id) = browse_id
        && let Ok(json) =
            post_web_innertube("browse", serde_json::json!({ "browseId": id }), options)
    {
        let cards = parse_video_cards(&json, 24);
        if !cards.is_empty() {
            return Ok(cards);
        }
    }
    resolve_search(fallback_query, options)
}

/// Fetches channel uploads from `/channel/UC...`, `/@handle`, `/c/...`, or `/user/...`.
pub fn resolve_channel(path: &str, options: &FetchOptions) -> Result<YtChannelPage, YoutubeError> {
    let trimmed = path.trim();
    if let Some(rest) = trimmed.strip_prefix("/channel/") {
        let id = rest.split(['/', '?', '#']).next().unwrap_or("");
        if !id.is_empty() {
            let payload = serde_json::json!({
                "browseId": id,
                "params": "EgZ2aWRlb3PyBgQKAjoA"
            });
            if let Ok(json) = post_web_innertube("browse", payload, options) {
                let page = parse_channel_page(&json, 24);
                if !page.videos.is_empty() || !page.name.is_empty() {
                    return Ok(page);
                }
            }
        }
    }
    let url_str = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_owned()
    } else {
        format!(
            "https://www.youtube.com/{}",
            trimmed.trim_start_matches('/')
        )
    };
    let url = Url::parse(&url_str).map_err(|e| YoutubeError::InvalidUrl(e.to_string()))?;
    let mut opts = options.clone();
    opts.user_agent = WEB_UA.to_owned();
    let resp = http::fetch(&url, &opts).map_err(|e| YoutubeError::Http(e.to_string()))?;
    if !resp.is_success() {
        return Err(YoutubeError::BadStatus {
            status: resp.status,
            reason: resp.reason,
        });
    }
    let html = String::from_utf8_lossy(&resp.body);
    let data = extract_initial_data_from_html(&html)?;
    Ok(parse_channel_page(&data, 24))
}

fn post_web_innertube(
    endpoint: &str,
    extra: Value,
    options: &FetchOptions,
) -> Result<Value, YoutubeError> {
    let url = Url::parse(&format!(
        "{INNERTUBE_BASE}/{endpoint}?key={INNERTUBE_KEY}&prettyPrint=false"
    ))
    .map_err(|e| YoutubeError::InvalidUrl(e.to_string()))?;
    let mut body_map = serde_json::Map::new();
    body_map.insert(
        "context".to_owned(),
        serde_json::json!({
            "client": {
                "clientName": "WEB",
                "clientVersion": WEB_CLIENT_VERSION,
                "hl": "en",
                "gl": "US"
            }
        }),
    );
    if let Some(obj) = extra.as_object() {
        for (k, v) in obj {
            body_map.insert(k.clone(), v.clone());
        }
    }
    let body = Value::Object(body_map).to_string();
    let headers = [
        ("Content-Type", "application/json"),
        ("X-YouTube-Client-Name", "1"),
        ("X-YouTube-Client-Version", WEB_CLIENT_VERSION),
        ("Origin", "https://www.youtube.com"),
    ];
    let mut opts = options.clone();
    opts.user_agent = WEB_UA.to_owned();
    let response = http::fetch_with_method(&url, &opts, "POST", &headers, Some(body.as_bytes()))
        .map_err(|e| YoutubeError::Http(e.to_string()))?;
    if !response.is_success() {
        return Err(YoutubeError::BadStatus {
            status: response.status,
            reason: response.reason,
        });
    }
    serde_json::from_slice(&response.body).map_err(|e| YoutubeError::Json(e.to_string()))
}
