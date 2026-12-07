//! Judge a `negative:` Test262 case (INTERPRETING.md, `negative`).
//!
//! A negative test passes only when the thrown constructor and the phase match
//! the frontmatter: `parse` for source-text/early errors, `resolution` for
//! module resolution and `runtime` for evaluation. For non-`raw` sources the
//! runner prepends a marker assignment, so "did evaluation start?" is observed
//! instead of guessed from the error text.

use megi_js::{JsError, JsRuntime};

use super::frontmatter::{Negative, NegativePhase};
use super::result::Outcome;

/// Check the outcome of evaluating one negative test.
pub(super) fn check_negative(
    runtime: &mut JsRuntime,
    result: Result<String, JsError>,
    expected: &Negative,
    marker_used: bool,
) -> Outcome {
    let error = match result {
        Ok(_) => {
            return Outcome::Fail(format!(
                "expected {} in {} phase but the test completed",
                expected.error_type,
                expected.phase.as_str()
            ));
        }
        Err(error) => error,
    };
    let started = marker_used
        && runtime
            .eval("globalThis.__test262_started__ === true", "<test262-phase>")
            .ok()
            .as_deref()
            == Some("true");
    let actual = actual_phase(&error, started);
    if actual != expected.phase {
        return Outcome::Fail(format!(
            "expected {} in {} phase, got {} in {} phase ({error})",
            expected.error_type,
            expected.phase.as_str(),
            error_name(&error),
            actual.as_str()
        ));
    }
    if !error_matches(&error, &expected.error_type) {
        return Outcome::Fail(format!(
            "expected {}, got {} ({error})",
            expected.error_type,
            error_name(&error)
        ));
    }
    Outcome::Pass
}

fn actual_phase(error: &JsError, started: bool) -> NegativePhase {
    match error {
        JsError::Syntax(_) | JsError::ModuleSyntax(_) => NegativePhase::Parse,
        JsError::ModuleNotFound(_)
        | JsError::ModuleExport(_)
        | JsError::ModuleCycle(_)
        | JsError::ImportMap(_)
        | JsError::ImportMapBlocked(_) => NegativePhase::Resolution,
        _ if started => NegativePhase::Runtime,
        _ => NegativePhase::Parse,
    }
}

fn error_name(error: &JsError) -> String {
    match error {
        JsError::Syntax(_) => "SyntaxError".to_owned(),
        JsError::Runtime(message) => message
            .split(':')
            .next()
            .unwrap_or("Error")
            .trim()
            .to_owned(),
        other => other.to_string(),
    }
}

fn error_matches(error: &JsError, expected: &str) -> bool {
    let name = error_name(error);
    name == expected || name.contains(expected) || error.to_string().contains(expected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_type_matching_uses_the_constructor_name() {
        let error = JsError::Runtime("ReferenceError: missing is not defined".to_owned());
        assert!(error_matches(&error, "ReferenceError"));
        assert!(!error_matches(&error, "TypeError"));
        let syntax = JsError::Syntax("unexpected token".to_owned());
        assert!(error_matches(&syntax, "SyntaxError"));
    }

    #[test]
    fn phase_is_parse_before_the_marker_and_runtime_after_it() {
        assert_eq!(
            actual_phase(&JsError::Syntax("x".to_owned()), false),
            NegativePhase::Parse
        );
        assert_eq!(
            actual_phase(&JsError::Runtime("TypeError: x".to_owned()), true),
            NegativePhase::Runtime
        );
        assert_eq!(
            actual_phase(&JsError::ModuleNotFound("x".to_owned()), false),
            NegativePhase::Resolution
        );
    }
}
