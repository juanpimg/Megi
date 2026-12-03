//! Live Innertube `POST /youtubei/v1/player` call (the only networked piece).

use crate::http::{self, FetchOptions};
use crate::url::Url;

use super::error::YoutubeError;
use super::parse::{PlayerResponse, parse_player_response, parse_video_id};
use super::types::YtClientProfile;

/// Public Innertube key shipped in YouTube's web client (not a secret).
const INNERTUBE_KEY: &str = "AIzaSyAO_FJ2SlqU8Q4STEHLGCilw_Y9_11qcW8";
const PLAYER_ENDPOINT: &str = "https://www.youtube.com/youtubei/v1/player";

/// Calls Innertube `POST /youtubei/v1/player` and parses the response.
///
/// `options` supplies transport limits; the client's own `User-Agent` is used.
/// Client name/version and `Origin` are sent as extra headers (CORS risk, see
/// the design report). No codec claiming or JS evaluation happens here.
pub fn resolve_player(
    video_id: &str,
    profile: YtClientProfile,
    options: &FetchOptions,
) -> Result<PlayerResponse, YoutubeError> {
    let id = parse_video_id(video_id)?;
    let url = Url::parse(&format!(
        "{PLAYER_ENDPOINT}?key={INNERTUBE_KEY}&prettyPrint=false"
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
