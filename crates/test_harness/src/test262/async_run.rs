//! Drive `flags: [async]` Test262 cases to a verdict.
//!
//! `doneprintHandle.js` reports through the host `print`, so the harness pumps
//! microtasks and virtual timers until a `Test262:AsyncTestComplete` or
//! `Test262:AsyncTestFailure:` line appears, or until nothing is left to run
//! (a failure: an async test that never calls `$DONE` must not pass).

use megi_js::JsRuntime;

use super::result::Outcome;

/// Pump the runtime until `$DONE` printed a verdict or no work remains.
pub(super) fn finish_async(runtime: &mut JsRuntime) -> Outcome {
    let mut steps = 0usize;
    loop {
        if let Err(error) = runtime.run_microtasks() {
            return Outcome::Fail(format!("async microtasks: {error}"));
        }
        if let Some(verdict) = async_verdict(runtime) {
            return verdict;
        }
        if runtime.pending_timers() == 0 || steps >= 10_000 {
            break;
        }
        let deadline = runtime
            .next_timer_due_ms()
            .unwrap_or_else(|| runtime.now_ms());
        if let Err(error) = runtime.run_until(deadline) {
            return Outcome::Fail(format!("async timer: {error}"));
        }
        steps += 1;
    }
    match async_verdict(runtime) {
        Some(verdict) => verdict,
        None => Outcome::Fail("async test did not call $DONE".to_owned()),
    }
}

fn async_verdict(runtime: &mut JsRuntime) -> Option<Outcome> {
    let serialized = runtime
        .eval(
            "JSON.stringify(globalThis.__test262_prints__ || [])",
            "<test262-async>",
        )
        .ok()?;
    let prints: Vec<String> = serde_json::from_str(&serialized).ok()?;
    for message in prints.iter().rev() {
        if let Some(detail) = message.strip_prefix("Test262:AsyncTestFailure:") {
            return Some(Outcome::Fail(detail.trim().to_owned()));
        }
        if message == "Test262:AsyncTestComplete" {
            return Some(Outcome::Pass);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test262::harness::HOST_PRELUDE;

    #[test]
    fn async_completion_is_detected_from_print() {
        let mut runtime = JsRuntime::new().expect("runtime");
        runtime.eval(HOST_PRELUDE, "<host>").expect("prelude");
        runtime
            .eval(
                "Promise.resolve().then(function () { print('Test262:AsyncTestComplete'); });",
                "async",
            )
            .expect("async source");
        assert_eq!(finish_async(&mut runtime), Outcome::Pass);
    }

    #[test]
    fn async_without_done_is_a_failure_not_a_pass() {
        let mut runtime = JsRuntime::new().expect("runtime");
        runtime.eval(HOST_PRELUDE, "<host>").expect("prelude");
        runtime.eval("1 + 1;", "sync").expect("sync source");
        assert_eq!(
            finish_async(&mut runtime),
            Outcome::Fail("async test did not call $DONE".to_owned())
        );
    }

    #[test]
    fn async_failure_message_is_reported() {
        let mut runtime = JsRuntime::new().expect("runtime");
        runtime.eval(HOST_PRELUDE, "<host>").expect("prelude");
        runtime
            .eval(
                "print('Test262:AsyncTestFailure:Test262Error: boom');",
                "async",
            )
            .expect("async source");
        assert_eq!(
            finish_async(&mut runtime),
            Outcome::Fail("Test262Error: boom".to_owned())
        );
    }
}
