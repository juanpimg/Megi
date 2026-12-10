//! Timer scheduling natives (`setTimeout`/`clearTimeout`/`setInterval`/
//! `queueMicrotask`) for the DOM host. Split from `dom_vm_host` for the
//! per-file size cap.

use std::sync::{Arc, Mutex, PoisonError};

use super::Vm;
use super::dom_host_state::NativeHostState;
use super::value::Value;

/// Dispatches timer ids 65 (`setTimeout`), 66 (`clearTimeout`/
/// `clearInterval`), 67 (`setInterval`), 98 (`queueMicrotask`) and 450
/// (`window.postMessage`, HTML §9.4: queues a task for the event loop).
pub(super) fn handle_timer_api(
    id: u16,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    match id {
        65 => {
            let Some(Value::Func(func)) = args.first().copied() else {
                return Value::Undefined;
            };
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let tid = st.next_timer;
            st.next_timer = st.next_timer.saturating_add(1);
            let delay = args
                .get(1)
                .map_or(0.0, |value| value.to_f64(&vm.heap))
                .max(0.0) as u64;
            let now = st.now_ms;
            st.timers.push((tid, now.saturating_add(delay), 0, func));
            Value::Int(tid as i32)
        }
        450 => {
            // HTML §9.4: postMessage queues a task; the event loop
            // delivers it as a `message` event on the window.
            let message = args
                .first()
                .map_or_else(String::new, |value| value.format(&vm.heap));
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .message_queue
                .push(message);
            Value::Undefined
        }
        67 => {
            let Some(Value::Func(func)) = args.first().copied() else {
                return Value::Undefined;
            };
            let delay = args
                .get(1)
                .map_or(0.0, |value| value.to_f64(&vm.heap))
                .max(1.0) as u64;
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let tid = st.next_timer;
            st.next_timer = st.next_timer.saturating_add(1);
            let now = st.now_ms;
            st.timers
                .push((tid, now.saturating_add(delay), delay, func));
            Value::Int(tid as i32)
        }
        66 => {
            let Some(tid) = args.first().map(|v| v.to_i32(&vm.heap)) else {
                return Value::Bool(false);
            };
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let before = st.timers.len();
            st.timers
                .retain(|(existing, _, _, _)| *existing as i32 != tid);
            Value::Bool(st.timers.len() < before)
        }
        98 => {
            // queueMicrotask (HTML §8.1.5): a true microtask, drained at
            // the checkpoint before macrotask timers — not a repeating
            // 1ms interval timer (which refired MSE sourceopen forever).
            let Some(Value::Func(func)) = args.first().copied() else {
                return Value::Undefined;
            };
            vm.microtasks
                .push_back(super::exec_async::Microtask::Callback {
                    func,
                    source: None,
                    args: Vec::new(),
                    promise: None,
                });
            Value::Undefined
        }
        _ => Value::Undefined,
    }
}
