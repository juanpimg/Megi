//! Zero-relayout 60 fps MSE/video frame stepping and audio track drainage for [`WebView`].

use megi_render::{RenderedAudioTrack, RenderedVideoFrame, RenderedVideoTrack};

use crate::video_layer::{UploadedVideoFrame, VideoLayerCompositor, VideoLayerRect};
use crate::{WebFrame, WebView};

/// Tracks decoded `<video>`/`<audio>` streams and compositor layers for the active [`WebFrame`].
pub(crate) struct MediaPlaybackState {
    compositor: VideoLayerCompositor,
    tracks: Vec<RenderedVideoTrack>,
    current_time_secs: f64,
    last_frame_indices: Vec<Option<usize>>,
    pending_audio: Vec<RenderedAudioTrack>,
}

impl Default for MediaPlaybackState {
    fn default() -> Self {
        Self {
            compositor: VideoLayerCompositor::new(60),
            tracks: Vec::new(),
            current_time_secs: 0.0,
            last_frame_indices: Vec::new(),
            pending_audio: Vec::new(),
        }
    }
}

impl MediaPlaybackState {
    fn sync_tracks(&mut self, tracks: &[RenderedVideoTrack]) {
        self.compositor = VideoLayerCompositor::new(60);
        self.tracks = tracks.to_vec();
        self.current_time_secs = 0.0;
        self.last_frame_indices = vec![None; self.tracks.len()];
        self.pending_audio.clear();

        for (idx, track) in self.tracks.iter().enumerate() {
            if !track.frames.is_empty() && track.rect_width > 0 && track.rect_height > 0 {
                self.compositor.register_layer(
                    track.node_id,
                    VideoLayerRect::new(
                        track.rect_x,
                        track.rect_y,
                        track.rect_width,
                        track.rect_height,
                    ),
                );
                let first = &track.frames[0];
                if let Some(uploaded) = UploadedVideoFrame::new(
                    first.width,
                    first.height,
                    first.pts_secs,
                    first.rgba.to_vec(),
                ) && self.compositor.upload_frame(track.node_id, uploaded)
                {
                    self.last_frame_indices[idx] = Some(0);
                }
            }
            if let Some(audio) = &track.audio {
                self.pending_audio.push(audio.clone());
            }
        }
    }

    fn has_active_video(&self) -> bool {
        self.tracks.iter().any(|t| {
            t.frames.len() > 1
                && t.rect_width > 0
                && t.rect_height > 0
                && (t.duration_secs <= 0.0 || self.current_time_secs < t.duration_secs)
        })
    }
}

fn frame_index_at(frames: &[RenderedVideoFrame], time_secs: f64) -> Option<usize> {
    let idx = frames.partition_point(|f| f.pts_secs <= time_secs);
    if idx == 0 {
        (!frames.is_empty()).then_some(0)
    } else {
        Some(idx - 1)
    }
}

impl WebView {
    /// Commits a newly rendered frame and refreshes decoded media playback state.
    pub(crate) fn commit_frame(&mut self, frame: WebFrame) {
        self.media.sync_tracks(&frame.video_tracks);
        self.frame = Some(frame);
    }

    /// Returns `true` when the active frame has multi-frame video layers still playing.
    #[must_use]
    pub fn has_active_video(&self) -> bool {
        self.media.has_active_video()
    }

    /// Advances playback by `dt_secs` and composites any changed video frame pixels in place.
    ///
    /// Returns `true` when the frame's [`megi_raster::Pixmap`] was updated (zero DOM relayout).
    pub fn advance_video(&mut self, dt_secs: f64) -> bool {
        if !dt_secs.is_finite() || dt_secs <= 0.0 || !self.media.has_active_video() {
            return false;
        }
        let Some(frame) = self.frame.as_mut() else {
            return false;
        };

        let max_duration = self
            .media
            .tracks
            .iter()
            .filter(|t| t.frames.len() > 1 && t.rect_width > 0 && t.rect_height > 0)
            .fold(0.0_f64, |acc, t| acc.max(t.duration_secs));
        let next_time = if max_duration > 0.0 {
            (self.media.current_time_secs + dt_secs).min(max_duration)
        } else {
            self.media.current_time_secs + dt_secs
        };
        self.media.current_time_secs = next_time;

        let mut any_uploaded = false;
        for (idx, track) in self.media.tracks.iter().enumerate() {
            if track.frames.is_empty() || track.rect_width == 0 || track.rect_height == 0 {
                continue;
            }
            let Some(target_idx) = frame_index_at(&track.frames, next_time) else {
                continue;
            };
            if self.media.last_frame_indices.get(idx).copied().flatten() == Some(target_idx) {
                continue;
            }
            let rf = &track.frames[target_idx];
            if let Some(uploaded) =
                UploadedVideoFrame::new(rf.width, rf.height, rf.pts_secs, rf.rgba.to_vec())
                && self.media.compositor.upload_frame(track.node_id, uploaded)
            {
                self.media.last_frame_indices[idx] = Some(target_idx);
                any_uploaded = true;
            }
        }
        if !any_uploaded {
            return false;
        }

        let composited = self.media.compositor.composite_onto(&mut frame.pixmap);
        if composited > 0 {
            frame.png.clear();
            true
        } else {
            false
        }
    }

    /// Drains newly committed PCM audio tracks so the host shell can play them once per load.
    pub fn take_audio_tracks(&mut self) -> Vec<RenderedAudioTrack> {
        std::mem::take(&mut self.media.pending_audio)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::{
        RenderedAudioTrack, RenderedVideoFrame, RenderedVideoTrack, WebView, WebViewOptions,
    };

    #[test]
    fn advance_video_updates_pixmap_in_place_and_drains_audio_once() {
        let mut view = WebView::new(WebViewOptions::new(32, 32).expect("viewport")).expect("view");
        view.load("data:text/html,<div>base</div>").expect("load");
        let mut frame = view.frame.take().expect("frame");
        let frame0_px: Vec<u8> = [200, 10, 10, 255].repeat(16);
        let frame1_px: Vec<u8> = [10, 220, 20, 255].repeat(16);
        frame.video_tracks = vec![RenderedVideoTrack {
            node_id: 7,
            rect_x: 4,
            rect_y: 4,
            rect_width: 4,
            rect_height: 4,
            duration_secs: 1.0,
            width: 4,
            height: 4,
            frames: vec![
                RenderedVideoFrame {
                    pts_secs: 0.0,
                    width: 4,
                    height: 4,
                    rgba: Arc::from(frame0_px),
                },
                RenderedVideoFrame {
                    pts_secs: 0.25,
                    width: 4,
                    height: 4,
                    rgba: Arc::from(frame1_px),
                },
            ],
            audio: Some(RenderedAudioTrack {
                sample_rate: 48_000,
                channels: 2,
                duration_secs: 1.0,
                samples: Arc::from(vec![0.25_f32, -0.25_f32]),
            }),
        }];
        view.commit_frame(frame);

        assert!(view.has_active_video());
        let audio = view.take_audio_tracks();
        assert_eq!(audio.len(), 1);
        assert!(view.take_audio_tracks().is_empty());

        assert!(!view.advance_video(0.10));
        assert!(view.advance_video(0.20));
        view.with_frame(|updated| {
            let px = updated.pixmap.pixel(4, 4);
            assert_eq!((px.r, px.g, px.b, px.a), (10, 220, 20, 255));
            assert!(
                updated.png.is_empty(),
                "stale png must be cleared on video step"
            );
        })
        .expect("frame after advance");
        assert!(!view.advance_video(1.0));
        assert!(!view.has_active_video());
    }
}
