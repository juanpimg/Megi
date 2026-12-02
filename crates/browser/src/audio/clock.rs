use std::time::Duration;

const DEFAULT_SYNC_WINDOW_SECS: f64 = 0.040;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameSyncAction {
    Present,

    Drop,

    Wait(Duration),
}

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

    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    #[must_use]
    pub const fn playback_rate(&self) -> f64 {
        self.playback_rate
    }

    #[must_use]
    pub const fn played_frames(&self) -> u64 {
        self.played_frames
    }

    #[must_use]
    pub const fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn record_played_frames(&mut self, frames: usize) {
        if !self.paused {
            self.played_frames = self.played_frames.saturating_add(frames as u64);
        }
    }

    pub fn pause(&mut self) {
        self.paused = true;
    }

    pub fn resume(&mut self) {
        self.paused = false;
    }

    pub fn seek(&mut self, pts_secs: f64) {
        self.base_pts_secs = if pts_secs.is_finite() {
            pts_secs.max(0.0)
        } else {
            0.0
        };
        self.played_frames = 0;
    }

    pub fn set_playback_rate(&mut self, rate: f64) {
        self.base_pts_secs = self.position_secs();
        self.played_frames = 0;
        self.playback_rate = if rate.is_finite() {
            rate.clamp(0.25, 4.0)
        } else {
            1.0
        };
    }

    #[must_use]
    pub fn position_secs(&self) -> f64 {
        let elapsed = (self.played_frames as f64 / self.sample_rate as f64) * self.playback_rate;
        self.base_pts_secs + elapsed
    }

    #[must_use]
    pub fn video_drift_secs(&self, frame_pts_secs: f64) -> f64 {
        frame_pts_secs - self.position_secs()
    }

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
