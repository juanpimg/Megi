//! Virtual clock, timers and native callback delivery.

use super::*;

impl JsRuntime {
    /// Number of pending `requestAnimationFrame` callbacks.
    pub fn pending_animation_frames(&self) -> usize {
        host_ref(&self.context)
            .map(|host| host.timers.animation_len())
            .unwrap_or(0)
    }

    /// Advances the injectable virtual clock by `delta` and runs the timers now due.
    pub fn advance(&mut self, delta: std::time::Duration) -> Result<u64, JsError> {
        let result = crate::events::advance_clock(&mut self.context, delta);
        if let Err(error) = &result {
            let message = error.to_string();
            let _ = crate::events::report_uncaught(&mut self.context, &message, "<timer>");
        }
        result
    }

    /// Moves the virtual clock to `deadline_ms` and runs every timer due up to then.
    pub fn run_until(&mut self, deadline_ms: u64) -> Result<usize, JsError> {
        // Bound the unbudgeted entry point: a self-rearming zero-delay timer would never
        // let the loop return otherwise.
        self.run_until_with_budget(deadline_ms, 100_000)
    }

    /// [`Self::run_until`] that runs at most `max_timers` callbacks.
    ///
    /// The render event loop passes its remaining `max_tasks` budget so one batch cannot
    /// overshoot the documented cap.
    pub fn run_until_with_budget(
        &mut self,
        deadline_ms: u64,
        max_timers: usize,
    ) -> Result<usize, JsError> {
        // Timer callbacks must not inherit the loop limit of the last script eval (#1215).
        self.apply_current_budget();
        let result = crate::events::run_until(&mut self.context, deadline_ms, max_timers);
        if let Err(error) = &result {
            let message = error.to_string();
            let _ = crate::events::report_uncaught(&mut self.context, &message, "<timer>");
        }
        // The native engine's timers are mirrored into the Boa host scheduler so
        // the virtual clock stays authoritative. Their callbacks live only in the
        // native state, so fire the ones whose scheduler entry has been consumed.
        let Some(native_state) = self.native_state.as_ref() else {
            return result;
        };
        // Skip native timer callbacks when native engine is disabled.
        if native_state.lock().map(|s| s.force_boa).unwrap_or(false) {
            return result;
        }
        let live_ids: Vec<u64> = host_ref(&self.context)
            .map(|host| host.timers.ids().collect())
            .unwrap_or_default();
        let timestamp = host_ref(&self.context)
            .map(|host| host.now_ms())
            .unwrap_or_default();
        let Ok(mut state) = native_state.lock() else {
            return result;
        };
        let mut fired_timeouts = Vec::new();
        state.timer_callbacks.retain(|(id, callback)| {
            if live_ids.contains(id) {
                true
            } else {
                fired_timeouts.push(callback.clone());
                false
            }
        });
        let mut fired_frames = Vec::new();
        state.animation_callbacks.retain(|(id, callback)| {
            if live_ids.contains(id) {
                true
            } else {
                fired_frames.push(callback.clone());
                false
            }
        });
        drop(state);
        if let Some(realm) = &mut self.native_realm {
            for callback in fired_timeouts {
                realm.define_global_value("__megi_native_timer_callback", callback);
                if let Err(error) = realm.eval("__megi_native_timer_callback();", "<timer>") {
                    // HTML §8.1.3.1: timer exceptions reach `window.onerror`.
                    let message = realm.error_message(&error);
                    realm.define_global_value(
                        "__megi_uncaught_message",
                        megi_js_native::Value::String(message),
                    );
                    let _ = realm.eval(
                        "(function(){var cb=window.onerror;if(typeof cb==='function'){try{cb(__megi_uncaught_message,'<timer>');}catch(e){}}})()",
                        "<timer-onerror>",
                    );
                }
            }
            // WHATWG HTML §8.1.7.4: frame callbacks receive the frame timestamp.
            for callback in fired_frames {
                realm.define_global_value("__megi_native_timer_callback", callback);
                realm.define_global_value(
                    "__megi_native_frame_timestamp",
                    megi_js_native::Value::Number(timestamp as f64),
                );
                if let Err(error) = realm.eval(
                    "__megi_native_timer_callback(__megi_native_frame_timestamp);",
                    "<animation-frame>",
                ) {
                    // HTML §8.1.3.1: frame exceptions reach `window.onerror`.
                    let message = realm.error_message(&error);
                    realm.define_global_value(
                        "__megi_uncaught_message",
                        megi_js_native::Value::String(message),
                    );
                    let _ = realm.eval(
                        "(function(){var cb=window.onerror;if(typeof cb==='function'){try{cb(__megi_uncaught_message,'<animation-frame>');}catch(e){}}})()",
                        "<animation-frame-onerror>",
                    );
                }
            }
        }
        // Timers scheduled and cancelled by the callbacks themselves now reach
        // the shared queue (a callback may schedule another frame).
        let (scheduled, cancelled) = native_state
            .lock()
            .map(|mut state| {
                (
                    std::mem::take(&mut state.timers),
                    std::mem::take(&mut state.cancelled_timers),
                )
            })
            .unwrap_or_default();
        crate::runtime::with_context_host(&mut self.context, |host| {
            for (id, delay, repeat, animation) in scheduled {
                let now = host.now_ms();
                host.timers.push(crate::host::TimerEntry {
                    id,
                    due_ms: now.saturating_add(delay),
                    interval_ms: repeat.then_some(delay.max(1)),
                    animation,
                });
            }
            for (id, animation) in cancelled {
                host.timers.cancel(id, animation);
            }
        });
        // Native callbacks mutate the native realm's cloned document; publish
        // those changes back to the Boa host so later DOM reads see them.
        if let Ok(state) = native_state.lock()
            && let Some(document) = state.document.clone()
        {
            let _ = with_context_host(&mut self.context, |host| host.document = document);
        }
        result
    }

    /// Number of pending timers.
    pub fn pending_timers(&self) -> usize {
        host_ref(&self.context)
            .map(|host| host.timers.len())
            .unwrap_or(0)
    }

    /// Earliest live timer due timestamp in milliseconds, if any timer is pending.
    pub fn next_timer_due_ms(&mut self) -> Option<u64> {
        with_context_host(&mut self.context, |host| host.timers.next_due_ms()).flatten()
    }

    /// Current scheduler time in milliseconds (virtual clock after `advance`/`run_until`).
    pub fn now_ms(&self) -> u64 {
        host_ref(&self.context)
            .map(|host| host.now_ms())
            .unwrap_or(0)
    }
}
