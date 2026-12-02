//! Free-codec `<video>` / `<audio>` fetching, decoding, JS metadata seeding,
//! and deterministic frame/controls compositing in `megi-render` (M6#6).

use std::collections::HashMap;
use std::sync::Arc;

use megi_core::{Document, ElementData, NodeId};
use megi_image::RgbaImage;
use megi_image::media::{DecodedMedia, MediaLimits, can_play_type, decode_media};
use megi_net::csp::ContentSecurityPolicy;
use megi_net::{ResourceLoader, Scheme, Url};

/// Decoded media container + optional `<video poster>` image for a DOM element.
pub struct LoadedMediaEntry {
    pub decoded: Option<DecodedMedia>,
    pub poster: Option<RgbaImage>,
    #[cfg_attr(not(feature = "js"), allow(dead_code))]
    pub resolved_url: String,
    pub is_audio: bool,
}

/// Decoded media entries keyed by `<video>` or `<audio>` DOM node id.
pub type LoadedMediaMap = HashMap<NodeId, LoadedMediaEntry>;

fn has_media_elements(document: &Document) -> bool {
    document.descendants(document.root()).any(|id| {
        document
            .node(id)
            .as_element()
            .is_some_and(|el| el.local_name == "video" || el.local_name == "audio")
    })
}

fn resolve_media_source(document: &Document, node: NodeId, el: &ElementData) -> String {
    if let Some(src) = el.get_attribute("src")
        && !src.trim().is_empty()
    {
        return src.trim().to_owned();
    }
    for child in document.children(node) {
        let Some(c) = document.node(child).as_element() else {
            continue;
        };
        if c.local_name != "source" {
            continue;
        }
        let Some(src) = c.get_attribute("src") else {
            continue;
        };
        if src.trim().is_empty() {
            continue;
        }
        let mime = c.get_attribute("type").unwrap_or("");
        if mime.trim().is_empty() || !can_play_type(mime).is_empty() {
            return src.trim().to_owned();
        }
    }
    String::new()
}

struct MediaFetch<'a> {
    base_url: &'a Url,
    loader: &'a mut ResourceLoader,
    no_network: bool,
    csp: Option<&'a ContentSecurityPolicy>,
    warnings: &'a mut Vec<String>,
}

fn fetch_bytes(url_str: &str, ctx: &mut MediaFetch<'_>) -> Option<(String, Vec<u8>)> {
    let url = match ctx.base_url.join(url_str) {
        Ok(u) => u,
        Err(err) => {
            ctx.warnings
                .push(format!("skipping media {url_str:?}: invalid URL ({err})"));
            return None;
        }
    };
    if ctx.no_network && matches!(url.scheme(), Scheme::Http | Scheme::Https) {
        ctx.warnings
            .push(format!("skipping media {url} (--no-network is set)"));
        return None;
    }
    let resolved = url.as_str().to_owned();
    let res = ctx
        .loader
        .load_many_checked(&[(&url, false, false)])
        .into_iter()
        .next()?;
    match res {
        Ok(r) => Some((resolved, r.bytes.clone())),
        Err(err) => {
            ctx.warnings.push(format!("skipping media {url}: {err}"));
            None
        }
    }
}

/// Whether `preload` asks the agent not to fetch the resource until playback starts.
///
/// WHATWG HTML §4.8.11.7: `none` means the author does not expect the media to be needed,
/// so the resource is not fetched. The keyword is an ASCII case-insensitive match and
/// surrounding whitespace is ignored; a missing attribute or any other value keeps the
/// eager fetch this engine performs to seed `duration`/`readyState`.
fn preloads_nothing(el: &ElementData) -> bool {
    el.get_attribute("preload")
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("none"))
}

fn decode_single_media_node(
    document: &Document,
    node: NodeId,
    el: &ElementData,
    ctx: &mut MediaFetch<'_>,
) -> Option<LoadedMediaEntry> {
    let is_audio = el.local_name == "audio";
    let src = resolve_media_source(document, node, el);
    let mut resolved_url = String::new();
    let mut decoded = None;
    if !src.is_empty() {
        if preloads_nothing(el) {
            // `preload="none"`: still resolve `currentSrc` so scripts observe the author's
            // URL, but leave the bytes on the server (a podcast MP3 is tens of MB).
            match ctx.base_url.join(&src) {
                Ok(url) => resolved_url = url.as_str().to_owned(),
                Err(err) => ctx
                    .warnings
                    .push(format!("skipping media {src:?}: invalid URL ({err})")),
            }
        } else if let Some((resolved, bytes)) = fetch_bytes(&src, ctx) {
            resolved_url = resolved;
            match decode_media(&bytes, &MediaLimits::default()) {
                Ok(d) => decoded = Some(d),
                Err(err) => ctx
                    .warnings
                    .push(format!("failed to decode media {resolved_url}: {err}")),
            }
        }
    }

    let mut poster = None;
    if !is_audio
        && let Some(poster_src) = el.get_attribute("poster")
        && !poster_src.trim().is_empty()
        && let Ok(poster_url) = ctx.base_url.join(poster_src.trim())
    {
        let csp_ok = ctx
            .csp
            .is_none_or(|p| p.allows_image(&poster_url, ctx.base_url));
        if csp_ok && let Some((_, p_bytes)) = fetch_bytes(poster_src.trim(), ctx) {
            poster = megi_image::decode(&p_bytes).ok();
        }
    }

    if decoded.is_some() || poster.is_some() || !resolved_url.is_empty() {
        Some(LoadedMediaEntry {
            decoded,
            poster,
            resolved_url,
            is_audio,
        })
    } else {
        None
    }
}

/// Scans `document` for `<video>`/`<audio>` elements and decodes free-codec payloads once.
pub(crate) fn load_media_elements(
    document: &Document,
    base_url: &Url,
    loader: &mut ResourceLoader,
    no_network: bool,
    csp: Option<&ContentSecurityPolicy>,
    warnings: &mut Vec<String>,
) -> LoadedMediaMap {
    if !has_media_elements(document) {
        return HashMap::new();
    }
    let mut out = HashMap::new();
    let nodes: Vec<NodeId> = document
        .descendants(document.root())
        .filter(|&id| {
            document
                .node(id)
                .as_element()
                .is_some_and(|el| el.local_name == "video" || el.local_name == "audio")
        })
        .collect();
    let mut ctx = MediaFetch {
        base_url,
        loader,
        no_network,
        csp,
        warnings,
    };
    for id in nodes {
        let Some(el) = document.node(id).as_element().cloned() else {
            continue;
        };
        if let Some(entry) = decode_single_media_node(document, id, &el, &mut ctx) {
            out.insert(id, entry);
        }
    }
    out
}

/// Maps a decoded resource onto `HTMLMediaElement.readyState` (WHATWG HTML §4.8.11.6).
///
/// `HAVE_ENOUGH_DATA` is only reported when frames or PCM samples really exist. A container
/// whose header parsed but whose codec has no decoder here (Ogg/Opus, Ogg/Vorbis) stays at
/// `HAVE_METADATA`, so `buffered` is empty and `play()` rejects instead of pretending.
#[cfg(feature = "js")]
fn decoded_ready_state(dec: &DecodedMedia) -> u16 {
    let has_samples = dec
        .audio
        .as_ref()
        .is_some_and(|audio| !audio.samples.is_empty());
    if !dec.video_frames.is_empty() || has_samples {
        4
    } else if dec.video_codec.is_some() || dec.audio.is_some() {
        1
    } else {
        0
    }
}

/// Converts predecoded media entries into metadata structs seeded into `JsRuntime`.
#[cfg(feature = "js")]
pub(crate) fn build_media_metadata(
    loaded: &LoadedMediaMap,
) -> HashMap<NodeId, megi_js::runtime::MediaMetadata> {
    loaded
        .iter()
        .filter_map(|(&node, entry)| {
            let dec = entry.decoded.as_ref()?;
            Some((
                node,
                megi_js::runtime::MediaMetadata {
                    current_src: entry.resolved_url.clone(),
                    duration: dec.duration_secs,
                    video_width: dec.video_width,
                    video_height: dec.video_height,
                    ready_state: decoded_ready_state(dec),
                    has_audio: dec.audio.is_some(),
                    has_video: dec.video_codec.is_some(),
                },
            ))
        })
        .collect()
}

fn attr_dim(el: &ElementData, name: &str) -> Option<u32> {
    el.get_attribute(name)
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|&n| n > 0 && n <= 4096)
}

fn scale_nearest(src: &RgbaImage, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    for y in 0..dst_h {
        let sy = (y as usize * src.height as usize) / dst_h as usize;
        for x in 0..dst_w {
            let sx = (x as usize * src.width as usize) / dst_w as usize;
            let si = (sy * src.width as usize + sx) * 4;
            let di = (y as usize * dst_w as usize + x as usize) * 4;
            out[di..di + 4].copy_from_slice(&src.data[si..si + 4]);
        }
    }
    out
}

fn fill_rect(buf: &mut [u8], stride_w: u32, x0: u32, y0: u32, w: u32, h: u32, rgba: [u8; 4]) {
    let max_h = (buf.len() / 4) as u32 / stride_w.max(1);
    for y in y0..y0.saturating_add(h).min(max_h) {
        for x in x0..x0.saturating_add(w).min(stride_w) {
            let idx = (y as usize * stride_w as usize + x as usize) * 4;
            buf[idx..idx + 4].copy_from_slice(&rgba);
        }
    }
}

fn draw_controls_bar(buf: &mut [u8], width: u32, height: u32, progress: f64, audio_only: bool) {
    if width < 24 || height < 14 {
        return;
    }
    let bar_h = if audio_only {
        height
    } else {
        (height / 5).clamp(14, 24).min(height)
    };
    let bar_y = height - bar_h;
    fill_rect(buf, width, 0, bar_y, width, bar_h, [24, 28, 36, 235]);
    // Play glyph square
    let g = (bar_h / 2).clamp(6, 10);
    let gx = 8u32;
    let gy = bar_y + (bar_h - g) / 2;
    for row in 0..g {
        let dist = row.abs_diff(g / 2);
        let span = g.saturating_sub(dist * 2).max(1);
        fill_rect(buf, width, gx, gy + row, span, 1, [240, 244, 248, 255]);
    }
    // Scrubber track + progress fill
    let track_x = gx + g + 8;
    let track_w = width.saturating_sub(track_x + 8);
    if track_w >= 8 {
        let track_y = bar_y + bar_h / 2 - 2;
        fill_rect(buf, width, track_x, track_y, track_w, 4, [72, 82, 98, 255]);
        let frac = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fill_w = ((f64::from(track_w) * frac).round() as u32).min(track_w);
        if fill_w > 0 {
            fill_rect(buf, width, track_x, track_y, fill_w, 4, [78, 161, 255, 255]);
        }
    }
}

/// Blits decoded `<video>`/`<audio>` frames and optional `controls` bars into `loaded_images`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn composite_media_elements(
    document: &Document,
    predecoded: &LoadedMediaMap,
    positions: &HashMap<NodeId, f64>,
    base_url: &Url,
    loader: &mut ResourceLoader,
    no_network: bool,
    csp: Option<&ContentSecurityPolicy>,
    loaded_images: &mut crate::images::LoadedImages,
    warnings: &mut Vec<String>,
) {
    if !has_media_elements(document) {
        return;
    }
    let nodes: Vec<NodeId> = document
        .descendants(document.root())
        .filter(|&id| {
            document
                .node(id)
                .as_element()
                .is_some_and(|el| el.local_name == "video" || el.local_name == "audio")
        })
        .collect();

    let mut ctx = MediaFetch {
        base_url,
        loader,
        no_network,
        csp,
        warnings,
    };
    for node in nodes {
        let Some(el) = document.node(node).as_element().cloned() else {
            continue;
        };
        let owned;
        let entry = if let Some(existing) = predecoded.get(&node) {
            existing
        } else if let Some(fresh) = decode_single_media_node(document, node, &el, &mut ctx) {
            owned = fresh;
            &owned
        } else {
            continue;
        };

        let controls = el.get_attribute("controls").is_some();
        let cur_t = positions.get(&node).copied().unwrap_or(0.0);
        let duration = entry
            .decoded
            .as_ref()
            .map(|d| d.duration_secs)
            .unwrap_or(0.0);
        let progress = if duration > 0.0 {
            cur_t / duration
        } else {
            0.0
        };

        if entry.is_audio {
            if !controls {
                continue;
            }
            let w = attr_dim(&el, "width").unwrap_or(300);
            let h = attr_dim(&el, "height").unwrap_or(30);
            let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
            draw_controls_bar(&mut pixels, w, h, progress, true);
            if let Ok(rgba) = RgbaImage::new(w, h, pixels) {
                loaded_images.store.insert(node, Arc::new(rgba));
                loaded_images.sizes.insert(node, (w as f32, h as f32));
            }
            continue;
        }

        let active_frame = entry
            .decoded
            .as_ref()
            .and_then(|d| d.frame_at(cur_t).map(|f| &f.image))
            .or(entry.poster.as_ref());
        let w = attr_dim(&el, "width")
            .or_else(|| {
                entry
                    .decoded
                    .as_ref()
                    .map(|d| d.video_width)
                    .filter(|&v| v > 0)
            })
            .unwrap_or(300);
        let h = attr_dim(&el, "height")
            .or_else(|| {
                entry
                    .decoded
                    .as_ref()
                    .map(|d| d.video_height)
                    .filter(|&v| v > 0)
            })
            .unwrap_or(150);

        let mut pixels = match active_frame {
            Some(img) => scale_nearest(img, w, h),
            None => {
                let mut bg = vec![0u8; (w as usize) * (h as usize) * 4];
                fill_rect(&mut bg, w, 0, 0, w, h, [20, 24, 30, 255]);
                bg
            }
        };
        if controls {
            draw_controls_bar(&mut pixels, w, h, progress, false);
        }
        if let Ok(rgba) = RgbaImage::new(w, h, pixels) {
            loaded_images.store.insert(node, Arc::new(rgba));
            loaded_images.sizes.insert(node, (w as f32, h as f32));
        }
    }
}

#[cfg(all(test, feature = "js"))]
mod tests {
    use super::*;
    use megi_image::media::{AudioCodec, AudioTrack, MediaFormat};

    fn decoded(audio: Option<AudioTrack>) -> DecodedMedia {
        DecodedMedia {
            format: MediaFormat::Wav,
            duration_secs: 0.5,
            video_codec: None,
            video_width: 0,
            video_height: 0,
            video_frames: Vec::new(),
            audio,
        }
    }

    fn entry(decoded: Option<DecodedMedia>) -> LoadedMediaEntry {
        LoadedMediaEntry {
            decoded,
            poster: None,
            resolved_url: "https://example.test/clip".to_owned(),
            is_audio: true,
        }
    }

    fn pcm(samples: Vec<f32>) -> AudioTrack {
        AudioTrack {
            codec: AudioCodec::Pcm,
            sample_rate: 8_000,
            channels: 1,
            duration_secs: 0.5,
            samples,
        }
    }

    #[test]
    fn ready_state_only_reports_data_that_was_decoded() {
        let ids = [
            NodeId::from_index(0),
            NodeId::from_index(1),
            NodeId::from_index(2),
        ];
        let mut loaded = LoadedMediaMap::new();
        loaded.insert(ids[0], entry(Some(decoded(Some(pcm(vec![0.0; 4]))))));
        // Ogg/Opus: the header parsed, but no Opus decoder exists, so there is no PCM at all.
        loaded.insert(
            ids[1],
            entry(Some(decoded(Some(AudioTrack {
                codec: AudioCodec::Opus,
                samples: Vec::new(),
                ..pcm(Vec::new())
            })))),
        );
        loaded.insert(ids[2], entry(None));

        let metadata = build_media_metadata(&loaded);
        // WHATWG HTML §4.8.11.6: HAVE_ENOUGH_DATA needs decoded frames or samples.
        assert_eq!(metadata[&ids[0]].ready_state, 4);
        assert_eq!(metadata[&ids[1]].ready_state, 1);
        // Nothing decoded at all: no metadata is seeded, so `readyState` stays 0.
        assert!(!metadata.contains_key(&ids[2]));
    }
}
