//! Pure parsing of Innertube `player` JSON and watch-page HTML.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::error::YoutubeError;
use super::types::{Format, FormatPreference, QualityStream, VideoDetails};

#[derive(Default, Deserialize)]
struct WirePlayability {
    #[serde(default)]
    status: String,
    #[serde(default)]
    reason: String,
}

#[derive(Default, Deserialize)]
struct WireStreaming {
    #[serde(default)]
    formats: Vec<Format>,
    #[serde(default, rename = "adaptiveFormats")]
    adaptive_formats: Vec<Format>,
}

/// Parsed Innertube `player` response.
#[derive(Deserialize)]
pub struct PlayerResponse {
    #[serde(default, rename = "playabilityStatus")]
    playability: WirePlayability,
    #[serde(default, rename = "videoDetails")]
    details: VideoDetails,
    #[serde(default, rename = "streamingData")]
    streaming: WireStreaming,
}

impl PlayerResponse {
    /// Raw `playabilityStatus.status` (`OK`, `LOGIN_REQUIRED`, ...).
    pub fn status(&self) -> &str {
        &self.playability.status
    }

    pub fn video_details(&self) -> &VideoDetails {
        &self.details
    }

    /// Muxed formats (`formats`).
    pub fn progressive_formats(&self) -> &[Format] {
        &self.streaming.formats
    }

    /// Standalone video/audio formats (`adaptiveFormats`).
    pub fn adaptive_formats(&self) -> &[Format] {
        &self.streaming.adaptive_formats
    }

    /// Returns [`YoutubeError::Unplayable`] unless the status is `OK`.
    pub fn check_playable(&self) -> Result<(), YoutubeError> {
        if self.playability.status == "OK" {
            Ok(())
        } else {
            Err(YoutubeError::Unplayable {
                status: self.playability.status.clone(),
                reason: self.playability.reason.clone(),
            })
        }
    }

    /// Picks the highest-bitrate video and audio format within `pref.max_height`.
    ///
    /// Returns a two-element `[video, audio]` pair when both exist, otherwise a
    /// single muxed format. Mirrors `DashManifest::select_for` semantics.
    pub fn select_formats(&self, pref: &FormatPreference) -> Result<Vec<Format>, YoutubeError> {
        self.check_playable()?;
        let all = self
            .streaming
            .formats
            .iter()
            .chain(self.streaming.adaptive_formats.iter());
        let video =
            best(all.filter(|f| f.is_video() && f.height().unwrap_or(0) <= pref.max_height));
        let audio = best(
            self.streaming
                .adaptive_formats
                .iter()
                .filter(|f| f.is_audio_only()),
        );
        match (video, audio) {
            (Some(v), Some(a)) => Ok(vec![v, a]),
            (Some(v), None) => Ok(vec![v]),
            (None, _) => Err(YoutubeError::NoUsableFormat),
        }
    }

    /// Returns playable streams deduplicated by height, sorted descending (`1080p`, `720p`, ...).
    ///
    /// Prefers VP9 (`video/webm`) or H.264 (`avc1`) over AV1 (`av01`) for fast real-time decode.
    #[must_use]
    pub fn available_qualities(&self) -> Vec<QualityStream> {
        let best_audio_url = self
            .streaming
            .adaptive_formats
            .iter()
            .filter(|f| f.is_audio_only())
            .filter_map(|f| f.resolved_url().ok().map(|url| (audio_rank(f), url)))
            .max_by_key(|(rank, _)| *rank)
            .map(|(_, url)| url);

        let mut by_height: BTreeMap<u32, (u8, QualityStream)> = BTreeMap::new();
        let all = self
            .streaming
            .formats
            .iter()
            .chain(self.streaming.adaptive_formats.iter());
        for fmt in all {
            if !fmt.is_video() {
                continue;
            }
            let Some(height) = fmt.height.filter(|&h| h >= 144) else {
                continue;
            };
            let Ok(video_url) = fmt.resolved_url() else {
                continue;
            };
            let codec_prio = video_codec_priority(&fmt.mime_type);
            let label = if !fmt.quality_label.trim().is_empty() {
                fmt.quality_label.clone()
            } else {
                format!("{height}p")
            };
            let audio_url = if fmt.is_progressive() {
                None
            } else {
                best_audio_url.clone()
            };
            let stream = QualityStream {
                label,
                height,
                fps: fmt.fps.unwrap_or(25),
                video_url,
                audio_url,
                video_mime: fmt.mime_type.clone(),
            };
            let replace = by_height
                .get(&height)
                .is_none_or(|(prev_prio, _)| codec_prio > *prev_prio);
            if replace {
                by_height.insert(height, (codec_prio, stream));
            }
        }
        by_height
            .into_values()
            .rev()
            .map(|(_, stream)| stream)
            .collect()
    }

    /// Selects the quality closest to `target_height` (preferring `<= target_height`).
    pub fn select_quality(&self, target_height: u32) -> Result<QualityStream, YoutubeError> {
        self.check_playable()?;
        let qualities = self.available_qualities();
        if let Some(best) = qualities
            .iter()
            .find(|q| q.height <= target_height)
            .cloned()
        {
            return Ok(best);
        }
        qualities
            .into_iter()
            .last()
            .ok_or(YoutubeError::NoUsableFormat)
    }
}

fn video_codec_priority(mime: &str) -> u8 {
    let lower = mime.to_ascii_lowercase();
    if lower.contains("avc1") || lower.contains("avc3") {
        4
    } else if lower.contains("vp9") || lower.contains("vp09") || lower.contains("vp8") {
        3
    } else if lower.contains("av01") {
        1
    } else {
        2
    }
}

fn audio_rank(fmt: &Format) -> (u8, u64) {
    let lower = fmt.mime_type.to_ascii_lowercase();
    let codec_score = if lower.contains("opus") {
        3
    } else if lower.contains("mp4a") {
        2
    } else {
        1
    };
    (codec_score, fmt.bitrate)
}

fn best<'a>(candidates: impl Iterator<Item = &'a Format>) -> Option<Format> {
    candidates.max_by_key(|f| (f.bitrate, f.itag)).cloned()
}

/// Accepts a bare 11-char id or a `youtu.be`, `watch?v=`, `/embed/`, `/shorts/`,
/// `/live/` or `/v/` URL.
pub fn parse_video_id(input: &str) -> Result<String, YoutubeError> {
    fn valid(s: &str) -> bool {
        s.len() == 11
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    }
    let input = input.trim();
    if valid(input) {
        return Ok(input.to_string());
    }
    if let Some(index) = input.find("youtu.be/") {
        let id = input[index + 9..]
            .split(['?', '#', '/'])
            .next()
            .unwrap_or("");
        if valid(id) {
            return Ok(id.to_string());
        }
    }
    if let Some(index) = input.find("watch?") {
        let query = input[index + 6..].split('#').next().unwrap_or("");
        for pair in query.split('&') {
            if let Some(value) = pair.strip_prefix("v=") {
                let id = crate::url::percent_decode(value);
                if valid(&id) {
                    return Ok(id);
                }
            }
        }
    }
    for prefix in ["/embed/", "/shorts/", "/live/", "/v/"] {
        if let Some(index) = input.find(prefix) {
            let id = input[index + prefix.len()..]
                .split(['?', '#', '/'])
                .next()
                .unwrap_or("");
            if valid(id) {
                return Ok(id.to_string());
            }
        }
    }
    Err(YoutubeError::InvalidVideoId(input.to_string()))
}

/// Parses a raw Innertube `player` response JSON body.
pub fn parse_player_response(json: &str) -> Result<PlayerResponse, YoutubeError> {
    serde_json::from_str(json).map_err(|e| YoutubeError::Json(e.to_string()))
}

/// Extracts `ytInitialPlayerResponse` from a watch-page HTML string using a
/// string-aware balanced-brace scan (no HTML parser dependency).
pub fn extract_player_response_from_html(html: &str) -> Result<PlayerResponse, YoutubeError> {
    const MARKER: &str = "ytInitialPlayerResponse";
    let marker = html
        .find(MARKER)
        .ok_or(YoutubeError::MissingPlayerResponse)?;
    let rest = &html[marker + MARKER.len()..];
    let brace = rest.find('{').ok_or(YoutubeError::MissingPlayerResponse)?;
    let begin = marker + MARKER.len() + brace;
    let bytes = html.as_bytes();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut end = None;
    for (index, &byte) in bytes.iter().enumerate().skip(begin) {
        match byte {
            b'"' if !escaped => in_string = !in_string,
            b'\\' if in_string && !escaped => escaped = true,
            _ => escaped = false,
        }
        if in_string {
            continue;
        }
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(index + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let end = end.ok_or(YoutubeError::MissingPlayerResponse)?;
    parse_player_response(&html[begin..end])
}
