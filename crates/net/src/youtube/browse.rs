//! Pure extraction of YouTube video cards, watch metadata, and channel feeds
//! from Innertube JSON or watch/home HTML `ytInitialData`.

use std::collections::HashSet;

use serde_json::Value;

use super::error::YoutubeError;

/// Summary card for a single video across Home, Search, Channel, and Up-Next lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct YtVideoCard {
    pub video_id: String,
    pub title: String,
    pub channel: String,
    pub channel_url: String,
    pub thumbnail_url: String,
    pub duration_text: String,
    pub views_text: String,
    pub published_text: String,
}

/// Watch-page metadata plus recommended/related video cards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct YtWatchMeta {
    pub title: String,
    pub channel: String,
    pub channel_url: String,
    pub subscribers_text: String,
    pub views_text: String,
    pub date_text: String,
    pub description: String,
    pub related: Vec<YtVideoCard>,
}

/// Channel header summary plus uploaded video cards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct YtChannelPage {
    pub name: String,
    pub handle: String,
    pub subscribers_text: String,
    pub description: String,
    pub videos: Vec<YtVideoCard>,
}

/// Extracts and parses `ytInitialData` JSON from a YouTube HTML document.
///
/// # Errors
/// Returns [`YoutubeError::MissingPlayerResponse`] if no balanced `ytInitialData` JSON object
/// is present, or [`YoutubeError::Json`] if JSON decoding fails.
pub fn extract_initial_data_from_html(html: &str) -> Result<Value, YoutubeError> {
    const MARKERS: &[&str] = &[
        "var ytInitialData",
        "window[\"ytInitialData\"]",
        "ytInitialData",
    ];
    for marker in MARKERS {
        let Some(pos) = html.find(marker) else {
            continue;
        };
        let rest = &html[pos + marker.len()..];
        let Some(eq) = rest.find('=') else {
            continue;
        };
        let after_eq = rest[eq + 1..].trim_start();
        if !after_eq.starts_with('{') {
            continue;
        }
        let offset = html.len() - after_eq.len();
        if let Some(json_slice) = balanced_json_object(html, offset) {
            return serde_json::from_str(json_slice).map_err(|e| YoutubeError::Json(e.to_string()));
        }
    }
    Err(YoutubeError::MissingPlayerResponse)
}

pub(crate) fn balanced_json_object(text: &str, begin: usize) -> Option<&str> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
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
                    return Some(&text[begin..=index]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Extracts up to `max_items` unique video cards from an Innertube / `ytInitialData` tree.
#[must_use]
pub fn parse_video_cards(value: &Value, max_items: usize) -> Vec<YtVideoCard> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    collect_cards(value, max_items, &mut seen, &mut out);
    out
}

/// Extracts title, channel, description, and related videos from a watch/`next` payload.
#[must_use]
pub fn parse_watch_meta(value: &Value, max_related: usize) -> YtWatchMeta {
    let mut meta = YtWatchMeta::default();
    if let Some(primary) = find_key(value, "videoPrimaryInfoRenderer") {
        meta.title = extract_text(&primary["title"]);
        meta.views_text =
            extract_text(&primary["viewCount"]["videoViewCountRenderer"]["viewCount"])
                .or_empty_then(|| {
                    extract_text(&primary["viewCount"]["videoViewCountRenderer"]["shortViewCount"])
                });
        meta.date_text = extract_text(&primary["dateText"]);
    }
    if let Some(secondary) = find_key(value, "videoSecondaryInfoRenderer") {
        let owner = &secondary["owner"]["videoOwnerRenderer"];
        meta.channel = extract_text(&owner["title"]);
        meta.channel_url = owner["title"]["runs"]
            .get(0)
            .and_then(|r| {
                r["navigationEndpoint"]["commandMetadata"]["webCommandMetadata"]["url"].as_str()
            })
            .unwrap_or("")
            .to_owned();
        meta.subscribers_text = extract_text(&owner["subscriberCountText"]);
        meta.description = secondary["attributedDescription"]["content"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| extract_text(&secondary["description"]));
    }
    meta.related = parse_video_cards(value, max_related);
    meta
}

/// Extracts channel title/description and video cards from an Innertube `browse` payload.
#[must_use]
pub fn parse_channel_page(value: &Value, max_videos: usize) -> YtChannelPage {
    let mut page = YtChannelPage::default();
    if let Some(header) = find_key(value, "pageHeaderViewModel") {
        page.name = extract_text(&header["title"]);
        page.description =
            extract_text(&header["description"]["descriptionPreviewViewModel"]["description"]);
        let handle_meta = extract_metadata_rows(&header["metadata"]["contentMetadataViewModel"]);
        if let Some(h) = handle_meta.first() {
            page.handle.clone_from(h);
        }
        if let Some(s) = handle_meta.iter().find(|item| item.contains("sub")) {
            page.subscribers_text.clone_from(s);
        }
    } else if let Some(c4) = find_key(value, "c4TabbedHeaderRenderer") {
        page.name = extract_text(&c4["title"]);
        page.subscribers_text = extract_text(&c4["subscriberCountText"]);
    } else if let Some(meta) = find_key(value, "channelMetadataRenderer") {
        page.name = meta["title"].as_str().unwrap_or("").to_owned();
        page.description = meta["description"].as_str().unwrap_or("").to_owned();
    }
    page.videos = parse_video_cards(value, max_videos);
    page
}

trait OrEmptyExt {
    fn or_empty_then(self, f: impl FnOnce() -> String) -> String;
}

impl OrEmptyExt for String {
    fn or_empty_then(self, f: impl FnOnce() -> String) -> String {
        if self.is_empty() { f() } else { self }
    }
}

fn collect_cards(
    node: &Value,
    max_items: usize,
    seen: &mut HashSet<String>,
    out: &mut Vec<YtVideoCard>,
) {
    if out.len() >= max_items {
        return;
    }
    match node {
        Value::Object(map) => {
            for key in ["videoRenderer", "compactVideoRenderer", "gridVideoRenderer"] {
                if let Some(inner) = map.get(key)
                    && let Some(card) = card_from_legacy_renderer(inner)
                    && seen.insert(card.video_id.clone())
                {
                    out.push(card);
                    if out.len() >= max_items {
                        return;
                    }
                }
            }
            if let Some(inner) = map.get("lockupViewModel")
                && let Some(card) = card_from_lockup(inner)
                && seen.insert(card.video_id.clone())
            {
                out.push(card);
                if out.len() >= max_items {
                    return;
                }
            }
            for v in map.values() {
                collect_cards(v, max_items, seen, out);
                if out.len() >= max_items {
                    return;
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_cards(item, max_items, seen, out);
                if out.len() >= max_items {
                    return;
                }
            }
        }
        _ => {}
    }
}

fn card_from_legacy_renderer(v: &Value) -> Option<YtVideoCard> {
    let video_id = v.get("videoId")?.as_str()?.trim();
    if video_id.is_empty() {
        return None;
    }
    let title = extract_text(&v["title"]);
    if title.is_empty() {
        return None;
    }
    let byline = if !v["longBylineText"].is_null() {
        &v["longBylineText"]
    } else if !v["ownerText"].is_null() {
        &v["ownerText"]
    } else {
        &v["shortBylineText"]
    };
    let channel = extract_text(byline);
    let channel_url = byline["runs"]
        .get(0)
        .and_then(|r| {
            r["navigationEndpoint"]["commandMetadata"]["webCommandMetadata"]["url"].as_str()
        })
        .unwrap_or("")
        .to_owned();
    let thumbnail_url = pick_thumbnail(&v["thumbnail"]["thumbnails"], video_id);
    let duration_text = extract_text(&v["lengthText"]);
    let views_text =
        extract_text(&v["shortViewCountText"]).or_empty_then(|| extract_text(&v["viewCountText"]));
    let published_text = extract_text(&v["publishedTimeText"]);

    Some(YtVideoCard {
        video_id: video_id.to_owned(),
        title,
        channel,
        channel_url,
        thumbnail_url,
        duration_text,
        views_text,
        published_text,
    })
}

fn card_from_lockup(v: &Value) -> Option<YtVideoCard> {
    if v["contentType"].as_str() == Some("LOCKUP_CONTENT_TYPE_PLAYLIST") {
        return None;
    }
    let video_id = v.get("contentId")?.as_str()?.trim();
    if video_id.len() != 11 {
        return None;
    }
    let meta = &v["metadata"]["lockupMetadataViewModel"];
    let title = extract_text(&meta["title"]);
    if title.is_empty() {
        return None;
    }
    let parts = extract_metadata_rows(&meta["metadata"]["contentMetadataViewModel"]);
    let channel = parts.first().cloned().unwrap_or_default();
    let views_text = parts
        .iter()
        .skip(1)
        .find(|p| {
            p.contains("view") || p.contains("watching") || p.chars().any(|c| c.is_ascii_digit())
        })
        .cloned()
        .unwrap_or_default();
    let published_text = parts.get(2).cloned().unwrap_or_default();
    let channel_url = meta["image"]["decoratedAvatarViewModel"]["rendererContext"]["commandContext"]
        ["onTap"]["innertubeCommand"]["commandMetadata"]["webCommandMetadata"]["url"]
        .as_str()
        .unwrap_or("")
        .to_owned();

    let thumb_vm = &v["contentImage"]["thumbnailViewModel"];
    let thumbnail_url = pick_thumbnail(&thumb_vm["image"]["sources"], video_id);
    let duration_text = thumb_vm["overlays"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|ov| ov["thumbnailBottomOverlayViewModel"]["badges"].as_array())
        .and_then(|b| b.first())
        .and_then(|b| b["thumbnailBadgeViewModel"]["text"].as_str())
        .unwrap_or("")
        .to_owned();

    Some(YtVideoCard {
        video_id: video_id.to_owned(),
        title,
        channel,
        channel_url,
        thumbnail_url,
        duration_text,
        views_text,
        published_text,
    })
}

fn extract_metadata_rows(content_meta: &Value) -> Vec<String> {
    let mut parts = Vec::new();
    if let Some(rows) = content_meta["metadataRows"].as_array() {
        for row in rows {
            if let Some(row_parts) = row["metadataParts"].as_array() {
                for p in row_parts {
                    let s = extract_text(&p["text"]);
                    if !s.is_empty() {
                        parts.push(s);
                    }
                }
            }
        }
    }
    parts
}

fn pick_thumbnail(arr: &Value, video_id: &str) -> String {
    if let Some(items) = arr.as_array()
        && let Some(best) = items.last().and_then(|v| v["url"].as_str())
        && !best.is_empty()
    {
        return if best.starts_with("//") {
            format!("https:{best}")
        } else {
            best.to_owned()
        };
    }
    format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg")
}

fn extract_text(val: &Value) -> String {
    if let Some(s) = val.as_str() {
        return s.trim().to_owned();
    }
    if let Some(s) = val["simpleText"].as_str() {
        return s.trim().to_owned();
    }
    if let Some(s) = val["content"].as_str() {
        return s.trim().to_owned();
    }
    if let Some(runs) = val["runs"].as_array() {
        let mut out = String::new();
        for run in runs {
            if let Some(t) = run["text"].as_str() {
                out.push_str(t);
            }
        }
        return out.trim().to_owned();
    }
    String::new()
}

fn find_key<'a>(node: &'a Value, target: &str) -> Option<&'a Value> {
    match node {
        Value::Object(map) => {
            if let Some(found) = map.get(target) {
                return Some(found);
            }
            for v in map.values() {
                if let Some(found) = find_key(v, target) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(found) = find_key(item, target) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}
