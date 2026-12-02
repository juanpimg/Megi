//! MSE segment decoding provider, post-script merge, and video overlay painting (Task 4).

use megi_image::media::VideoFrame;

#[cfg(feature = "js")]
use crate::media::{LoadedMediaEntry, LoadedMediaMap};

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
