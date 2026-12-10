//! History and Location provider handlers for `DomRuntime` (split from
//! `dom_providers` for the per-file size cap).

use std::sync::{Arc, Mutex, PoisonError};

use super::dom_host_state::NativeHostState;
use super::heap::Heap;
use super::value::Value;

pub(super) fn handle_history(
    id: u16,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    match id {
        394 | 395 => {
            // History state is stored structured-cloned; the host provider
            // observes its JSON serialization (mirrors the Boa binding).
            let st_json = match args.first().copied() {
                None | Some(Value::Undefined) => "null".to_owned(),
                Some(v @ (Value::Obj(_) | Value::Str(_) | Value::Int(_) | Value::Num(_))) => {
                    let parsed = super::exec_json::json_builtin(38, &[v], heap);
                    parsed.format(heap)
                }
                Some(v) => v.format(heap),
            };
            let next_url = args
                .get(2)
                .filter(|v| !matches!(v, Value::Undefined | Value::Null))
                .map(|v| v.format(heap))
                .map(|url| {
                    #[cfg(any(feature = "js", feature = "native-vm"))]
                    {
                        let base = state
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .url
                            .clone();
                        crate::host::resolve_url_against(&base, &url)
                    }
                    #[cfg(not(any(feature = "js", feature = "native-vm")))]
                    {
                        url
                    }
                });
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let target_url = next_url.clone().unwrap_or_else(|| st.url.clone());
            if id == 394 {
                let next_idx = st.history_index + 1;
                st.history_stack.truncate(next_idx);
                st.history_stack.push((st_json.clone(), target_url));
                st.history_index = st.history_stack.len().saturating_sub(1);
            } else {
                let idx = st.history_index;
                if let Some(slot) = st.history_stack.get_mut(idx) {
                    *slot = (st_json.clone(), target_url);
                }
            }
            #[cfg(any(feature = "js", feature = "native-vm"))]
            if let Some(hp) = st.history.clone() {
                drop(st);
                hp(if id == 394 {
                    crate::host::HistoryAction::Push {
                        state: st_json,
                        url: next_url,
                    }
                } else {
                    crate::host::HistoryAction::Replace {
                        state: st_json,
                        url: next_url,
                    }
                });
            }
            Value::Undefined
        }
        396..=398 => {
            #[cfg(any(feature = "js", feature = "native-vm"))]
            let delta = match id {
                396 => -1_i64,
                397 => 1_i64,
                _ => i64::from(args.first().map_or(0, |v| v.to_i32(heap))),
            };
            #[cfg(any(feature = "js", feature = "native-vm"))]
            if let Some(hp) = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .history
                .clone()
            {
                hp(match id {
                    396 => crate::host::HistoryAction::Back,
                    397 => crate::host::HistoryAction::Forward,
                    _ => crate::host::HistoryAction::Go(delta),
                });
            }
            Value::Undefined
        }
        399 => Value::Int(
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .history_stack
                .len() as i32,
        ),
        400 => {
            // history.state returns the (structured-cloned) state value,
            // reconstructed from its JSON serialization.
            let s = {
                let st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.history_stack
                    .get(st.history_index)
                    .map_or_else(|| "null".to_owned(), |(s, _)| s.clone())
            };
            let json_value = Value::Str(heap.intern(&s));
            super::exec_json::json_builtin(37, &[json_value], heap)
        }
        _ => Value::Undefined,
    }
}

pub(super) fn handle_location_action(
    id: u16,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    heap: &Heap,
) -> Value {
    let target = args.first().map_or_else(String::new, |v| v.format(heap));
    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
    if id != 423 && !target.is_empty() {
        st.url = target.clone();
    }
    #[cfg(any(feature = "js", feature = "native-vm"))]
    if let Some(lp) = st.location.clone() {
        drop(st);
        lp(match id {
            421 => crate::host::LocationAction::Assign(target),
            422 => crate::host::LocationAction::Replace(target),
            _ => crate::host::LocationAction::Reload,
        });
    }
    Value::Undefined
}
