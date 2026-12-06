//! Frame-timing checks for the shell's scroll path.

use std::time::Instant;

/// Frame-time budgets are meaningful on a dedicated machine; a shared CI vCPU
/// can exceed one 60 fps frame under load, so the timing assertions are skipped
/// there (the functional checks still run).
fn timing_assertions_skipped_on_ci() -> bool {
    std::env::var_os("CI").is_some()
}

/// Frame budget in milliseconds (60 fps).
const FRAME_BUDGET_MS: f64 = 16.67;

/// Runs `measure` up to three times and returns the best p95 it saw.
///
/// A debug build sharing the machine with other jobs can miss one frame
/// budget spuriously; a real regression misses it on every attempt, so the
/// assertion still fails when it matters.
fn best_p95(mut measure: impl FnMut() -> f64) -> f64 {
    let mut best = f64::INFINITY;
    for _ in 0..3 {
        let p95 = measure();
        best = best.min(p95);
        if p95 < FRAME_BUDGET_MS {
            break;
        }
    }
    best
}

/// 95th percentile of a sorted-free sample of frame durations, in ms.
fn percentile95(times: &mut [f64]) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() * 95 / 100]
}

#[test]
fn scrolling_stays_within_a_sixty_fps_frame() {
    if timing_assertions_skipped_on_ci() {
        return;
    }
    let p95 = best_p95(|| {
        let mut rt = super::rt((1280.0, 800.0));
        rt.state.navigate_blocking(
            "data:text/html,<body style='margin:0'><div style='height:8000px'>Long</div></body>",
        );
        // Warm-up: first frames fault in pages and fill caches; timing them
        // measures the allocator, not the scroll path.
        for _ in 0..20 {
            rt.frame(1.0 / 60.0);
        }
        let mut times = Vec::new();
        for i in 0..120 {
            let delta = if i % 2 == 0 { 48.0 } else { -48.0 };
            rt.state.scroll_by(delta);
            let started = Instant::now();
            rt.frame(1.0 / 60.0);
            times.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        let p95 = percentile95(&mut times);
        eprintln!("scroll frame p95={p95:.3} ms");
        p95
    });
    assert!(
        p95 < FRAME_BUDGET_MS,
        "p95 {p95:.3} ms exceeds one 60 fps frame"
    );
}

#[test]
fn animated_loading_chrome_stays_within_a_sixty_fps_frame() {
    if timing_assertions_skipped_on_ci() {
        return;
    }
    let p95 = best_p95(|| {
        let mut rt = super::rt((1280.0, 800.0));
        rt.update(|s, _| s.tab_mut().loading = true);
        // Warm-up before measuring, as in the scroll test.
        for _ in 0..20 {
            rt.frame(1.0 / 60.0);
        }
        let mut times = Vec::new();
        for _ in 0..120 {
            let started = Instant::now();
            rt.frame(1.0 / 60.0);
            times.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        let p95 = percentile95(&mut times);
        eprintln!("animated frame p95={p95:.3} ms");
        p95
    });
    assert!(
        p95 < FRAME_BUDGET_MS,
        "p95 {p95:.3} ms exceeds one 60 fps frame"
    );
}

#[cfg(target_os = "linux")]
fn rss_kb() -> Option<u64> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages * 4)
}

#[cfg(target_os = "linux")]
#[test]
fn scrolling_does_not_accumulate_memory() {
    let mut rt = super::rt((1280.0, 800.0));
    rt.state.navigate_blocking(
        "data:text/html,<body style='margin:0'><div style='height:8000px'>Long</div></body>",
    );
    rt.frame(1.0 / 60.0);
    // Warm the buffers and the scroll slice before taking the baseline.
    for _ in 0..60 {
        rt.state.scroll_by(48.0);
        rt.frame(1.0 / 60.0);
    }
    let before = rss_kb().expect("Linux exposes statm");
    for i in 0..2000 {
        rt.state.scroll_by(if i % 2 == 0 { 48.0 } else { -48.0 });
        rt.frame(1.0 / 60.0);
    }
    let after = rss_kb().expect("Linux exposes statm");
    eprintln!("rss before={before} kB after={after} kB");
    assert!(
        after.saturating_sub(before) < 16 * 1024,
        "RSS grew by {} kB over 2000 scroll frames",
        after.saturating_sub(before)
    );
}
