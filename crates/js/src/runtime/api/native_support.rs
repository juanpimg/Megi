//! Native-engine support helpers for the runtime API (#1189).
//!
//! The native realm keeps its own copies of the document and the timer queue,
//! so the runtime has to flush mutations and mirror timers into the host. These
//! helpers are split out of `runtime_impl` to keep every file under the size
//! limit (AGENTS.md §4).

use super::*;

impl JsRuntime {
    /// Moves native timers scheduled (or cancelled) in the native realm into the
    /// host scheduler, which owns the virtual clock (#1189).
    #[cfg(feature = "engine-native")]
    pub(super) fn mirror_native_timers(&mut self) {
        let Some(native_state) = self.native_state.clone() else {
            return;
        };
        let (scheduled, cancelled) = {
            let mut state = native_state.lock().expect("native state lock");
            (
                std::mem::take(&mut state.timers),
                std::mem::take(&mut state.cancelled_timers),
            )
        };
        if scheduled.is_empty() && cancelled.is_empty() {
            return;
        }
        let _ = with_context_host(&mut self.context, |host| {
            for (id, delay, _, _) in scheduled {
                let now = host.now_ms();
                host.timers.push(crate::host::TimerEntry {
                    id,
                    due_ms: now.saturating_add(delay),
                    interval_ms: None,
                    animation: false,
                });
            }
            for (id, animation) in cancelled {
                host.timers.cancel(id, animation);
            }
        });
    }

    /// Evaluates an internal snippet directly on the native realm and flushes the
    /// document it may have mutated back to the host (#1189).
    #[cfg(feature = "engine-native")]
    pub(super) fn eval_in_native_realm(&mut self, source: &str) -> Result<(), JsError> {
        let Some(realm) = &mut self.native_realm else {
            return Ok(());
        };
        let result = realm.eval(source, "<native-event>");
        self.mirror_native_timers();
        if let Some(state) = &self.native_state {
            let updated = state.lock().expect("native state lock").document.clone();
            if let Some(document) = updated {
                let _ = with_context_host(&mut self.context, |host| host.document = document);
            }
        }
        result.map(|_| ()).map_err(|error| {
            let message = describe_native_error(&error);
            JsError::classify(&message)
        })
    }
}

/// Human-readable text for an error from the native interpreter.
#[cfg(feature = "engine-native")]
pub(super) fn describe_native_error(error: &megi_js_native::JsError) -> String {
    match error {
        megi_js_native::JsError::Syntax { message, .. }
        | megi_js_native::JsError::Runtime(message)
        | megi_js_native::JsError::Internal(message) => message.clone(),
        megi_js_native::JsError::Budget(kind) => format!("budget exceeded: {kind}"),
        megi_js_native::JsError::Thrown(value) => value.to_js_string(),
    }
}

impl JsRuntime {
    /// Allows the native engine to evaluate scripts of this runtime (#1189).
    pub fn set_allow_native_engine(&mut self, allow: bool) {
        if let Some(state) = &self.native_state {
            state.lock().expect("native state lock").force_boa = !allow;
        }
    }

    /// Scripts the native parser could not handle and Boa took over (#1189).
    pub fn native_fallbacks(&self) -> u64 {
        self.native_state
            .as_ref()
            .map(|state| state.lock().expect("native state lock").native_fallbacks)
            .unwrap_or(0)
    }

    /// Scripts executed by the native realm so far (#1189).
    pub fn native_evaluations(&self) -> u64 {
        self.native_state
            .as_ref()
            .map(|state| state.lock().expect("native state lock").native_evaluations)
            .unwrap_or(0)
    }
}
