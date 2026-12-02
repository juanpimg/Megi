//! Frame-timing checks for the shell's scroll path.

use std::time::Instant;

#[test]
fn scrolling_stays_within_a_sixty_fps_frame() {
    let mut rt = super::rt((1280.0, 800.0));
    rt.state.navigate_blocking(
        "data:text/html,<body style='margin:0'><div style='height:8000px'>Long</div></body>",
    );
    rt.frame(1.0 / 60.0);

    let mut times = Vec::new();
    for i in 0..120 {
        let delta = if i % 2 == 0 { 48.0 } else { -48.0 };
        rt.state.scroll_by(delta);
        let started = Instant::now();
        rt.frame(1.0 / 60.0);
        times.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    let p50 = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    eprintln!(
        "scroll frame p50={p50:.3} ms p95={p95:.3} ms max={:.3} ms",
        times.last().copied().unwrap_or(0.0)
    );
    assert!(p95 < 16.67, "p95 {p95:.3} ms exceeds one 60 fps frame");
}

#[test]
fn animated_loading_chrome_stays_within_a_sixty_fps_frame() {
    let mut rt = super::rt((1280.0, 800.0));
    rt.update(|s, _| s.tab_mut().loading = true);
    rt.frame(1.0 / 60.0);

    let mut times = Vec::new();
    for _ in 0..120 {
        let started = Instant::now();
        rt.frame(1.0 / 60.0);
        times.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    eprintln!("animated frame p95={p95:.3} ms");
    assert!(p95 < 16.67, "p95 {p95:.3} ms exceeds one 60 fps frame");
}
