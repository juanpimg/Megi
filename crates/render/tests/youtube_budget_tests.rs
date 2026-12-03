//! TDD benchmark/budget test for Task 11: sustaining a 30s 60 fps MSE loop
//! without hitting `virtual-time budget exhausted`.

#![cfg(feature = "js")]

use megi_render::scripts::ScriptingLimits;
use megi_render::{ExecutionProfile, RenderOptions, Viewport, render_url};

#[test]
fn thirty_second_60fps_mse_playback_sustains_budget_without_starvation() {
    let data_url = "data:text/html,<!doctype html><html><body><video id='v'></video><script>\
(function(){\
  var v=document.getElementById('v');\
  var t0=performance.now();\
  var last=t0;\
  var deltas=[];\
  function tick(){\
    var now=performance.now();\
    deltas.push(now-last);\
    last=now;\
    if(now-t0<30000){\
      v.requestVideoFrameCallback(tick);\
    }else{\
      deltas.sort(function(a,b){return a-b;});\
      var p95=deltas[Math.min(deltas.length-1,Math.floor(deltas.length*0.95))];\
      console.log('FRAMES_OK count='+deltas.length+' p95='+p95.toFixed(2));\
    }\
  }\
  v.requestVideoFrameCallback(tick);\
})();\
</script></body></html>";

    let limits = ScriptingLimits::for_performance().clamped();

    let out = render_url(
        data_url,
        &RenderOptions {
            viewport: Viewport::new(320, 240).expect("viewport"),
            no_network: true,
            execution_profile: ExecutionProfile::Performance,
            scripting_limits: limits,
            ..RenderOptions::default()
        },
    )
    .expect("render");

    assert!(
        !out.stats.script_limited,
        "30s 60fps loop must not hit budget limits; warnings={:?}",
        out.stats.warnings
    );
    assert!(
        !out.stats
            .warnings
            .iter()
            .any(|w| w.contains("virtual-time budget exhausted")),
        "{:?}",
        out.stats.warnings
    );
    let line = out
        .stats
        .console
        .iter()
        .find(|m| m.message.contains("FRAMES_OK"))
        .expect("expected FRAMES_OK log")
        .message
        .clone();
    let count: usize = line
        .split("count=")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .and_then(|s| s.parse().ok())
        .expect("count");
    let p95: f64 = line
        .split("p95=")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .and_then(|s| s.parse().ok())
        .expect("p95");
    assert!(
        count >= 1800,
        "expected >= 1800 frames in 30s, got {count} ({line})"
    );
    assert!(p95 < 20.0, "expected p95 < 20ms, got {p95} ({line})");
}

#[test]
fn real_sites_and_performance_allow_large_youtube_bundles_and_streaming() {
    let real = ScriptingLimits::for_real_sites().clamped();
    assert!(
        real.max_script_bytes >= 16 * 1024 * 1024,
        "expected >= 16 MiB max_script_bytes for real sites, got {}",
        real.max_script_bytes
    );
    assert!(
        real.max_fetch_calls >= 256,
        "expected >= 256 fetch calls for real sites, got {}",
        real.max_fetch_calls
    );

    let perf = ScriptingLimits::for_performance().clamped();
    assert!(
        perf.max_script_bytes >= 16 * 1024 * 1024,
        "expected >= 16 MiB max_script_bytes for performance, got {}",
        perf.max_script_bytes
    );
    assert!(
        perf.max_fetch_calls >= 512,
        "expected >= 512 fetch calls for streaming playback, got {}",
        perf.max_fetch_calls
    );
    assert!(
        perf.max_fetch_bytes >= 256 * 1024 * 1024,
        "expected >= 256 MiB max_fetch_bytes for streaming playback, got {}",
        perf.max_fetch_bytes
    );
    assert!(
        perf.max_total_bytes >= 64 * 1024 * 1024,
        "expected >= 64 MiB max_total_bytes for performance, got {}",
        perf.max_total_bytes
    );
}
