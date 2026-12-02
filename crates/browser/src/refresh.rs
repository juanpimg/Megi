use std::time::{Duration, Instant};

pub const DEFAULT_REFRESH_MS: u64 = 250;

pub const MIN_REFRESH_MS: u64 = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefreshPolicy {
    interval: Option<Duration>,
}

impl RefreshPolicy {
    pub const fn disabled() -> Self {
        Self { interval: None }
    }

    pub fn every_ms(ms: u64) -> Self {
        if ms == 0 {
            Self::disabled()
        } else {
            Self {
                interval: Some(Duration::from_millis(ms.max(MIN_REFRESH_MS))),
            }
        }
    }

    pub const fn is_enabled(&self) -> bool {
        self.interval.is_some()
    }

    pub const fn interval(&self) -> Option<Duration> {
        self.interval
    }

    pub const fn interval_or_default(&self) -> Duration {
        match self.interval {
            Some(interval) => interval,
            None => Duration::from_millis(DEFAULT_REFRESH_MS),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RefreshTimer {
    policy: RefreshPolicy,
    deadline: Option<Instant>,
}

impl RefreshTimer {
    pub const fn new(policy: RefreshPolicy) -> Self {
        Self {
            policy,
            deadline: None,
        }
    }

    pub fn set_policy(&mut self, policy: RefreshPolicy) {
        self.policy = policy;
        if !policy.is_enabled() {
            self.deadline = None;
        }
    }

    pub const fn policy(&self) -> RefreshPolicy {
        self.policy
    }

    pub fn should_refresh(&self, scripts_executed: usize, script_timers_pending: usize) -> bool {
        self.policy.is_enabled() && scripts_executed > 0 && script_timers_pending > 0
    }

    pub fn schedule(&mut self, now: Instant) -> Option<Instant> {
        let interval = self.policy.interval?;
        let deadline = now.checked_add(interval).unwrap_or(now);
        self.deadline = Some(deadline);
        Some(deadline)
    }

    pub fn clear(&mut self) {
        self.deadline = None;
    }

    pub const fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    pub fn take_due(&mut self, now: Instant) -> bool {
        if self.deadline.is_some_and(|deadline| now >= deadline) {
            self.deadline = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn disabled_policy_never_refreshes() {
        let timer = RefreshTimer::new(RefreshPolicy::disabled());
        assert!(!timer.policy().is_enabled());
        assert!(!timer.should_refresh(5, 3));
        let mut timer = timer;
        assert_eq!(timer.schedule(Instant::now()), None);
    }

    #[test]
    fn every_ms_zero_disables_and_clamps_the_minimum() {
        assert!(!RefreshPolicy::every_ms(0).is_enabled());
        assert_eq!(
            RefreshPolicy::every_ms(1).interval(),
            Some(Duration::from_millis(MIN_REFRESH_MS))
        );
        assert_eq!(
            RefreshPolicy::every_ms(250).interval(),
            Some(Duration::from_millis(250))
        );
        assert_eq!(
            RefreshPolicy::every_ms(250).interval_or_default(),
            Duration::from_millis(250)
        );
    }

    #[test]
    fn refresh_only_when_scripts_left_timers_pending() {
        let timer = RefreshTimer::new(RefreshPolicy::every_ms(250));
        assert!(
            timer.should_refresh(1, 1),
            "setInterval keeps pending timers"
        );
        assert!(!timer.should_refresh(0, 3), "no scripts executed");
        assert!(!timer.should_refresh(1, 0), "no pending timers ⇒ no loop");
    }

    #[test]
    fn deadline_fires_once_and_clears() {
        let start = Instant::now();
        let mut timer = RefreshTimer::new(RefreshPolicy::every_ms(250));
        assert!(!timer.take_due(start));
        let deadline = timer.schedule(start).expect("armed");
        assert_eq!(timer.deadline(), Some(deadline));
        assert!(!timer.take_due(start + Duration::from_millis(249)));
        assert!(timer.take_due(deadline));
        assert_eq!(
            timer.deadline(),
            None,
            "one-shot: must be re-armed by the next frame"
        );
        assert!(!timer.take_due(deadline + Duration::from_secs(1)));
    }

    #[test]
    fn disabling_the_policy_clears_the_deadline() {
        let start = Instant::now();
        let mut timer = RefreshTimer::new(RefreshPolicy::every_ms(100));
        timer.schedule(start);
        timer.set_policy(RefreshPolicy::disabled());
        assert_eq!(timer.deadline(), None);
        assert!(!timer.should_refresh(1, 1));
    }
}
