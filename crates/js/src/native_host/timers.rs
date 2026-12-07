//! Virtual-clock timer scheduler for the persistent [`super::DocumentRealm`].
//!
//! WHATWG HTML §8.1.7: `setTimeout`/`setInterval` handlers run as tasks in due
//! order. The realm has no OS event loop, so [`TimerState`] keeps the queue in the
//! host and a command pumps it on a monotonic virtual clock (see
//! [`super::DocumentRealm::pump_timers`] for the policy).

use megi_js_native::Value;

/// One queued timer callback.
struct Timer {
    id: u64,
    due_ms: u64,
    /// `Some(period)` for `setInterval`, `None` for `setTimeout`.
    interval_ms: Option<u64>,
    callback: Value,
}

/// Timer queue and virtual clock owned by one realm.
#[derive(Default)]
pub(super) struct TimerState {
    next_id: u64,
    clock_ms: u64,
    /// Timers due after this instant wait for a later command.
    deadline_ms: u64,
    timers: Vec<Timer>,
}

impl TimerState {
    /// Schedules `callback` at `clock + delay`; intervals repeat every `max(delay, 1)`.
    pub(super) fn schedule(&mut self, callback: Value, delay_ms: u64, repeat: bool) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        self.timers.push(Timer {
            id,
            due_ms: self.clock_ms.saturating_add(delay_ms),
            interval_ms: repeat.then_some(delay_ms.max(1)),
            callback,
        });
        id
    }

    /// Cancels `id` (both timeout and interval share one id space).
    pub(super) fn clear(&mut self, id: u64) {
        self.timers.retain(|timer| timer.id != id);
    }

    /// Allows this command to advance the clock up to `horizon_ms` further.
    pub(super) fn begin_round(&mut self, horizon_ms: u64) {
        self.deadline_ms = self.clock_ms.saturating_add(horizon_ms);
    }

    /// Pops the earliest timer due by the deadline, advancing the clock to it.
    ///
    /// Intervals are rescheduled before the callback runs, so `clearInterval(id)`
    /// inside the callback cancels the next occurrence.
    pub(super) fn next(&mut self) -> Option<Value> {
        let found = self
            .timers
            .iter()
            .enumerate()
            .filter(|(_, timer)| timer.due_ms <= self.deadline_ms)
            .min_by_key(|(_, timer)| (timer.due_ms, timer.id))
            .map(|(index, timer)| (index, timer.due_ms));
        let (index, due_ms) = found?;
        self.clock_ms = self.clock_ms.max(due_ms);
        let timer = &mut self.timers[index];
        let callback = timer.callback.clone();
        match timer.interval_ms {
            Some(period) => timer.due_ms = due_ms.saturating_add(period),
            None => {
                self.timers.remove(index);
            }
        }
        Some(callback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_in_due_order_and_reschedules_intervals() {
        let mut timers = TimerState::default();
        timers.schedule(Value::Number(20.0), 20, false);
        let interval = timers.schedule(Value::Number(10.0), 10, true);
        timers.begin_round(1000);
        assert_eq!(timers.next(), Some(Value::Number(10.0)));
        assert_eq!(timers.next(), Some(Value::Number(20.0)));
        assert_eq!(timers.next(), Some(Value::Number(10.0)));
        timers.clear(interval);
        assert_eq!(timers.next(), None);
    }

    #[test]
    fn horizon_keeps_long_timers_pending() {
        let mut timers = TimerState::default();
        timers.schedule(Value::Number(1.0), 5000, false);
        timers.begin_round(1000);
        assert_eq!(timers.next(), None);
        timers.begin_round(5000);
        assert_eq!(timers.next(), Some(Value::Number(1.0)));
    }
}
