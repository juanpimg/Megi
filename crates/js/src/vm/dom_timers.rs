//! Timer scheduling natives (`setTimeout`/`clearTimeout`/`setInterval`/
//! `queueMicrotask`) for the DOM host. Split from `dom_vm_host` for the
//! per-file size cap.

use std::sync::{Arc, Mutex, PoisonError};

use super::Vm;
use super::dom_host_state::NativeHostState;
use super::value::Value;

/// WHATWG HTML §8.1.5: a non-callable, non-string timer callback throws.
fn callable_or_throw(vm: &mut Vm, args: &[Value]) -> Option<super::value::FuncId> {
    match args.first().copied() {
        Some(Value::Func(func)) => Some(func),
        Some(Value::NativeFunc(native_id)) => {
            // Host callbacks such as promise resolve arrive as natives:
            // wrap them in a marker closure the timer queue can fire.
            match vm.wrap_native_bound(native_id, None, Vec::new()) {
                Value::Func(func) => Some(func),
                _ => None,
            }
        }
        // String timers (code-eval form) stay unsupported, as before.
        Some(Value::Str(_)) => None,
        _ => {
            let message = Value::Str(vm.heap.intern("Argument 1 is not callable"));
            let error = super::exec_collections::error_builtin(
                91,
                Value::Undefined,
                &[message],
                &mut vm.heap,
            );
            vm.last_error = Some(super::token::VmError::Thrown(error));
            None
        }
    }
}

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
            let Some(func) = callable_or_throw(vm, args) else {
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
            let Some(func) = callable_or_throw(vm, args) else {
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
            // HTML §8.1.5: clearTimeout/clearInterval return undefined.
            if let Some(tid) = args.first().map(|v| v.to_i32(&vm.heap)) {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.timers
                    .retain(|(existing, _, _, _)| *existing as i32 != tid);
            }
            Value::Undefined
        }
        98 => {
            // queueMicrotask (HTML §8.1.5): a true microtask, drained at
            // the checkpoint before macrotask timers — not a repeating
            // 1ms interval timer (which refired MSE sourceopen forever).
            let Some(func) = callable_or_throw(vm, args) else {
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
