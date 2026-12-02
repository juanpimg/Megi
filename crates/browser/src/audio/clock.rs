//! Sample-accurate audio master clock and video frame drift evaluator (`YT-3`).

use std::time::Duration;

const DEFAULT_SYNC_WINDOW_SECS: f64 = 0.040;

/// Sync decision for presenting a decoded video frame against the audio master clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameSyncAction {
    /// Video frame is within the ±40 ms A/V sync window; composite immediately.
    Present,
    /// Video frame trails the audio clock by more than 40 ms; drop to catch up.
    Drop,
    /// Video frame is early by more than 40 ms; wait this duration before presenting.
    Wait(Duration),
}

/// Sample-accurate audio master clock driving A/V presentation timing.
#[derive(Clone, Debug)]
pub struct AvMasterClock {
    sample_rate: u32,
    played_frames: u64,
    base_pts_secs: f64,
    playback_rate: f64,
    paused: bool,
    sync_window_secs: f64,
}

impl AvMasterClock {
    /// Creates a paused-free master clock starting at `0.0` seconds for `sample_rate` Hz.
    #[must_use]
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(1),
            played_frames: 0,
            base_pts_secs: 0.0,
            playback_rate: 1.0,
            paused: false,
            sync_window_secs: DEFAULT_SYNC_WINDOW_SECS,
        }
    }

    /// Configured output sample rate in Hz.
    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Current playback rate multiplier (`0.25..=4.0`).
    #[must_use]
    pub const fn playback_rate(&self) -> f64 {
        self.playback_rate
    }

    /// Total PCM frames counted since the last seek or rate change.
    #[must_use]
    pub const fn played_frames(&self) -> u64 {
        self.played_frames
    }

    /// Whether playback is currently paused.
    #[must_use]
    pub const fn is_paused(&self) -> bool {
        self.paused
    }

    /// Advances the master clock after writing `frames` PCM frames to the audio sink.
    pub fn record_played_frames(&mut self, frames: usize) {
        if !self.paused {
            self.played_frames = self.played_frames.saturating_add(frames as u64);
        }
    }

    /// Pauses clock progression while retaining the current media timestamp.
    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// Resumes clock progression.
    pub fn resume(&mut self) {
        self.paused = false;
    }

    /// Seeks the master clock to `pts_secs` (clamped non-negative).
    pub fn seek(&mut self, pts_secs: f64) {
        self.base_pts_secs = if pts_secs.is_finite() {
            pts_secs.max(0.0)
        } else {
            0.0
        };
        self.played_frames = 0;
    }

    /// Updates the playback speed while preserving continuous position.
    pub fn set_playback_rate(&mut self, rate: f64) {
        self.base_pts_secs = self.position_secs();
        self.played_frames = 0;
        self.playback_rate = if rate.is_finite() {
            rate.clamp(0.25, 4.0)
        } else {
            1.0
        };
    }

    /// Current media timestamp in seconds driven by consumed audio frames.
    #[must_use]
    pub fn position_secs(&self) -> f64 {
        let elapsed = (self.played_frames as f64 / self.sample_rate as f64) * self.playback_rate;
        self.base_pts_secs + elapsed
    }

    /// Signed drift (`video_pts - audio_clock`) in seconds.
    #[must_use]
    pub fn video_drift_secs(&self, frame_pts_secs: f64) -> f64 {
        frame_pts_secs - self.position_secs()
    }

    /// Evaluates whether a video frame at `frame_pts_secs` should present, wait, or drop.
    #[must_use]
    pub fn evaluate_video_frame(&self, frame_pts_secs: f64) -> FrameSyncAction {
        let drift = self.video_drift_secs(frame_pts_secs);
        if drift.abs() <= self.sync_window_secs {
            FrameSyncAction::Present
        } else if drift < -self.sync_window_secs {
            FrameSyncAction::Drop
        } else {
            FrameSyncAction::Wait(Duration::from_secs_f64(
                (drift - self.sync_window_secs).max(0.0),
            ))
        }
    }
}
