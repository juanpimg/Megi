//! Incremental MSE `StreamingMediaBuffer` managing DASH/WebM time ranges and samples (YT-1).

use super::fmp4::parse_fmp4;
use super::{MediaError, MediaLimits};

#[derive(Clone, Debug, PartialEq)]
pub struct BufferedSample {
    pts_secs: f64,
    end_secs: f64,
    keyframe: bool,
    data: Vec<u8>,
}

impl BufferedSample {
    #[must_use]
    pub fn pts_secs(&self) -> f64 {
        self.pts_secs
    }

    #[must_use]
    pub fn end_secs(&self) -> f64 {
        self.end_secs
    }

    #[must_use]
    pub fn keyframe(&self) -> bool {
        self.keyframe
    }

    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.data
    }
}

/// Incremental `SourceBuffer` backing store maintaining merged buffered time ranges and samples.
pub struct StreamingMediaBuffer {
    limits: MediaLimits,
    timescale: u32,
    total_bytes: usize,
    ranges: Vec<(f64, f64)>,
    samples: Vec<BufferedSample>,
}

impl StreamingMediaBuffer {
    #[must_use]
    pub fn new(limits: MediaLimits) -> Self {
        Self {
            limits,
            timescale: 1000,
            total_bytes: 0,
            ranges: Vec::new(),
            samples: Vec::new(),
        }
    }

    pub fn append_segment(&mut self, bytes: &[u8]) -> Result<(), MediaError> {
        let next_bytes = self.total_bytes.saturating_add(bytes.len());
        if bytes.len() > self.limits.max_input_bytes || next_bytes > self.limits.max_input_bytes {
            return Err(MediaError::LimitExceeded {
                what: "streaming media buffer bytes",
                limit: self.limits.max_input_bytes as u64,
                actual: next_bytes as u64,
            });
        }
        self.total_bytes = next_bytes;

        let parsed = parse_fmp4(bytes, &self.limits)?;
        if let Some(trk) = parsed.tracks().first()
            && trk.timescale() > 0
        {
            self.timescale = trk.timescale();
        }
        let ts = f64::from(self.timescale.max(1));
        for frag in parsed.fragments() {
            let mut cursor_ticks = frag.base_decode_time();
            let frag_start = (cursor_ticks as f64) / ts;
            for sample in frag.samples() {
                let start = (cursor_ticks as f64) / ts;
                cursor_ticks = cursor_ticks.saturating_add(u64::from(sample.duration_ticks()));
                let end = (cursor_ticks as f64) / ts;
                self.samples.push(BufferedSample {
                    pts_secs: start,
                    end_secs: end,
                    keyframe: sample.keyframe(),
                    data: sample.data().to_vec(),
                });
            }
            let frag_end = (cursor_ticks as f64) / ts;
            if frag_end > frag_start {
                self.insert_range(frag_start, frag_end);
            }
        }
        Ok(())
    }

    pub fn remove_range(&mut self, start_secs: f64, end_secs: f64) {
        if end_secs <= start_secs {
            return;
        }
        self.samples
            .retain(|s| s.end_secs <= start_secs || s.pts_secs >= end_secs);
        let mut next = Vec::with_capacity(self.ranges.len() + 1);
        for &(a, b) in &self.ranges {
            if b <= start_secs || a >= end_secs {
                next.push((a, b));
            } else {
                if a < start_secs {
                    next.push((a, start_secs));
                }
                if b > end_secs {
                    next.push((end_secs, b));
                }
            }
        }
        self.ranges = next;
    }

    pub fn clear(&mut self) {
        self.ranges.clear();
        self.samples.clear();
        self.total_bytes = 0;
    }

    #[must_use]
    pub fn buffered_ranges(&self) -> Vec<(f64, f64)> {
        self.ranges.clone()
    }

    #[must_use]
    pub fn duration_secs(&self) -> f64 {
        self.ranges.last().map(|r| r.1).unwrap_or(0.0)
    }

    #[must_use]
    pub fn sample_at(&self, time_secs: f64) -> Option<&BufferedSample> {
        self.samples
            .iter()
            .find(|s| time_secs >= s.pts_secs && time_secs < s.end_secs)
    }

    fn insert_range(&mut self, start: f64, end: f64) {
        self.ranges.push((start, end));
        self.ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f64, f64)> = Vec::with_capacity(self.ranges.len());
        for (a, b) in self.ranges.drain(..) {
            if let Some(last) = merged.last_mut()
                && a <= last.1 + 1e-6
            {
                last.1 = last.1.max(b);
                continue;
            }
            merged.push((a, b));
        }
        self.ranges = merged;
    }
}

/// MSE `MediaSource.isTypeSupported(mime)` classifier covering fragmented DASH/WebM codecs.
#[must_use]
pub fn supports_mse_mime(mime: &str) -> bool {
    let trimmed = mime.trim().to_ascii_lowercase();
    let (essence, params) = match trimmed.split_once(';') {
        Some((e, p)) => (e.trim(), p),
        None => (trimmed.as_str(), ""),
    };
    let codecs_val = params
        .split(';')
        .find_map(|part| {
            let (k, v) = part.trim().split_once('=')?;
            k.trim()
                .eq_ignore_ascii_case("codecs")
                .then(|| v.trim().trim_matches(['"', '\'']))
        })
        .unwrap_or("");
    let tokens: Vec<&str> = codecs_val
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let base_ok = |tok: &str, allowed: &[&str]| {
        let base = tok.split('.').next().unwrap_or(tok);
        allowed.iter().any(|a| base.eq_ignore_ascii_case(a))
    };
    match essence {
        "video/mp4" => {
            tokens.is_empty()
                || tokens
                    .iter()
                    .all(|t| base_ok(t, &["av01", "vp09", "vp9", "avc1", "mp4a", "opus"]))
        }
        "audio/mp4" => {
            tokens.is_empty() || tokens.iter().all(|t| base_ok(t, &["mp4a", "opus", "flac"]))
        }
        "video/webm" => {
            tokens.is_empty()
                || tokens
                    .iter()
                    .all(|t| base_ok(t, &["vp8", "vp9", "vp09", "av01", "opus", "vorbis"]))
        }
        "audio/webm" => tokens.is_empty() || tokens.iter().all(|t| base_ok(t, &["opus", "vorbis"])),
        _ => false,
    }
}
