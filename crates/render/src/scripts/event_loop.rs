//! Deterministic virtual-time event loop and host-event target resolution.

use megi_core::{Document, NodeId};

use super::types::ScriptingLimits;
use super::{VIRTUAL_EPOCH_MS, VIRTUAL_TIME_STEP_MS};

/// Progress of one event-loop drain (shared by the initial timers and the `load` pass).
#[cfg(feature = "js")]
#[derive(Default)]
pub(crate) struct EventLoopState {
    pub(crate) tasks: usize,
    pub(crate) iterations: usize,
    pub(crate) virtual_time_ms: u64,
    pub(crate) limited: bool,
}

#[cfg(feature = "js")]
pub(crate) fn drain_microtasks(runtime: &mut megi_js::JsRuntime, warnings: &mut Vec<String>) {
    if let Err(error) = runtime.run_microtasks() {
        warnings.push(format!("microtasks failed: {error}"));
    }
}

#[cfg(feature = "js")]
pub(crate) fn truncate_utf8(value: &str, max_bytes: usize) -> &str {
    if value.len() <= max_bytes {
        return value;
    }
    let end = value
        .char_indices()
        .take_while(|(index, _)| *index < max_bytes)
        .map(|(index, ch)| index + ch.len_utf8())
        .last()
        .unwrap_or(0);
    &value[..end]
}

#[cfg(feature = "js")]
fn find_element_with_attr(
    document: &Document,
    attr: &str,
    expected: Option<&str>,
) -> Option<NodeId> {
    let mut stack = vec![document.root()];
    while let Some(id) = stack.pop() {
        if let Some(node) = document.try_node(id) {
            if let Some(element) = node.as_element() {
                match expected {
                    Some(target_val) => {
                        if element.get_attribute(attr) == Some(target_val) {
                            return Some(id);
                        }
                    }
                    None => {
                        if element.has_attribute(attr) {
                            return Some(id);
                        }
                    }
                }
            }
            let mut children = Vec::new();
            let mut child = node.first_child;
            while let Some(child_id) = child {
                children.push(child_id);
                child = document.try_node(child_id).and_then(|n| n.next_sibling);
            }
            for child_id in children.into_iter().rev() {
                stack.push(child_id);
            }
        }
    }
    None
}

#[cfg(feature = "js")]
pub(crate) fn resolve_host_dom_target(
    document: &Document,
    target: &crate::HostEventTarget,
) -> megi_js::JsEventTarget {
    match target {
        crate::HostEventTarget::Window => megi_js::JsEventTarget::Window,
        crate::HostEventTarget::Document => megi_js::JsEventTarget::Document,
        crate::HostEventTarget::FormControl(form_id) => {
            let needle = form_id.to_string();
            find_element_with_attr(document, "data-megi-form-id", Some(&needle)).map_or(
                megi_js::JsEventTarget::Document,
                megi_js::JsEventTarget::Node,
            )
        }
        crate::HostEventTarget::OwningForm(form_id) => {
            let needle = form_id.to_string();
            let Some(control_node) =
                find_element_with_attr(document, "data-megi-form-id", Some(&needle))
            else {
                return megi_js::JsEventTarget::Document;
            };
            std::iter::once(control_node)
                .chain(document.ancestors(control_node))
                .find(|&id| {
                    document
                        .try_node(id)
                        .and_then(|node| node.as_element())
                        .is_some_and(|el| el.local_name.eq_ignore_ascii_case("form"))
                })
                .map_or(
                    megi_js::JsEventTarget::Node(control_node),
                    megi_js::JsEventTarget::Node,
                )
        }
        crate::HostEventTarget::Focused => {
            find_element_with_attr(document, "data-megi-focused", None).map_or(
                megi_js::JsEventTarget::Document,
                megi_js::JsEventTarget::Node,
            )
        }
    }
}

/// Runs due timers until the queue is empty or the task/virtual-time budgets are exhausted.
///
/// Order: pending microtasks are drained before each batch, then every timer due at the
/// current virtual time runs in `(due, id)` order; when nothing is due the clock advances
/// [`VIRTUAL_TIME_STEP_MS`] and the timers that just became due run. The clock never
/// exceeds `max_virtual_time_ms` and the callbacks never exceed `max_tasks`; hitting either
/// cap sets [`EventLoopState::limited`] and leaves the remaining timers pending.
#[cfg(feature = "js")]
pub(crate) fn run_event_loop(
    runtime: &mut megi_js::JsRuntime,
    limits: &ScriptingLimits,
    state: &mut EventLoopState,
    warnings: &mut Vec<String>,
) {
    // `MEGI_TRACE_SCRIPTS=1` prints where the event loop spends its wall time: the phase
    // breakdown per spin plus one summary line. Kept cheap and off by default.
    let trace = std::env::var_os("MEGI_TRACE_SCRIPTS").is_some();
    let spin_start = std::time::Instant::now();
    let mut spins: u64 = 0;
    let mut loop_end = "";
    loop {
        if limits.max_event_loop_wall_ms > 0
            && (spin_start.elapsed().as_millis() as u64) >= limits.max_event_loop_wall_ms
        {
            if !state.limited {
                state.limited = true;
                warnings.push(format!(
                    "event-loop wall-clock budget exhausted ({} ms); dropping {} pending timer(s)",
                    limits.max_event_loop_wall_ms,
                    runtime.pending_timers()
                ));
            }
            loop_end = "wall-clock budget";
            break;
        }
        spins += 1;
        // #1534: deliver any pending WebSocket events before running timers. When sockets are
        // still open but no timer is due, pump briefly so a response can arrive before the
        // render finalizes (bounded to keep the pipeline deterministic and non-hanging).
        let start_of_spin = std::time::Instant::now();
        runtime.poll_websockets();
        let after_sockets = start_of_spin.elapsed();
        // #1826: frame/postMessage deliveries consume the same task budget as timers,
        // otherwise a self-reposting message handler could run unbounded. Also surface
        // delivery errors instead of silently dropping them.
        match runtime.run_frame_tasks(limits.max_tasks.saturating_sub(state.tasks).min(64)) {
            Ok(delivered) => state.tasks = state.tasks.saturating_add(delivered),
            Err(error) => {
                warnings.push(format!("frame tasks failed: {error}"));
                state.limited = true;
            }
        }
        let after_frames = start_of_spin.elapsed();
        drain_microtasks(runtime, warnings);
        if trace {
            eprintln!(
                "trace: spin {spins}: sockets {} ms, frames {} ms, microtasks {} ms, pending timers {}",
                after_sockets.as_millis(),
                (after_frames - after_sockets).as_millis(),
                (start_of_spin.elapsed() - after_frames).as_millis(),
                runtime.pending_timers()
            );
        }
        let remaining = limits.max_tasks.saturating_sub(state.tasks);
        if remaining == 0 {
            if runtime.pending_timers() > 0 && !state.limited {
                state.limited = true;
                warnings.push(format!(
                    "timer task budget exhausted ({} tasks); dropping remaining callbacks",
                    limits.max_tasks
                ));
            }
            loop_end = "task budget";
            break;
        }
        // Only run timers that are due on the *virtual* clock. `run_tasks`
        // follows the wall clock, so on a slow host it can fire a timer before
        // its delay has elapsed on the virtual timeline, making the number of
        // executed callbacks depend on machine speed (this was caught by CI:
        // the same render produced different task counts on different runs).
        let next_due = runtime.next_timer_due_ms();
        if next_due.is_some_and(|due| due <= state.virtual_time_ms) {
            let timers_start = std::time::Instant::now();
            let outcome = runtime.run_until_with_budget(state.virtual_time_ms, remaining);
            if trace {
                eprintln!(
                    "trace: run_until(due) {} ms -> {:?}",
                    timers_start.elapsed().as_millis(),
                    outcome.as_ref().map(|n| *n)
                );
            }
            match outcome {
                Ok(0) => {}
                Ok(ran) => {
                    state.tasks += ran;
                    state.iterations += 1;
                    continue;
                }
                Err(error) => {
                    warnings.push(format!("timer callback failed: {error}"));
                    state.limited = true;
                    loop_end = "callback failed";
                    break;
                }
            }
        }
        let Some(next_due) = runtime.next_timer_due_ms() else {
            if runtime.has_websockets() {
                // #2376: never sleep in the deterministic profile (settle = 0); the
                // real-site profile opts into a bounded wall-clock window so real sockets
                // can deliver open/message events during the render.
                let deadline = std::time::Instant::now()
                    + std::time::Duration::from_millis(limits.websocket_settle_ms);
                loop {
                    runtime.poll_websockets();
                    drain_microtasks(runtime, warnings);
                    if !runtime.has_websockets()
                        || limits.websocket_settle_ms == 0
                        || std::time::Instant::now() >= deadline
                    {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            loop_end = "no pending timers";
            break;
        };
        let max_deadline = VIRTUAL_EPOCH_MS.saturating_add(limits.max_virtual_time_ms);
        if state.virtual_time_ms >= max_deadline || next_due > max_deadline {
            if !state.limited {
                state.limited = true;
                warnings.push(format!(
                    "virtual-time budget exhausted ({} ms); dropping {} pending timer(s)",
                    limits.max_virtual_time_ms,
                    runtime.pending_timers()
                ));
            }
            loop_end = "virtual-time budget";
            break;
        }
        let next = next_due
            .max(state.virtual_time_ms.saturating_add(VIRTUAL_TIME_STEP_MS))
            .min(max_deadline);
        let remaining = limits.max_tasks.saturating_sub(state.tasks);
        let step_start = std::time::Instant::now();
        let outcome = runtime.run_until_with_budget(next, remaining);
        if trace {
            eprintln!(
                "trace: run_until(step) {} ms -> {:?}",
                step_start.elapsed().as_millis(),
                outcome.as_ref().map(|n| *n)
            );
        }
        match outcome {
            Ok(ran) => {
                state.tasks += ran;
                state.iterations += 1;
                // Jump directly to `next` (earliest pending timer <= max_deadline) instead of
                // spinning empty 1 ms ticks while still preserving deterministic virtual timestamps.
                state.virtual_time_ms = next;
            }
            Err(error) => {
                warnings.push(format!("timer callback failed: {error}"));
                state.limited = true;
                break;
            }
        }
    }
    if trace {
        eprintln!(
            "trace: event loop spins={spins} elapsed={} ms tasks={} virtual={} ms ({loop_end})",
            spin_start.elapsed().as_millis(),
            state.tasks,
            state.virtual_time_ms
        );
    }
}

#[cfg(all(test, feature = "js"))]
mod tests {
    use super::*;

    struct IdleTransport;

    impl megi_js::host::WebSocketTransport for IdleTransport {
        fn send(&mut self, _text: &str) -> Result<(), megi_js::JsError> {
            Ok(())
        }
        fn poll(&mut self) -> Vec<megi_js::host::WebSocketEvent> {
            Vec::new()
        }
        fn close(&mut self) {}
    }

    // #2376: an open WebSocket must not turn the deterministic loop into wall-clock
    // sleeping (it used to block up to 500 ms per drain).
    #[test]
    fn open_websockets_do_not_sleep_on_the_wall_clock() {
        let doc = megi_html::parse_document("<!doctype html><html><body></body></html>", false);
        let mut runtime = megi_js::JsRuntime::with_document(doc, "https://app.example/t".into())
            .expect("runtime");
        runtime.set_websocket_provider(std::sync::Arc::new(|_url| {
            Ok(Box::new(IdleTransport) as Box<dyn megi_js::host::WebSocketTransport>)
        }));
        runtime
            .eval(
                "var ws = new WebSocket('wss://app.example/socket');",
                "ws.js",
            )
            .expect("open socket");
        assert!(runtime.has_websockets(), "socket must be open");
        let limits = ScriptingLimits::default();
        let mut state = EventLoopState {
            virtual_time_ms: VIRTUAL_EPOCH_MS,
            ..EventLoopState::default()
        };
        let mut warnings = Vec::new();
        let started = std::time::Instant::now();
        run_event_loop(&mut runtime, &limits, &mut state, &mut warnings);
        assert!(
            started.elapsed() < std::time::Duration::from_millis(250),
            "event loop slept on an open socket: {:?}",
            started.elapsed()
        );
    }

    /// #1826: a self-`postMessage` handler that re-posts must consume the `max_tasks`
    /// budget. Without counting `run_frame_tasks` deliveries, the loop spins delivering
    /// frame messages without ever exhausting the task budget.
    #[test]
    fn frame_messages_consume_the_task_budget() {
        let doc = megi_html::parse_document("<!doctype html><html><body></body></html>", false);
        let mut runtime = megi_js::JsRuntime::with_document(doc, "https://app.example/t".into())
            .expect("runtime");
        runtime
            .eval(
                "window.__n = 0; \
                 window.addEventListener('message', function () { \
                   __n += 1; \
                   if (__n < 1000) { window.postMessage('again', '*'); } \
                 }); \
                 window.postMessage('go', '*');",
                "t",
            )
            .expect("eval");
        let limits = ScriptingLimits {
            max_tasks: 4,
            max_virtual_time_ms: 10_000,
            ..ScriptingLimits::default()
        };
        let mut state = EventLoopState {
            virtual_time_ms: VIRTUAL_EPOCH_MS,
            ..EventLoopState::default()
        };
        let mut warnings = Vec::new();
        run_event_loop(&mut runtime, &limits, &mut state, &mut warnings);
        assert_eq!(
            state.tasks, 4,
            "frame deliveries must count against max_tasks (#1826)"
        );
    }

    #[test]
    fn distant_timer_jumps_directly_without_empty_spins() {
        let doc = megi_html::parse_document("<!doctype html><html><body></body></html>", false);
        let mut runtime = megi_js::JsRuntime::with_document(doc, "https://app.example/t".into())
            .expect("runtime");
        let _ = runtime.run_until(VIRTUAL_EPOCH_MS);
        runtime
            .eval(
                "window.__fired = 0; window.__at = 0; \
                 setTimeout(function () { window.__fired += 1; window.__at = Date.now(); }, 5000);",
                "t",
            )
            .expect("eval");
        let limits = ScriptingLimits {
            max_virtual_time_ms: 10_000,
            ..ScriptingLimits::default()
        };
        let mut state = EventLoopState {
            virtual_time_ms: VIRTUAL_EPOCH_MS,
            ..EventLoopState::default()
        };
        let mut warnings = Vec::new();
        run_event_loop(&mut runtime, &limits, &mut state, &mut warnings);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(state.tasks, 1);
        assert!(
            state.iterations <= 2,
            "expected direct jump to 5000 ms, got {} iterations",
            state.iterations
        );
        assert_eq!(state.virtual_time_ms, VIRTUAL_EPOCH_MS + 5000);
    }

    #[test]
    fn wall_clock_guard_stops_runaway_interval_before_task_budget() {
        let doc = megi_html::parse_document("<!doctype html><html><body></body></html>", false);
        let mut runtime = megi_js::JsRuntime::with_document(doc, "https://app.example/t".into())
            .expect("runtime");
        let _ = runtime.run_until(VIRTUAL_EPOCH_MS);
        runtime
            .eval(
                "window.__ticks = 0; \
                 setInterval(function () { \
                   var sum = 0; for (var i = 0; i < 5000; i++) sum += i; \
                   window.__ticks += sum > 0 ? 1 : 0; \
                 }, 1);",
                "t",
            )
            .expect("eval");
        let limits = ScriptingLimits {
            max_tasks: 100_000,
            max_virtual_time_ms: 60_000,
            max_event_loop_wall_ms: 25,
            ..ScriptingLimits::default()
        };
        let mut state = EventLoopState {
            virtual_time_ms: VIRTUAL_EPOCH_MS,
            ..EventLoopState::default()
        };
        let mut warnings = Vec::new();
        let started = std::time::Instant::now();
        run_event_loop(&mut runtime, &limits, &mut state, &mut warnings);
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert!(state.limited);
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("event-loop wall-clock budget exhausted")),
            "expected wall-clock warning, got {warnings:?}"
        );
    }
}
