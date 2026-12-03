use super::*;

#[test]
fn default_module_fetch_cap_allows_modern_bundles() {
    // #1896: qwant.com's SPA needs more than 256 small ES modules to initialise.
    const { assert!(DEFAULT_MAX_MODULE_FETCHES >= 1024) };
}

#[test]
fn real_site_budget_exceeds_the_conservative_default_but_respects_hard_caps() {
    // #1881: BBC/css-tricks exhaust 1M loop iterations and 1000 ms of virtual time.
    let real = ScriptingLimits::for_real_sites();
    let conservative = ScriptingLimits::default();
    assert!(real.total_loop_iterations > conservative.total_loop_iterations);
    assert!(real.max_tasks > conservative.max_tasks);
    assert!(real.max_virtual_time_ms > conservative.max_virtual_time_ms);
    assert!(real.total_loop_iterations <= HARD_MAX_TOTAL_LOOP_ITERATIONS);
    assert!(real.max_tasks <= HARD_MAX_TASKS);
    assert!(real.max_virtual_time_ms <= HARD_MAX_VIRTUAL_TIME_MS);
    // #2376: only the real-site profile opts into a WebSocket settle window.
    assert_eq!(real.websocket_settle_ms, REAL_SITE_WEBSOCKET_SETTLE_MS);
    assert_eq!(conservative.websocket_settle_ms, 0);
}

#[test]
fn clamped_limits_never_exceed_hard_anti_dos_caps() {
    let mut hostile = ScriptingLimits::for_real_sites();
    hostile.total_loop_iterations = u64::MAX;
    hostile.max_tasks = usize::MAX;
    hostile.max_virtual_time_ms = u64::MAX;
    hostile.max_websockets = usize::MAX;
    let clamped = hostile.clamped();
    assert_eq!(clamped.max_websockets, HARD_MAX_WEBSOCKETS);
    assert_eq!(
        clamped.total_loop_iterations,
        HARD_MAX_TOTAL_LOOP_ITERATIONS
    );
    assert_eq!(clamped.max_tasks, HARD_MAX_TASKS);
    assert_eq!(clamped.max_virtual_time_ms, HARD_MAX_VIRTUAL_TIME_MS);
    hostile.websocket_settle_ms = u64::MAX;
    hostile.max_event_loop_wall_ms = u64::MAX;
    hostile.max_scripting_wall_ms = u64::MAX;
    let clamped = hostile.clamped();
    assert_eq!(clamped.websocket_settle_ms, HARD_MAX_WEBSOCKET_SETTLE_MS);
    assert_eq!(clamped.max_event_loop_wall_ms, HARD_MAX_EVENT_LOOP_WALL_MS);
    assert_eq!(clamped.max_scripting_wall_ms, HARD_MAX_SCRIPTING_WALL_MS);
    assert_eq!(ScriptingLimits::default().max_event_loop_wall_ms, 0);
    assert_eq!(ScriptingLimits::default().max_scripting_wall_ms, 0);
}
