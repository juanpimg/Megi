//! MSE/media PCM audio pump feeding [`AudioSink`] and advancing [`AvMasterClock`] (Task 5).

use std::collections::HashMap;

use super::clock::AvMasterClock;
use super::sink::{AudioError, AudioSink};

/// Per-element audio playback parameters and interleaved `f32` PCM buffer.
#[derive(Clone, Debug)]
pub struct AudioElementFeed {
    /// Source PCM sample rate in Hz.
    pub sample_rate: u32,
    /// Interleaved channel count (`1..=8`).
    pub channels: u16,
    /// Whether the HTMLMediaElement is currently paused.
    pub paused: bool,
    /// Linear volume multiplier (`0.0..=1.0`).
    pub volume: f64,
    /// Whether audio output is muted.
    pub muted: bool,
    /// Whether playback wraps back to 0.0 when reaching end of buffer.
    pub loop_enabled: bool,
    /// Interleaved normalized `f32` PCM samples.
    pub pcm: Vec<f32>,
}

struct PumpTrack {
    feed: AudioElementFeed,
    clock: AvMasterClock,
    cursor_frames: usize,
}

/// Manages active MSE/DOM media audio feeds and writes slices into [`AudioSink`].
#[derive(Default)]
pub struct AudioPump {
    tracks: HashMap<u64, PumpTrack>,
}

impl AudioPump {
    /// Creates an empty [`AudioPump`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or replaces the audio feed and master clock for `element_id`.
    pub fn register_element(&mut self, element_id: u64, feed: AudioElementFeed) {
        let mut clock = AvMasterClock::new(feed.sample_rate.max(1));
        if feed.paused {
            clock.pause();
        }
        self.tracks.insert(
            element_id,
            PumpTrack {
                feed,
                clock,
                cursor_frames: 0,
            },
        );
    }

    /// Returns the master clock for `element_id`, if registered.
    #[must_use]
    pub fn clock(&self, element_id: u64) -> Option<&AvMasterClock> {
        self.tracks.get(&element_id).map(|t| &t.clock)
    }

    /// Advances playback up to `target_secs`, writing gained PCM frames into `sink`.
    pub fn push_element(
        &mut self,
        element_id: u64,
        target_secs: f64,
        sink: &mut dyn AudioSink,
    ) -> Result<usize, AudioError> {
        let Some(track) = self.tracks.get_mut(&element_id) else {
            return Ok(0);
        };
        if track.feed.paused
            || !target_secs.is_finite()
            || target_secs <= 0.0
            || track.feed.pcm.is_empty()
            || track.feed.channels == 0
            || track.feed.sample_rate == 0
        {
            return Ok(0);
        }
        let ch = usize::from(track.feed.channels);
        let total_frames = track.feed.pcm.len() / ch;
        if total_frames == 0 {
            return Ok(0);
        }
        let target_frames =
            (target_secs.max(0.0) * f64::from(track.feed.sample_rate)).round() as usize;
        if target_frames <= track.cursor_frames {
            return Ok(0);
        }
        let gain = if track.feed.muted {
            0.0_f32
        } else {
            track.feed.volume.clamp(0.0, 1.0) as f32
        };

        let frames_needed = target_frames - track.cursor_frames;
        let mut slice = Vec::with_capacity(frames_needed.saturating_mul(ch));
        for step in 0..frames_needed {
            let abs_frame = track.cursor_frames + step;
            let src_frame = if track.feed.loop_enabled {
                abs_frame % total_frames
            } else if abs_frame < total_frames {
                abs_frame
            } else {
                break;
            };
            let base = src_frame * ch;
            for sample in &track.feed.pcm[base..base + ch] {
                slice.push(sample * gain);
            }
        }
        if slice.is_empty() {
            return Ok(0);
        }
        let written = sink.write_pcm(&slice)?;
        track.cursor_frames += written;
        track.clock.record_played_frames(written);
        Ok(written)
    }
}
