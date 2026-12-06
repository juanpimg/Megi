//! MSE segment decoding provider, post-script merge, and video overlay painting (Task 4).

use std::collections::HashMap;
use std::sync::Arc;

use megi_image::media::VideoFrame;

#[cfg(feature = "js")]
use crate::media::LoadedMediaEntry;
use crate::media::LoadedMediaMap;

/// Single decoded RGBA frame paired with its presentation timestamp.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderedVideoFrame {
    /// Presentation timestamp in seconds.
    pub pts_secs: f64,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Tightly packed RGBA8 pixel buffer (`width * height * 4` bytes).
    pub rgba: Arc<[u8]>,
}

/// Decoded interleaved PCM audio attached to a media element.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderedAudioTrack {
    /// PCM sample rate in Hz.
    pub sample_rate: u32,
    /// Number of interleaved audio channels.
    pub channels: u16,
    /// Effective audio duration in seconds.
    pub duration_secs: f64,
    /// Interleaved normalized `f32` PCM samples.
    pub samples: Arc<[f32]>,
}

/// Single selectable stream quality option for an adaptive/streaming video.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamQualityOption {
    /// Human-readable quality label (`"720p"`, `"480p"`, ...).
    pub label: String,
    /// Vertical resolution in pixels.
    pub height: u32,
    /// Video frame rate.
    pub fps: u32,
    /// Direct video stream URL or path.
    pub video_url: String,
    /// Optional separate adaptive audio stream URL or path.
    pub audio_url: Option<String>,
}

/// Real-time progressive/adaptive streaming source descriptor attached to a `<video>`.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamingMediaSource {
    /// Active video stream URL or path.
    pub video_url: String,
    /// Optional separate audio stream URL or path.
    pub audio_url: Option<String>,
    /// Total media duration in seconds (`0.0` if live or unknown).
    pub duration_secs: f64,
    /// Initial seek start offset in seconds.
    pub start_secs: f64,
    /// Intrinsic video width in pixels.
    pub width: u32,
    /// Intrinsic video height in pixels.
    pub height: u32,
    /// Target playback frame rate in frames per second.
    pub fps: f64,
    /// Available quality options sorted descending by height.
    pub qualities: Vec<StreamQualityOption>,
    /// Index into `qualities` matching `video_url`.
    pub active_quality_index: usize,
}

/// Decoded video/audio media stream bound to its DOM node and layout rectangle.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderedVideoTrack {
    /// Raw `NodeId` of the `<video>` or `<audio>` element.
    pub node_id: u64,
    /// Viewport X coordinate in CSS pixels resolved from layout.
    pub rect_x: u32,
    /// Viewport Y coordinate in CSS pixels resolved from layout.
    pub rect_y: u32,
    /// Viewport width in CSS pixels resolved from layout.
    pub rect_width: u32,
    /// Viewport height in CSS pixels resolved from layout.
    pub rect_height: u32,
    /// Stream duration in seconds.
    pub duration_secs: f64,
    /// Intrinsic video width in pixels (`0` for audio-only).
    pub width: u32,
    /// Intrinsic video height in pixels (`0` for audio-only).
    pub height: u32,
    /// Decoded video frames sorted by presentation timestamp.
    pub frames: Vec<RenderedVideoFrame>,
    /// Optional decoded interleaved PCM audio track.
    pub audio: Option<RenderedAudioTrack>,
    /// Optional real-time streaming source for continuous playback past initial frames.
    pub stream: Option<StreamingMediaSource>,
}

pub(crate) fn mse_frame_at(frames: &[VideoFrame], time_secs: f64) -> Option<&VideoFrame> {
    let idx = frames.partition_point(|f| f.pts_secs <= time_secs);
    if idx == 0 {
        frames.first()
    } else {
        frames.get(idx - 1)
    }
}

pub(crate) fn fill_rect(
    buf: &mut [u8],
    stride_w: u32,
    x0: u32,
    y0: u32,
    w: u32,
    h: u32,
    rgba: [u8; 4],
) {
    let max_h = (buf.len() / 4) as u32 / stride_w.max(1);
    for y in y0..y0.saturating_add(h).min(max_h) {
        for x in x0..x0.saturating_add(w).min(stride_w) {
            let idx = (y as usize * stride_w as usize + x as usize) * 4;
            buf[idx..idx + 4].copy_from_slice(&rgba);
        }
    }
}

pub(crate) fn draw_controls_bar(
    buf: &mut [u8],
    width: u32,
    height: u32,
    progress: f64,
    audio_only: bool,
) {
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
    let g = (bar_h / 2).clamp(6, 10);
    let gx = 8u32;
    let gy = bar_y + (bar_h - g) / 2;
    for row in 0..g {
        let dist = row.abs_diff(g / 2);
        let span = g.saturating_sub(dist * 2).max(1);
        fill_rect(buf, width, gx, gy + row, span, 1, [240, 244, 248, 255]);
    }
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

#[cfg(feature = "js")]
pub(crate) fn build_mse_decode_provider() -> megi_js::MediaDecodeProvider {
    use std::sync::Arc;
    Arc::new(|bytes, _mime| {
        let decoded =
            megi_image::media::decode_media(bytes, &megi_image::media::MediaLimits::default())
                .map_err(|e| e.to_string())?;
        let frames = decoded
            .video_frames
            .into_iter()
            .map(|f| megi_js::MediaFrameView {
                pts_secs: f.pts_secs,
                width: f.image.width,
                height: f.image.height,
                rgba: f.image.data,
            })
            .collect();
        let (sample_rate, channels, pcm) = match decoded.audio {
            Some(audio) => (audio.sample_rate, audio.channels, audio.samples),
            None => (0, 0, Vec::new()),
        };
        Ok(megi_js::DecodedMediaView {
            duration_secs: decoded.duration_secs,
            width: decoded.video_width,
            height: decoded.video_height,
            frames,
            sample_rate,
            channels,
            pcm,
        })
    })
}

#[cfg(feature = "js")]
pub(crate) fn merge_mse_media(mse: &megi_js::MseMediaStore, loaded: &mut LoadedMediaMap) {
    for (node, src) in mse.entries() {
        let frames: Vec<VideoFrame> = src
            .frames
            .iter()
            .filter_map(|f| {
                megi_image::RgbaImage::new(f.width, f.height, f.rgba.clone())
                    .ok()
                    .map(|image| VideoFrame {
                        pts_secs: f.pts_secs,
                        keyframe: true,
                        image,
                    })
            })
            .collect();
        if let Some(entry) = loaded.get_mut(&node) {
            if !frames.is_empty() {
                entry.mse_frames = Some(frames);
            }
            if src.duration_secs > 0.0 {
                entry.mse_duration = src.duration_secs;
            }
            if src.width > 0 {
                entry.mse_width = src.width;
            }
            if src.height > 0 {
                entry.mse_height = src.height;
            }
            if !src.current_src.is_empty() {
                entry.resolved_url = src.current_src.clone();
            }
        } else if !frames.is_empty() || src.duration_secs > 0.0 {
            loaded.insert(
                node,
                LoadedMediaEntry {
                    decoded: None,
                    mse_frames: if frames.is_empty() {
                        None
                    } else {
                        Some(frames)
                    },
                    mse_duration: src.duration_secs,
                    mse_width: src.width,
                    mse_height: src.height,
                    poster: None,
                    resolved_url: src.current_src.clone(),
                    is_audio: false,
                },
            );
        }
    }
}

fn to_rendered_frames(frames: &[VideoFrame]) -> Vec<RenderedVideoFrame> {
    frames
        .iter()
        .map(|f| RenderedVideoFrame {
            pts_secs: f.pts_secs,
            width: f.image.width,
            height: f.image.height,
            rgba: Arc::from(f.image.data.as_slice()),
        })
        .collect()
}

fn generic_stream_source(entry: &crate::media::LoadedMediaEntry) -> Option<StreamingMediaSource> {
    if entry.is_audio || !megi_image::media::external::available() {
        return None;
    }
    let url = entry.resolved_url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("file://")) {
        return None;
    }
    let dec = entry.decoded.as_ref()?;
    if dec.video_width == 0 || dec.video_height == 0 {
        return None;
    }
    let label = format!("{}p", dec.video_height);
    Some(StreamingMediaSource {
        video_url: url.to_owned(),
        audio_url: None,
        duration_secs: dec.duration_secs,
        start_secs: 0.0,
        width: dec.video_width,
        height: dec.video_height,
        fps: 25.0,
        qualities: vec![StreamQualityOption {
            label,
            height: dec.video_height,
            fps: 25,
            video_url: url.to_owned(),
            audio_url: None,
        }],
        active_quality_index: 0,
    })
}

pub(crate) fn collect_predecoded_tracks(loaded: &LoadedMediaMap) -> Vec<RenderedVideoTrack> {
    let mut tracks = Vec::new();
    for (&node, entry) in loaded {
        let frames = if let Some(mse) = &entry.mse_frames {
            to_rendered_frames(mse)
        } else if let Some(dec) = &entry.decoded {
            to_rendered_frames(&dec.video_frames)
        } else {
            Vec::new()
        };
        let audio = entry
            .decoded
            .as_ref()
            .and_then(|dec| dec.audio.as_ref())
            .filter(|a| !a.samples.is_empty() && a.sample_rate > 0 && a.channels > 0)
            .map(|a| RenderedAudioTrack {
                sample_rate: a.sample_rate,
                channels: a.channels,
                duration_secs: a.duration_secs,
                samples: Arc::from(a.samples.as_slice()),
            });
        if frames.is_empty() && audio.is_none() {
            continue;
        }
        let duration_secs = if entry.mse_duration > 0.0 {
            entry.mse_duration
        } else {
            entry.decoded.as_ref().map_or(0.0, |d| d.duration_secs)
        };
        let width = if entry.mse_width > 0 {
            entry.mse_width
        } else {
            entry.decoded.as_ref().map_or(0, |d| d.video_width)
        };
        let height = if entry.mse_height > 0 {
            entry.mse_height
        } else {
            entry.decoded.as_ref().map_or(0, |d| d.video_height)
        };
        tracks.push(RenderedVideoTrack {
            node_id: node.get() as u64,
            rect_x: 0,
            rect_y: 0,
            rect_width: 0,
            rect_height: 0,
            duration_secs,
            width,
            height,
            frames,
            audio,
            stream: generic_stream_source(entry),
        });
    }
    tracks.sort_by_key(|t| t.node_id);
    tracks
}

#[cfg(feature = "js")]
pub(crate) fn merge_mse_tracks(tracks: &mut Vec<RenderedVideoTrack>, mse: &megi_js::MseMediaStore) {
    for (node, src) in mse.entries() {
        let node_u64 = node.get() as u64;
        let has_video = !src.frames.is_empty();
        let has_audio = !src.pcm.is_empty() && src.sample_rate > 0 && src.channels > 0;
        if !has_video && !has_audio {
            continue;
        }
        let audio = has_audio.then(|| RenderedAudioTrack {
            sample_rate: src.sample_rate,
            channels: src.channels,
            duration_secs: src.duration_secs,
            samples: Arc::from(src.pcm.as_slice()),
        });
        if let Some(existing) = tracks.iter_mut().find(|t| t.node_id == node_u64) {
            if existing.frames.is_empty() && has_video {
                existing.frames = src
                    .frames
                    .iter()
                    .map(|f| RenderedVideoFrame {
                        pts_secs: f.pts_secs,
                        width: f.width,
                        height: f.height,
                        rgba: Arc::from(f.rgba.as_slice()),
                    })
                    .collect();
            }
            if existing.duration_secs <= 0.0 && src.duration_secs > 0.0 {
                existing.duration_secs = src.duration_secs;
            }
            if existing.width == 0 && src.width > 0 {
                existing.width = src.width;
            }
            if existing.height == 0 && src.height > 0 {
                existing.height = src.height;
            }
            if audio.is_some() {
                existing.audio = audio;
            }
        } else {
            let frames = src
                .frames
                .iter()
                .map(|f| RenderedVideoFrame {
                    pts_secs: f.pts_secs,
                    width: f.width,
                    height: f.height,
                    rgba: Arc::from(f.rgba.as_slice()),
                })
                .collect();
            tracks.push(RenderedVideoTrack {
                node_id: node_u64,
                rect_x: 0,
                rect_y: 0,
                rect_width: 0,
                rect_height: 0,
                duration_secs: src.duration_secs,
                width: src.width,
                height: src.height,
                frames,
                audio,
                stream: None,
            });
        }
    }
    tracks.sort_by_key(|t| t.node_id);
}

pub(crate) fn finalize_video_tracks(
    layout_root: &megi_layout::LayoutBox,
    band_top: f32,
    tracks: &mut [RenderedVideoTrack],
) {
    if tracks.is_empty() {
        return;
    }
    let mut rects: HashMap<u64, (f32, f32, f32, f32)> = HashMap::new();
    let mut stack = vec![layout_root];
    let mut visited = 0usize;
    while let Some(current) = stack.pop() {
        if visited >= 100_000 {
            break;
        }
        visited += 1;
        if !current.is_pseudo
            && let Some(node_id) = current.node_id()
        {
            let content = current.dimensions.content;
            rects.entry(node_id.get() as u64).or_insert((
                content.x,
                content.y,
                content.width,
                content.height,
            ));
        }
        for child in current.children.iter().rev() {
            stack.push(child);
        }
    }
    for track in tracks {
        if let Some(&(x, y, w, h)) = rects.get(&track.node_id)
            && w > 0.0
            && h > 0.0
        {
            let rel_y = y - band_top;
            track.rect_x = x.max(0.0).round() as u32;
            track.rect_y = rel_y.max(0.0).round() as u32;
            track.rect_width = w.max(0.0).round() as u32;
            track.rect_height = h.max(0.0).round() as u32;
        }
    }
}
