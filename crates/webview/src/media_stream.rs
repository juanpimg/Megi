//! Real-time streaming `<video>` controller managing bounded decode sessions,
//! clock-synced frame cadence, audio sample drainage, seeking, and quality switching.

use std::time::Duration;

use megi_image::media::stream_player::{StreamMediaConfig, StreamMediaSession, StreamVideoFrame};
use megi_render::StreamingMediaSource;

use crate::media_controls::{VideoControlAction, VideoHudState};
use crate::video_layer::UploadedVideoFrame;

const AUDIO_LEAD_SECS: f64 = 0.25;
const STREAM_SAMPLE_RATE: u32 = 48_000;
const STREAM_CHANNELS: u16 = 2;

/// Streaming audio commands delivered from [`crate::WebView::take_audio_commands`] to the shell.
#[derive(Clone, Debug, PartialEq)]
pub enum AudioStreamCommand {
    /// Clears any buffered audio and starts/restarts the OS PCM stream cleanly.
    Reset { sample_rate: u32, channels: u16 },
    /// Feeds interleaved normalized `f32` PCM samples.
    Samples(Vec<f32>),
    /// Immediately suspends audio output.
    Pause,
    /// Resumes audio output at the current stream position.
    Resume,
    /// Tears down the audio stream cleanly.
    Stop,
}

/// Manages real-time [`StreamMediaSession`] playback for a single `<video>` element.
pub(crate) struct LiveStreamController {
    pub node_id: u64,
    pub source: StreamingMediaSource,
    session: Option<StreamMediaSession>,
    pending_frame: Option<StreamVideoFrame>,
    pub playing: bool,
    pub muted: bool,
    pub volume: f32,
    pub current_time_secs: f64,
    needs_redraw: bool,
    pending_audio: Vec<AudioStreamCommand>,
}

impl LiveStreamController {
    /// Creates an auto-playing controller bound to `node_id` and `source`.
    #[must_use]
    pub fn new(node_id: u64, source: StreamingMediaSource) -> Self {
        let start_secs = source.start_secs.max(0.0);
        Self {
            node_id,
            source,
            session: None,
            pending_frame: None,
            playing: true,
            muted: false,
            volume: 1.0,
            current_time_secs: start_secs,
            needs_redraw: false,
            pending_audio: Vec::new(),
        }
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        self.playing || self.needs_redraw
    }

    pub fn clear_redraw(&mut self) {
        self.needs_redraw = false;
    }

    #[must_use]
    pub fn active_quality_label(&self) -> &str {
        self.source
            .qualities
            .get(self.source.active_quality_index)
            .map_or("", |q| q.label.as_str())
    }

    #[must_use]
    pub fn has_multiple_qualities(&self) -> bool {
        self.source.qualities.len() > 1
    }

    pub fn hud_state(&self, fullscreen: bool) -> VideoHudState<'_> {
        VideoHudState {
            playing: self.playing,
            muted: self.muted,
            volume: self.volume,
            current_secs: self.current_time_secs,
            duration_secs: self.source.duration_secs,
            quality_label: self.active_quality_label(),
            fullscreen,
        }
    }

    pub fn take_audio_commands(&mut self) -> Vec<AudioStreamCommand> {
        if self.pending_audio.is_empty() {
            return Vec::new();
        }
        std::mem::take(&mut self.pending_audio)
    }

    /// Executes a pointer HUD action, returning an optional immediate replacement frame
    /// and whether fullscreen state should toggle.
    pub fn apply_action(
        &mut self,
        action: VideoControlAction,
    ) -> (Option<UploadedVideoFrame>, bool) {
        match action {
            VideoControlAction::TogglePlayPause => {
                self.toggle_play_pause();
                (None, false)
            }
            VideoControlAction::SeekFraction(frac) => {
                let target = self.source.duration_secs * frac;
                (self.seek_to(target), false)
            }
            VideoControlAction::ToggleMute => {
                self.toggle_mute();
                (None, false)
            }
            VideoControlAction::SetVolume(vol) => {
                self.set_volume(vol);
                (None, false)
            }
            VideoControlAction::CycleQuality => (self.cycle_quality(), false),
            VideoControlAction::ToggleFullscreen => (None, true),
        }
    }

    /// Executes a keyboard player shortcut, returning `(handled, optional_frame, toggle_fullscreen)`.
    pub fn apply_key(
        &mut self,
        key: &str,
        is_fullscreen: bool,
    ) -> (bool, Option<UploadedVideoFrame>, bool) {
        match key {
            " " | "Spacebar" | "k" | "K" => {
                self.toggle_play_pause();
                (true, None, false)
            }
            "j" | "J" => (true, self.seek_to(self.current_time_secs - 10.0), false),
            "l" | "L" => (true, self.seek_to(self.current_time_secs + 10.0), false),
            "ArrowLeft" => (true, self.seek_to(self.current_time_secs - 5.0), false),
            "ArrowRight" => (true, self.seek_to(self.current_time_secs + 5.0), false),
            "m" | "M" => {
                self.toggle_mute();
                (true, None, false)
            }
            "f" | "F" => (true, None, true),
            "Escape" if is_fullscreen => (true, None, true),
            "ArrowUp" if is_fullscreen => {
                self.set_volume(self.volume + 0.1);
                (true, None, false)
            }
            "ArrowDown" if is_fullscreen => {
                self.set_volume(self.volume - 0.1);
                (true, None, false)
            }
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                let digit = f64::from(d.as_bytes()[0] - b'0');
                let target = self.source.duration_secs * (digit * 0.1);
                (true, self.seek_to(target), false)
            }
            _ => (false, None, false),
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut s) = self.session.take() {
            s.stop();
        }
        self.pending_frame = None;
        self.pending_audio.push(AudioStreamCommand::Stop);
    }

    pub fn toggle_play_pause(&mut self) {
        self.playing = !self.playing;
        self.needs_redraw = true;
        if self.playing {
            self.pending_audio.push(AudioStreamCommand::Resume);
        } else {
            self.pending_audio.push(AudioStreamCommand::Pause);
        }
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.needs_redraw = true;
    }

    pub fn set_volume(&mut self, vol: f32) {
        let clamped = if vol.is_finite() {
            vol.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.volume = clamped;
        self.muted = clamped <= 0.005;
        self.needs_redraw = true;
    }

    /// Seeks to `target_secs`, restarting the `ffmpeg` stream and resetting audio.
    pub fn seek_to(&mut self, target_secs: f64) -> Option<UploadedVideoFrame> {
        let max_t = if self.source.duration_secs > 0.0 {
            self.source.duration_secs.max(0.0)
        } else {
            f64::MAX
        };
        let clamped = if target_secs.is_finite() {
            target_secs.clamp(0.0, max_t)
        } else {
            0.0
        };
        self.current_time_secs = clamped;
        self.needs_redraw = true;
        self.restart_session(clamped, true)
    }

    /// Cycles to the next available video resolution without losing playback timestamp.
    pub fn cycle_quality(&mut self) -> Option<UploadedVideoFrame> {
        if self.source.qualities.len() <= 1 {
            return None;
        }
        let next_idx = (self.source.active_quality_index + 1) % self.source.qualities.len();
        self.source.active_quality_index = next_idx;
        let q = &self.source.qualities[next_idx];
        self.source.video_url.clone_from(&q.video_url);
        self.source.audio_url.clone_from(&q.audio_url);
        self.source.fps = f64::from(q.fps.clamp(15, 60));
        self.needs_redraw = true;
        self.restart_session(self.current_time_secs, true)
    }

    /// Advances the playback clock, drains synced video/audio, and returns any new video frame.
    pub fn tick(&mut self, dt_secs: f64) -> (Option<UploadedVideoFrame>, bool) {
        let hud_dirty = self.needs_redraw;
        self.needs_redraw = false;

        if !self.playing {
            return (None, hud_dirty);
        }

        if self.session.is_none() {
            let first = self.restart_session(self.current_time_secs, false);
            return (first, hud_dirty);
        }

        if dt_secs.is_finite() && dt_secs > 0.0 {
            let next = self.current_time_secs + dt_secs;
            self.current_time_secs = if self.source.duration_secs > 0.0 {
                next.min(self.source.duration_secs)
            } else {
                next
            };
        }

        let target_t = self.current_time_secs;
        let mut latest_due: Option<StreamVideoFrame> = None;

        if let Some(pending) = self.pending_frame.take() {
            if pending.pts_secs <= target_t + 0.016 {
                latest_due = Some(pending);
            } else {
                self.pending_frame = Some(pending);
            }
        }

        if let Some(session) = self.session.as_mut() {
            if self.pending_frame.is_none() {
                while let Some(frame) = session.try_recv_frame() {
                    if frame.pts_secs <= target_t + 0.016 {
                        latest_due = Some(frame);
                    } else {
                        self.pending_frame = Some(frame);
                        break;
                    }
                }
            }

            let gain = if self.muted {
                0.0
            } else {
                self.volume.clamp(0.0, 1.0)
            };
            for mut chunk in session.drain_audio_until(target_t + AUDIO_LEAD_SECS) {
                if !chunk.samples.is_empty() {
                    if gain <= 0.001 {
                        chunk.samples.fill(0.0);
                    } else if (gain - 1.0).abs() > 0.01 {
                        for s in &mut chunk.samples {
                            *s *= gain;
                        }
                    }
                    self.pending_audio
                        .push(AudioStreamCommand::Samples(chunk.samples));
                }
            }

            if session.is_video_eof()
                && self.pending_frame.is_none()
                && latest_due.is_none()
                && self.source.duration_secs > 0.0
                && self.current_time_secs >= self.source.duration_secs - 0.1
            {
                self.playing = false;
                self.needs_redraw = true;
            }
        }

        let uploaded =
            latest_due.and_then(|f| UploadedVideoFrame::new(f.width, f.height, f.pts_secs, f.rgba));
        let updated = uploaded.is_some() || hud_dirty;
        (uploaded, updated)
    }

    fn restart_session(
        &mut self,
        start_secs: f64,
        wait_initial: bool,
    ) -> Option<UploadedVideoFrame> {
        if let Some(mut old) = self.session.take() {
            old.stop();
        }
        self.pending_frame = None;
        self.pending_audio.push(AudioStreamCommand::Reset {
            sample_rate: STREAM_SAMPLE_RATE,
            channels: STREAM_CHANNELS,
        });
        if !self.playing {
            self.pending_audio.push(AudioStreamCommand::Pause);
        }

        let cfg = StreamMediaConfig {
            video_source: self.source.video_url.clone(),
            audio_source: self.source.audio_url.clone(),
            start_secs,
            target_width: self.source.width.max(320),
            target_height: self.source.height.max(180),
            fps: self.source.fps,
            user_agent: None,
        };
        let mut session = StreamMediaSession::start(cfg).ok()?;
        let initial = if wait_initial {
            session
                .recv_frame_timeout(Duration::from_millis(1500))
                .and_then(|f| UploadedVideoFrame::new(f.width, f.height, f.pts_secs, f.rgba))
        } else {
            session
                .try_recv_frame()
                .and_then(|f| UploadedVideoFrame::new(f.width, f.height, f.pts_secs, f.rgba))
        };
        if self.playing {
            let gain = if self.muted {
                0.0
            } else {
                self.volume.clamp(0.0, 1.0)
            };
            for mut chunk in session.drain_audio_until(start_secs + AUDIO_LEAD_SECS) {
                if gain <= 0.001 {
                    chunk.samples.fill(0.0);
                } else if (gain - 1.0).abs() > 0.01 {
                    for s in &mut chunk.samples {
                        *s *= gain;
                    }
                }
                self.pending_audio
                    .push(AudioStreamCommand::Samples(chunk.samples));
            }
        }
        self.session = Some(session);
        initial
    }
}

impl Drop for LiveStreamController {
    fn drop(&mut self) {
        if let Some(mut s) = self.session.take() {
            s.stop();
        }
    }
}
