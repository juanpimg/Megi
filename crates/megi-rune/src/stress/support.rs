//! Shared settling helpers for the stress tests.

use rune::Runtime;

use crate::state::State;

/// Pumps frames until `predicate` holds, or panics after ~30 s of wall clock.
///
/// The budget is generous on purpose: a shared CI runner can be several times
/// slower than a developer machine, and a settling timeout is not a bug report.
pub(super) fn wait_for_worker(rt: &mut Runtime<State>, predicate: impl Fn(&State) -> bool) {
    for i in 0..2000 {
        rt.frame(i as f64 * (1.0 / 60.0));
        if predicate(&rt.state) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    panic!("the render worker did not settle in time");
}

/// Lets the debounced resize land so page geometry is final before a test measures it.
pub(super) fn settle(rt: &mut Runtime<State>) {
    for _ in 0..3 {
        rt.frame(0.3);
        wait_for_worker(rt, |s| !s.tab().loading && s.tab().page_complete);
    }
}
