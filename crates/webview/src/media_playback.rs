//! Zero-relayout 60 fps streaming/MSE video stepping, on-canvas controls,
//! fullscreen management, and audio command/track drainage for [`WebView`].

use megi_display::Color;
use megi_render::{RenderedAudioTrack, RenderedVideoFrame, RenderedVideoTrack};

use crate::media_controls::{draw_video_controls, hit_test_video_controls};
use crate::media_stream::{AudioStreamCommand, LiveStreamController};
use crate::video_layer::{UploadedVideoFrame, VideoLayerCompositor, VideoLayerRect};
use crate::{WebFrame, WebView};

/// Tracks decoded and streaming `<video>`/`<audio>` state for the active [`WebFrame`].
pub(crate) struct MediaPlaybackState {
    compositor: VideoLayerCompositor,
    tracks: Vec<RenderedVideoTrack>,
    current_time_secs: f64,
    last_frame_indices: Vec<Option<usize>>,
    pending_audio: Vec<RenderedAudioTrack>,
    stream: Option<LiveStreamController>,
    stream_rect: Option<VideoLayerRect>,
    saved_fullscreen_bg: Option<(u32, u32, Vec<Color>)>,
}

impl Default for MediaPlaybackState {
    fn default() -> Self {
        Self {
            compositor: VideoLayerCompositor::new(60),
            tracks: Vec::new(),
            current_time_secs: 0.0,
            last_frame_indices: Vec::new(),
            pending_audio: Vec::new(),
            stream: None,
            stream_rect: None,
            saved_fullscreen_bg: None,
        }
    }
}

impl MediaPlaybackState {
    pub(crate) fn stop_streams(&mut self) {
        if let Some(mut stream) = self.stream.take() {
            stream.stop();
        }
    }

    fn sync_tracks(&mut self, tracks: &[RenderedVideoTrack], preserve_matching_stream: bool) {
        if preserve_matching_stream
            && let Some(existing) = self.stream.as_ref()
            && let Some(next_track) = tracks.iter().find(|t| t.stream.is_some())
            && next_track.node_id == existing.node_id
            && next_track.rect_width > 0
            && next_track.rect_height > 0
        {
            let rect = VideoLayerRect::new(
                next_track.rect_x,
                next_track.rect_y,
                next_track.rect_width,
                next_track.rect_height,
            );
            self.compositor.register_layer(next_track.node_id, rect);
            self.stream_rect = Some(rect);
            self.tracks = tracks.to_vec();
            return;
        }

        if let Some(mut old) = self.stream.take() {
            old.stop();
        }

        self.compositor = VideoLayerCompositor::new(60);
        self.tracks = tracks.to_vec();
        self.current_time_secs = 0.0;
        self.last_frame_indices = vec![None; self.tracks.len()];
        self.pending_audio.clear();
        self.stream_rect = None;
        self.saved_fullscreen_bg = None;

        for (idx, track) in self.tracks.iter().enumerate() {
            if track.rect_width > 0 && track.rect_height > 0 {
                let rect = VideoLayerRect::new(
                    track.rect_x,
                    track.rect_y,
                    track.rect_width,
                    track.rect_height,
                );
                self.compositor.register_layer(track.node_id, rect);
                if let Some(first) = track.frames.first()
                    && let Some(uploaded) = UploadedVideoFrame::new(
                        first.width,
                        first.height,
                        first.pts_secs,
                        first.rgba.to_vec(),
                    )
                    && self.compositor.upload_frame(track.node_id, uploaded)
                {
                    self.last_frame_indices[idx] = Some(0);
                }
                if self.stream.is_none()
                    && let Some(source) = &track.stream
                {
                    self.stream = Some(LiveStreamController::new(track.node_id, source.clone()));
                    self.stream_rect = Some(rect);
                }
            }
            if let Some(audio) = &track.audio {
                self.pending_audio.push(audio.clone());
            }
        }
    }

    fn has_active_video(&self) -> bool {
        if let Some(stream) = &self.stream {
            return stream.is_active();
        }
        self.tracks.iter().any(|t| {
            t.frames.len() > 1
                && t.rect_width > 0
                && t.rect_height > 0
                && (t.duration_secs <= 0.0 || self.current_time_secs < t.duration_secs)
        })
    }

    fn active_display_rect(&self, pixmap_w: u32, pixmap_h: u32) -> Option<VideoLayerRect> {
        if self.compositor.is_fullscreen() {
            return Some(VideoLayerRect::new(0, 0, pixmap_w, pixmap_h));
        }
        self.stream_rect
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
    /// Commits a newly rendered frame and refreshes decoded/streaming media state.
    pub(crate) fn commit_frame(&mut self, frame: WebFrame) {
        self.media.sync_tracks(&frame.video_tracks, false);
        self.frame = Some(frame);
    }

    /// Commits a full-page frame while preserving an already running streaming video session.
    pub(crate) fn commit_full_page_frame(&mut self, frame: WebFrame) {
        self.media.sync_tracks(&frame.video_tracks, true);
        self.frame = Some(frame);
    }

    /// Halts any active background media decoding stream before a fresh navigation.
    pub(crate) fn stop_active_streams(&mut self) {
        self.media.stop_streams();
    }

    /// Attaches a streaming/predecoded track onto the currently loaded frame (testing & host API).
    pub fn attach_streaming_video_track(&mut self, track: RenderedVideoTrack) {
        if let Some(frame) = self.frame.as_mut() {
            frame.video_tracks = vec![track];
        }
        let tracks = self
            .frame
            .as_ref()
            .map_or_else(Vec::new, |f| f.video_tracks.clone());
        self.media.sync_tracks(&tracks, false);
    }

    /// Returns `true` when the active frame has multi-frame or streaming video currently playing.
    #[must_use]
    pub fn has_active_video(&self) -> bool {
        self.media.has_active_video()
    }

    /// Returns `true` whenever a streaming video player is attached (even while paused).
    #[must_use]
    pub fn has_video_player(&self) -> bool {
        self.media.stream.is_some()
            || self
                .media
                .tracks
                .iter()
                .any(|t| t.frames.len() > 1 && t.rect_width > 0 && t.rect_height > 0)
    }

    /// Returns `true` when the video player is currently occupying the full viewport.
    #[must_use]
    pub fn is_video_fullscreen(&self) -> bool {
        self.media.compositor.is_fullscreen()
    }

    /// Returns `true` when `(x, y)` in CSS pixels falls inside an interactive video layer.
    #[must_use]
    pub(crate) fn is_point_over_video(&self, x: f32, y: f32) -> bool {
        let Some(frame) = self.frame.as_ref() else {
            return false;
        };
        let Some(rect) = self
            .media
            .active_display_rect(frame.pixmap.width, frame.pixmap.height)
        else {
            return false;
        };
        x >= rect.x() as f32
            && y >= rect.y() as f32
            && x < (rect.x() + rect.width()) as f32
            && y < (rect.y() + rect.height()) as f32
    }

    /// Advances playback by `dt_secs` and composites changed video frames in place.
    pub fn advance_video(&mut self, dt_secs: f64) -> bool {
        if !dt_secs.is_finite() || dt_secs <= 0.0 || !self.media.has_active_video() {
            return false;
        }

        if let Some(stream) = self.media.stream.as_mut() {
            let node_id = stream.node_id;
            let (new_frame, hud_dirty) = stream.tick(dt_secs);
            let mut uploaded = false;
            if let Some(frame_data) = new_frame {
                uploaded = self.media.compositor.upload_frame(node_id, frame_data);
            }
            if !uploaded && !hud_dirty {
                return false;
            }
            return self.redraw_video_overlay();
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

    /// Handles pointer clicks on the video viewport or bottom controls bar.
    pub(crate) fn handle_video_click(&mut self, x: f32, y: f32) -> bool {
        let Some((pixmap_w, pixmap_h)) = self
            .frame
            .as_ref()
            .map(|f| (f.pixmap.width, f.pixmap.height))
        else {
            return false;
        };
        let Some(rect) = self.media.active_display_rect(pixmap_w, pixmap_h) else {
            return false;
        };
        let has_qualities = self
            .media
            .stream
            .as_ref()
            .is_some_and(LiveStreamController::has_multiple_qualities);
        let Some(action) = hit_test_video_controls(rect, x, y, has_qualities) else {
            return false;
        };

        let (uploaded_frame, toggle_fs, node_id) = match self.media.stream.as_mut() {
            Some(stream) => {
                let (frame_up, fs) = stream.apply_action(action);
                (frame_up, fs, Some(stream.node_id))
            }
            None => (None, false, None),
        };
        if let (Some(id), Some(up)) = (node_id, uploaded_frame) {
            self.media.compositor.upload_frame(id, up);
        }
        if toggle_fs {
            self.toggle_video_fullscreen();
        }
        self.redraw_video_overlay();
        true
    }

    /// Handles keyboard shortcuts (`Space`/`K`, `J`/`L`, `ArrowLeft`/`ArrowRight`,
    /// `M`, `F`, `Escape`, `0`..`9`) for the active video player.
    pub(crate) fn handle_video_key(&mut self, key: &str) -> bool {
        let is_fs = self.media.compositor.is_fullscreen();
        let Some(stream) = self.media.stream.as_mut() else {
            return false;
        };
        let node_id = stream.node_id;
        let (handled, uploaded_frame, toggle_fs) = stream.apply_key(key, is_fs);
        if !handled {
            return false;
        }
        if let Some(up) = uploaded_frame {
            self.media.compositor.upload_frame(node_id, up);
        }
        if toggle_fs {
            self.toggle_video_fullscreen();
        }
        self.redraw_video_overlay();
        true
    }

    /// Drains newly committed legacy PCM audio tracks (non-streaming `<video>`/`<audio>`).
    pub fn take_audio_tracks(&mut self) -> Vec<RenderedAudioTrack> {
        std::mem::take(&mut self.media.pending_audio)
    }

    /// Drains queued real-time streaming audio commands (`Reset`, `Samples`, `Pause`, `Resume`, `Stop`).
    pub fn take_audio_commands(&mut self) -> Vec<AudioStreamCommand> {
        self.media
            .stream
            .as_mut()
            .map_or_else(Vec::new, LiveStreamController::take_audio_commands)
    }

    fn toggle_video_fullscreen(&mut self) {
        let Some(node_id) = self.media.stream.as_ref().map(|s| s.node_id) else {
            return;
        };
        if self.media.compositor.is_fullscreen() {
            self.media.compositor.exit_fullscreen();
            if let (Some((w, h, pixels)), Some(frame)) =
                (self.media.saved_fullscreen_bg.take(), self.frame.as_mut())
                && frame.pixmap.width == w
                && frame.pixmap.height == h
                && frame.pixmap.pixels.len() == pixels.len()
            {
                frame.pixmap.pixels.copy_from_slice(&pixels);
            }
        } else {
            if let Some(frame) = self.frame.as_ref() {
                self.media.saved_fullscreen_bg = Some((
                    frame.pixmap.width,
                    frame.pixmap.height,
                    frame.pixmap.pixels.clone(),
                ));
            }
            let _ = self.media.compositor.enter_fullscreen(node_id);
        }
    }

    fn redraw_video_overlay(&mut self) -> bool {
        let Some(frame) = self.frame.as_mut() else {
            return false;
        };
        let is_fs = self.media.compositor.is_fullscreen();
        let active_rect = if is_fs {
            Some(VideoLayerRect::new(
                0,
                0,
                frame.pixmap.width,
                frame.pixmap.height,
            ))
        } else {
            self.media.stream_rect
        };
        let composited = self.media.compositor.composite_onto(&mut frame.pixmap);
        if let Some(stream) = self.media.stream.as_mut() {
            stream.clear_redraw();
            if let Some(rect) = active_rect {
                draw_video_controls(&mut frame.pixmap, rect, stream.hud_state(is_fs));
                frame.png.clear();
                return true;
            }
        }
        if composited > 0 {
            frame.png.clear();
            true
        } else {
            false
        }
    }
}
