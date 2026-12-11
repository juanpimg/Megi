//! WP-A tests: EventTarget/Event/CustomEvent and the injected-clock timer scheduler.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use std::time::Duration;

use megi_js::{Budget, JsRuntime};

fn runtime() -> JsRuntime {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::SMALL);
    runtime
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

#[test]
fn click_bubbles_from_child_to_parent_and_window() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var log = [];
             var parent = document.createElement('div');
             var child = document.createElement('span');
             document.body.appendChild(parent);
             parent.appendChild(child);
             parent.addEventListener('click', function (event) { log.push('parent:' + event.type); });
             child.addEventListener('click', function (event) { log.push('child:' + event.type); });
             window.addEventListener('click', function () { log.push('window'); });
             child.dispatchEvent(new Event('click', { bubbles: true }));",
            "events.js",
        )
        .expect("event dispatch");
    assert_eq!(
        runtime.eval("log.join(',')", "events.js").expect("log"),
        "child:click,parent:click,window"
    );
}

#[test]
fn capture_listeners_run_before_bubble_listeners() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var order = [];
             var parent = document.createElement('div');
             var child = document.createElement('span');
             document.body.appendChild(parent);
             parent.appendChild(child);
             parent.addEventListener('ping', function () { order.push('capture'); }, true);
             child.addEventListener('ping', function () { order.push('target'); });
             child.dispatchEvent(new Event('ping', { bubbles: true }));",
            "capture.js",
        )
        .expect("capture dispatch");
    assert_eq!(
        runtime
            .eval("order.join(',')", "capture.js")
            .expect("order"),
        "capture,target"
    );
}

#[test]
fn prevent_default_marks_the_event() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var button = document.createElement('button');
             document.body.appendChild(button);
             button.addEventListener('submit', function (event) { event.preventDefault(); });
             var event = new Event('submit', { bubbles: true, cancelable: true });
             var result = button.dispatchEvent(event);",
            "prevent.js",
        )
        .expect("preventDefault dispatch");
    assert_eq!(
        runtime.eval("result", "prevent.js").expect("result"),
        "false",
        "dispatchEvent returns false when prevented"
    );
    assert_eq!(
        runtime
            .eval("event.defaultPrevented", "prevent.js")
            .expect("defaultPrevented"),
        "true"
    );
}

#[test]
fn stop_propagation_prevents_ancestor_listeners() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var seen = [];
             var parent = document.createElement('div');
             var child = document.createElement('span');
             document.body.appendChild(parent);
             parent.appendChild(child);
             child.addEventListener('stop', function (event) { seen.push('child'); event.stopPropagation(); });
             parent.addEventListener('stop', function () { seen.push('parent'); });
             child.dispatchEvent(new Event('stop', { bubbles: true }));",
            "stop.js",
        )
        .expect("stopPropagation");
    assert_eq!(
        runtime.eval("seen.join(',')", "stop.js").expect("seen"),
        "child"
    );
}

#[test]
fn remove_event_listener_stops_delivery() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var hits = 0;
             var element = document.createElement('div');
             document.body.appendChild(element);
             function onEvent() { hits += 1; }
             element.addEventListener('tick', onEvent);
             element.dispatchEvent(new Event('tick'));
             element.removeEventListener('tick', onEvent);
             element.dispatchEvent(new Event('tick'));",
            "remove.js",
        )
        .expect("removeEventListener");
    assert_eq!(runtime.eval("hits", "remove.js").expect("hits"), "1");
}

#[test]
fn listener_can_mutate_the_dom() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var target = document.createElement('div');
             target.id = 'target';
             document.body.appendChild(target);
             target.addEventListener('build', function () {
                 var child = document.createElement('b');
                 child.textContent = 'from listener';
                 target.appendChild(child);
             });
             target.dispatchEvent(new Event('build'));",
            "mutate.js",
        )
        .expect("listener mutation");
    let document = runtime.document();
    let target = document.get_element_by_id("target").expect("target");
    assert_eq!(document.text_content(target), "from listener");
}

#[test]
fn custom_event_carries_detail() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var got = null;
             var element = document.createElement('div');
             document.body.appendChild(element);
             element.addEventListener('custom', function (event) { got = event.detail; });
             element.dispatchEvent(new CustomEvent('custom', { detail: 42 }));",
            "custom.js",
        )
        .expect("CustomEvent");
    assert_eq!(runtime.eval("got", "custom.js").expect("detail"), "42");
}

// ---------------------------------------------------------------------------
// Timers
// ---------------------------------------------------------------------------

#[test]
fn zero_timeout_runs_when_pumped() {
    let mut runtime = runtime();
    runtime
        .eval(
            "globalThis.ran = 0; setTimeout(function () { globalThis.ran += 1; }, 0);",
            "t0.js",
        )
        .expect("schedule");
    assert_eq!(runtime.pending_timers(), 1);
    let ran = runtime.run_tasks(10).expect("run tasks");
    assert!(ran >= 1);
    assert_eq!(runtime.eval("ran", "t0.js").expect("ran"), "1");
    assert_eq!(runtime.pending_timers(), 0);
}

#[test]
fn delayed_timeout_waits_for_the_injected_clock() {
    let mut runtime = runtime();
    let base = runtime
        .advance(Duration::ZERO)
        .expect("pin the virtual clock");
    runtime
        .eval(
            "var fired = 0; setTimeout(function () { fired += 1; }, 10);",
            "t10.js",
        )
        .expect("schedule");
    assert_eq!(runtime.run_until(base + 5).expect("clock to +5ms"), 0);
    assert_eq!(runtime.eval("fired", "t10.js").expect("fired"), "0");
    runtime
        .run_until(base + 10)
        .expect("virtual clock to +10ms");
    assert_eq!(runtime.eval("fired", "t10.js").expect("fired"), "1");
}

#[test]
fn timer_arguments_are_forwarded() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var received = null;
             setTimeout(function (first, second) { received = first + ':' + second; }, 0, 'a', 'b');",
            "args.js",
        )
        .expect("schedule");
    runtime.run_tasks(10).expect("pump");
    assert_eq!(runtime.eval("received", "args.js").expect("args"), "a:b");
}

#[test]
fn interval_runs_multiple_times() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var ticks = 0;
             var id = setInterval(function () { ticks += 1; }, 10);",
            "interval.js",
        )
        .expect("schedule");
    runtime
        .advance(Duration::from_millis(25))
        .expect("advance 25ms");
    assert_eq!(runtime.eval("ticks", "interval.js").expect("ticks"), "2");
    runtime
        .advance(Duration::from_millis(10))
        .expect("advance 10ms");
    assert_eq!(runtime.eval("ticks", "interval.js").expect("ticks"), "3");
    runtime
        .eval("clearInterval(id)", "interval.js")
        .expect("clear");
    runtime
        .advance(Duration::from_millis(100))
        .expect("advance");
    assert_eq!(runtime.eval("ticks", "interval.js").expect("ticks"), "3");
}

#[test]
fn clear_timeout_prevents_the_callback() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var fired = 0;
             var id = setTimeout(function () { fired += 1; }, 5);
             clearTimeout(id);",
            "clear.js",
        )
        .expect("schedule");
    assert_eq!(runtime.pending_timers(), 0);
    runtime.run_until(100).expect("run");
    assert_eq!(runtime.eval("fired", "clear.js").expect("fired"), "0");
}

#[test]
fn timers_run_in_due_then_insertion_order() {
    let mut runtime = runtime();
    // Pin the virtual clock and use the returned base: the real elapsed time at pinning
    // may be a few milliseconds, so absolute deadlines must be relative to it (this used
    // to be flaky under load when the base was > 0).
    let base = runtime.advance(Duration::ZERO).expect("pin clock");
    runtime
        .eval(
            "var order = [];
             setTimeout(function () { order.push('late'); }, 10);
             setTimeout(function () { order.push('early-a'); }, 5);
             setTimeout(function () { order.push('early-b'); }, 5);",
            "order.js",
        )
        .expect("schedule");
    runtime.run_until(base + 10).expect("run until base + 10ms");
    assert_eq!(
        runtime.eval("order.join(',')", "order.js").expect("order"),
        "early-a,early-b,late"
    );
}

#[test]
fn timer_can_schedule_another_timer() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var log = [];
             setTimeout(function () {
                 log.push('outer');
                 setTimeout(function () { log.push('inner'); }, 0);
             }, 0);",
            "nested.js",
        )
        .expect("schedule");
    let ran = runtime.run_tasks(10).expect("pump");
    assert!(ran >= 2, "nested timer must also run, ran={ran}");
    assert_eq!(
        runtime.eval("log.join(',')", "nested.js").expect("log"),
        "outer,inner"
    );
}

#[test]
fn run_until_honours_a_callback_budget() {
    let mut runtime = runtime();
    runtime
        .eval(
            "window.__ran = 0;
             for (var i = 0; i < 5; i++) setTimeout(function () { __ran++; }, 0);",
            "t",
        )
        .expect("schedule timers");
    let ran = runtime.run_until_with_budget(10, 2).expect("run");
    assert_eq!(ran, 2, "the budget caps one batch");
    assert_eq!(runtime.pending_timers(), 3);
    assert_eq!(runtime.eval("__ran", "t").expect("ran"), "2");
}

#[test]
fn completed_timers_release_their_callback_slots() {
    let mut runtime = runtime();
    runtime
        .eval(
            "globalThis.timerId = setTimeout(function () {}, 0);",
            "slots.js",
        )
        .expect("schedule");
    runtime.run_tasks(10).expect("pump");
    assert_eq!(
        runtime
            .eval("typeof __megi_timer_callbacks[timerId]", "slots.js")
            .expect("callback slot"),
        "undefined"
    );
    assert_eq!(
        runtime
            .eval("typeof __megi_timer_args[timerId]", "slots.js")
            .expect("args slot"),
        "undefined"
    );
}

#[test]
fn cleared_timers_release_their_callback_slots() {
    let mut runtime = runtime();
    runtime
        .eval(
            "globalThis.cancelId = setTimeout(function () {}, 100000);
             clearTimeout(cancelId);",
            "cancel.js",
        )
        .expect("schedule");
    assert_eq!(
        runtime
            .eval("typeof __megi_timer_callbacks[cancelId]", "cancel.js")
            .expect("callback slot"),
        "undefined"
    );
}

#[test]
fn pending_timer_cap_is_enforced() {
    let mut runtime = runtime();
    runtime
        .eval(
            "globalThis.timerError = null;
             for (var i = 0; i < 5000; i++) {
                 try { setTimeout(function () {}, 100000); }
                 catch (error) { timerError = String(error); break; }
             }",
            "cap.js",
        )
        .expect("scheduling loop");
    let error = runtime.eval("String(timerError)", "cap.js").expect("error");
    assert!(
        error.contains("too many pending timers"),
        "the cap error is reported: {error}"
    );
}

#[test]
fn timeout_with_string_delay_applies_to_number() {
    // #1622: setTimeout(fn, "100") must coerce the delay with ToNumber, not fire at 0ms.
    use std::time::Duration;
    let mut runtime = runtime();
    let base = runtime
        .advance(Duration::ZERO)
        .expect("pin the virtual clock");
    runtime
        .eval(
            "var fired = 0; setTimeout(function () { fired += 1; }, '100');",
            "tstr.js",
        )
        .expect("schedule with string delay");
    assert_eq!(
        runtime.run_until(base + 50).expect("clock to +50ms"),
        0,
        "a string delay of 100ms must not fire at 50ms"
    );
    assert_eq!(runtime.eval("fired", "tstr.js").expect("fired"), "0");
    assert_eq!(runtime.run_until(base + 120).expect("clock to +120ms"), 1);
    assert_eq!(runtime.eval("fired", "tstr.js").expect("fired"), "1");
}

#[test]
fn draining_max_pending_timers_scales_subquadratically() {
    // #2180: draining MAX_PENDING_TIMERS (4096) timers and polling with pending future
    // timers must use an O(log n) priority queue rather than scanning a Vec in O(n^2).
    let mut future_rt = JsRuntime::new().expect("runtime");
    future_rt.set_budget(Budget {
        loop_iterations: 100_000,
        ..Budget::default()
    });
    future_rt
        .eval(
            "for (var i = 0; i < 4096; i++) { setTimeout(function () {}, 100000); }",
            "future.js",
        )
        .expect("schedule future");
    let poll_start = std::time::Instant::now();
    for _ in 0..2000 {
        assert_eq!(future_rt.run_tasks(1).expect("poll"), 0);
    }
    let poll_elapsed = poll_start.elapsed();
    assert!(
        poll_elapsed < std::time::Duration::from_millis(50),
        "polling 2000 times with 4096 future timers took {poll_elapsed:?} (expected O(1) peek < 50ms)"
    );

    fn measure_pump(count: usize) -> std::time::Duration {
        let mut runtime = JsRuntime::new().expect("runtime");
        runtime.set_budget(Budget {
            loop_iterations: 100_000,
            ..Budget::default()
        });
        let script = format!(
            "window.__count = 0; window.__last = 0; \
             for (var i = 1; i <= {count}; i++) {{ \
               (function(idx) {{ \
                 setTimeout(function() {{ window.__count += 1; window.__last = idx; }}, 0); \
               }})(i); \
             }}"
        );
        runtime.eval(&script, "bench_timers.js").expect("schedule");
        let start = std::time::Instant::now();
        let ran = runtime.run_tasks(count + 16).expect("run_tasks");
        let elapsed = start.elapsed();
        assert_eq!(ran, count, "all {count} timers must run");
        assert_eq!(runtime.pending_timers(), 0);
        assert_eq!(
            runtime
                .eval("window.__count + ':' + window.__last", "bench_timers.js")
                .unwrap(),
            format!("{count}:{count}")
        );
        elapsed
    }

    let t_512 = measure_pump(512);
    let t_4096 = measure_pump(4096);
    assert!(
        t_4096 < std::time::Duration::from_secs(2),
        "4096 due timers took {t_4096:?} (512 took {t_512:?})"
    );
}

// #2336: WHATWG HTML §8.1.7.3 — string handlers are compiled as function bodies and
// other non-callable handlers produce a timer id that never fires (no TypeError).
#[test]
fn timeout_accepts_string_code_and_ignores_non_callable_handlers() {
    let mut runtime = runtime();
    let base = runtime.advance(Duration::ZERO).expect("pin the clock");
    runtime
        .eval(
            "var fired = 0;
             setTimeout('fired += 1', 0);
             setTimeout(123, 0);
             setTimeout(function () { fired += 10; }, 0);",
            "handlers.js",
        )
        .expect("register timers");
    assert_eq!(runtime.run_until(base + 10).expect("drain timers"), 3);
    assert_eq!(runtime.eval("fired", "handlers.js").expect("fired"), "11");
}
