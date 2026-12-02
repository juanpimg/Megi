//! Optional frame profiler for the shell, enabled with `MEGI_PROFILE=1`.
//!
//! It samples the wall time between window layouts (one per committed frame), keeps a bounded
//! window and prints p50/p95/max/fps to stderr every 120 frames. No dependency and no async
//! tracing: the shell's work happens on the UI thread, so this is the number that matters.

use std::time::Instant;

/// Frames between reports.
const REPORT_EVERY: usize = 120;

/// Rolling frame-time sampler.
#[derive(Debug)]
pub struct FrameProfile {
    enabled: bool,
    last: Option<Instant>,
    samples: Vec<f32>,
}

impl Default for FrameProfile {
    fn default() -> Self {
        Self {
            enabled: std::env::var_os("MEGI_PROFILE").is_some_and(|v| v != "0"),
            last: None,
            samples: Vec::with_capacity(REPORT_EVERY),
        }
    }
}

impl FrameProfile {
    /// Records one frame boundary and prints a summary when the window fills.
    pub fn sample(&mut self) {
        if !self.enabled {
            return;
        }
        let now = Instant::now();
        if let Some(last) = self.last {
            let ms = now.duration_since(last).as_secs_f32() * 1000.0;
            self.samples.push(ms);
            if self.samples.len() >= REPORT_EVERY {
                eprintln!("megi-rune profile: {}", summarize(&self.samples));
                self.samples.clear();
            }
        }
        self.last = Some(now);
    }
}

/// p50/p95/max and the effective fps of `samples`.
#[must_use]
pub fn summarize(samples: &[f32]) -> String {
    if samples.is_empty() {
        return "no frames".to_owned();
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f32::total_cmp);
    let p50 = sorted[sorted.len() / 2];
    let p95 = sorted[sorted.len() * 95 / 100];
    let max = sorted.last().copied().unwrap_or(0.0);
    let mean = sorted.iter().sum::<f32>() / sorted.len() as f32;
    format!(
        "p50 {p50:.2} ms · p95 {p95:.2} ms · max {max:.2} ms · {:.1} fps",
        if mean > 0.0 { 1000.0 / mean } else { 0.0 }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_reports_the_percentiles() {
        let samples: Vec<f32> = (1..=100).map(|v| v as f32).collect();
        let line = summarize(&samples);
        assert!(line.contains("p50 51.00 ms"));
        assert!(line.contains("p95 96.00 ms"));
        assert!(line.contains("max 100.00 ms"));
    }

    #[test]
    fn an_empty_window_says_so() {
        assert_eq!(summarize(&[]), "no frames");
    }
}
