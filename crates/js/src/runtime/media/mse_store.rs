//! Per-element decoded MSE frames, PCM samples, and buffered metadata store (Task 3).

use std::collections::HashMap;

use megi_core::NodeId;

use super::providers::{DecodedMediaView, MediaFrameView};
use super::state::MediaMetadata;

/// Decoded MSE stream payload bound to a `<video>` or `<audio>` element.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MseSourceData {
    /// Source URL (`blob:megi/mse-*` or synthetic `srcObject` label).
    pub current_src: String,
    /// Effective media duration in seconds.
    pub duration_secs: f64,
    /// Intrinsic video width in pixels (0 for audio-only).
    pub width: u32,
    /// Intrinsic video height in pixels (0 for audio-only).
    pub height: u32,
    /// Decoded video frames sorted by presentation timestamp.
    pub frames: Vec<MediaFrameView>,
    /// Audio sample rate in Hz (0 if absent).
    pub sample_rate: u32,
    /// Audio channel count (0 if absent).
    pub channels: u16,
    /// Interleaved normalized `f32` PCM samples.
    pub pcm: Vec<f32>,
    /// Merged buffered time ranges `(start_secs, end_secs)`.
    pub buffered: Vec<(f64, f64)>,
}

/// Registry holding decoded MSE media streams keyed by element `NodeId`.
#[derive(Clone, Debug, Default)]
pub struct MseMediaStore {
    entries: HashMap<NodeId, MseSourceData>,
}

impl MseMediaStore {
    /// Binds or replaces MSE source data for `node`.
    pub fn attach(&mut self, node: NodeId, source: MseSourceData) {
        self.entries.insert(node, source);
    }

    /// Updates `node` with a newly decoded [`DecodedMediaView`] shifted by `offset_secs`.
    pub fn attach_decoded(
        &mut self,
        node: NodeId,
        current_src: &str,
        mut view: DecodedMediaView,
        offset_secs: f64,
    ) {
        let base_offset = if offset_secs.is_finite() {
            offset_secs.max(0.0)
        } else {
            0.0
        };
        if base_offset != 0.0 {
            for frame in &mut view.frames {
                frame.pts_secs = (frame.pts_secs + base_offset).max(0.0);
            }
        }
        let end_secs = base_offset + view.duration_secs.max(0.0);
        let entry = self.entries.entry(node).or_default();
        if !current_src.is_empty() {
            entry.current_src = current_src.to_owned();
        }
        entry.duration_secs = entry.duration_secs.max(end_secs);
        if view.width > 0 {
            entry.width = view.width;
        }
        if view.height > 0 {
            entry.height = view.height;
        }
        if !view.frames.is_empty() {
            if base_offset > 0.0 {
                entry.frames.retain(|f| {
                    f.pts_secs < base_offset || f.pts_secs >= end_secs.max(base_offset + 1e-6)
                });
                entry.frames.extend(view.frames);
            } else {
                entry.frames = view.frames;
            }
            entry.frames.sort_by(|a, b| {
                a.pts_secs
                    .partial_cmp(&b.pts_secs)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        if view.sample_rate > 0 && view.channels > 0 {
            entry.sample_rate = view.sample_rate;
            entry.channels = view.channels;
        }
        if !view.pcm.is_empty() {
            if base_offset > 0.0 && !entry.pcm.is_empty() {
                entry.pcm.extend(view.pcm);
            } else {
                entry.pcm = view.pcm;
            }
        }
        if end_secs > base_offset {
            entry.buffered = merge_time_range(entry.buffered.clone(), base_offset, end_secs);
        }
    }

    /// Switches representation in-place from `offset_secs` onward without clearing earlier samples.
    pub fn switch_representation(
        &mut self,
        node: NodeId,
        offset_secs: f64,
        view: DecodedMediaView,
    ) {
        self.attach_decoded(node, "", view, offset_secs);
    }

    /// Removes all stored MSE data for `node`.
    pub fn detach(&mut self, node: NodeId) {
        self.entries.remove(&node);
    }

    /// Drops buffered ranges and frames inside `[start_secs, end_secs)` (W3C MSE §3.5.4).
    pub fn remove_range(&mut self, node: NodeId, start_secs: f64, end_secs: f64) {
        let Some(entry) = self.entries.get_mut(&node) else {
            return;
        };
        if !start_secs.is_finite() || !end_secs.is_finite() || end_secs <= start_secs {
            return;
        }
        entry
            .frames
            .retain(|f| f.pts_secs < start_secs || f.pts_secs >= end_secs);
        let mut next = Vec::with_capacity(entry.buffered.len());
        for (rs, re) in entry.buffered.drain(..) {
            if re <= start_secs || rs >= end_secs {
                next.push((rs, re));
            } else {
                if rs < start_secs {
                    next.push((rs, start_secs));
                }
                if re > end_secs {
                    next.push((end_secs, re));
                }
            }
        }
        entry.buffered = next;
    }

    /// Returns metadata derived from stored MSE frames/PCM for `node`.
    #[must_use]
    pub fn metadata(&self, node: NodeId) -> Option<MediaMetadata> {
        let entry = self.entries.get(&node)?;
        let ready_state =
            if !entry.frames.is_empty() || !entry.pcm.is_empty() || !entry.buffered.is_empty() {
                4
            } else if entry.duration_secs > 0.0 {
                1
            } else {
                0
            };
        Some(MediaMetadata {
            current_src: entry.current_src.clone(),
            duration: entry.duration_secs,
            video_width: entry.width,
            video_height: entry.height,
            ready_state,
            has_audio: !entry.pcm.is_empty() || entry.channels > 0,
            has_video: !entry.frames.is_empty() || (entry.width > 0 && entry.height > 0),
        })
    }

    /// Returns the active frame for `node` at `time_secs` (latest `pts_secs <= time_secs`).
    #[must_use]
    pub fn frame_at(&self, node: NodeId, time_secs: f64) -> Option<&MediaFrameView> {
        let frames = &self.entries.get(&node)?.frames;
        let idx = frames.partition_point(|f| f.pts_secs <= time_secs);
        if idx == 0 {
            frames.first()
        } else {
            frames.get(idx - 1)
        }
    }

    /// Returns remaining interleaved PCM samples from `time_secs` onward.
    #[must_use]
    pub fn pcm_since(&self, node: NodeId, time_secs: f64) -> &[f32] {
        let Some(entry) = self.entries.get(&node) else {
            return &[];
        };
        if entry.pcm.is_empty() || entry.sample_rate == 0 || entry.channels == 0 {
            return &[];
        }
        let frames_offset = (time_secs.max(0.0) * f64::from(entry.sample_rate)).floor() as usize;
        let sample_offset = frames_offset.saturating_mul(usize::from(entry.channels));
        entry.pcm.get(sample_offset..).unwrap_or(&[])
    }

    /// Returns interleaved PCM samples across `[from_secs, to_secs)` aligned to channel count.
    #[must_use]
    pub fn drain_pcm(&self, node: NodeId, from_secs: f64, to_secs: f64) -> Vec<f32> {
        let Some(entry) = self.entries.get(&node) else {
            return Vec::new();
        };
        if entry.pcm.is_empty()
            || entry.sample_rate == 0
            || entry.channels == 0
            || !from_secs.is_finite()
            || !to_secs.is_finite()
            || to_secs <= from_secs
        {
            return Vec::new();
        }
        let ch = usize::from(entry.channels);
        let total_frames = entry.pcm.len() / ch;
        let start_frame = ((from_secs.max(0.0) * f64::from(entry.sample_rate)).floor() as usize)
            .min(total_frames);
        let end_frame =
            ((to_secs.max(0.0) * f64::from(entry.sample_rate)).floor() as usize).min(total_frames);
        if end_frame <= start_frame {
            return Vec::new();
        }
        entry.pcm[start_frame * ch..end_frame * ch].to_vec()
    }

    /// Iterates all per-element MSE entries stored in this realm.
    pub fn entries(&self) -> impl Iterator<Item = (NodeId, &MseSourceData)> {
        self.entries.iter().map(|(&id, data)| (id, data))
    }
}

fn merge_time_range(ranges: Vec<(f64, f64)>, start: f64, end: f64) -> Vec<(f64, f64)> {
    if !start.is_finite() || !end.is_finite() || end <= start {
        return ranges;
    }
    let mut out = Vec::with_capacity(ranges.len() + 1);
    let mut cs = start;
    let mut ce = end;
    let mut inserted = false;
    for (rs, re) in ranges {
        if re < cs - 1e-6 {
            out.push((rs, re));
        } else if rs > ce + 1e-6 {
            if !inserted {
                out.push((cs, ce));
                inserted = true;
            }
            out.push((rs, re));
        } else {
            cs = cs.min(rs);
            ce = ce.max(re);
        }
    }
    if !inserted {
        out.push((cs, ce));
    }
    out
}
