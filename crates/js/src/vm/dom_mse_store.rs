//! Decoded MSE payload store for the native VM (W3C MSE §3.5.5).

use std::collections::HashMap;

use megi_core::NodeId;

use super::dom_media::MediaMetadata;

/// One decoded video frame (VM-internal mirror of the host view).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MediaFrame {
    pub pts_secs: f64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decoded payload handed from the host provider into the VM stores.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DecodedView {
    pub duration_secs: f64,
    pub width: u32,
    pub height: u32,
    pub frames: Vec<MediaFrame>,
    pub sample_rate: u32,
    pub channels: u16,
    pub pcm: Vec<f32>,
}

/// Decoded MSE stream payload bound to a media element.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MseSourceData {
    pub current_src: String,
    pub duration_secs: f64,
    pub width: u32,
    pub height: u32,
    pub frames: Vec<MediaFrame>,
    pub sample_rate: u32,
    pub channels: u16,
    pub pcm: Vec<f32>,
    pub buffered: Vec<(f64, f64)>,
}

/// Per-realm MSE decoded-media registry.
#[derive(Clone, Debug, Default)]
pub(crate) struct MseStore {
    entries: HashMap<NodeId, MseSourceData>,
}

impl MseStore {
    pub(crate) fn attach(&mut self, node: NodeId, source: MseSourceData) {
        self.entries.insert(node, source);
    }

    pub(crate) fn attach_decoded(
        &mut self,
        node: NodeId,
        current_src: &str,
        mut view: DecodedView,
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

    pub(crate) fn detach(&mut self, node: NodeId) {
        self.entries.remove(&node);
    }

    /// Drops buffered ranges and frames inside `[start_secs, end_secs)` (MSE §3.5.4).
    pub(crate) fn remove_range(&mut self, node: NodeId, start_secs: f64, end_secs: f64) {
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

    pub(crate) fn get(&self, node: NodeId) -> Option<&MseSourceData> {
        self.entries.get(&node)
    }

    #[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
    pub(crate) fn entries(&self) -> impl Iterator<Item = (NodeId, &MseSourceData)> {
        self.entries.iter().map(|(&id, data)| (id, data))
    }

    /// Metadata derived from stored MSE frames/PCM for `node`.
    pub(crate) fn metadata(&self, node: NodeId) -> Option<MediaMetadata> {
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
