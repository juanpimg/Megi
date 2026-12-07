//! Additive bridge to Megi's own ECMAScript interpreter.
//!
//! Boa remains the default while the WPT/Test262 gate is green. Feature
//! `native-js` exposes the owned runtime so the two engines can be compared
//! on identical sources before the final cutover (docs/JAVASCRIPT-STRATEGY.md).

use crate::JsError;

pub use megi_js_native::{Budget, Interpreter, JsError as NativeError, Value};

impl From<crate::runtime::Budget> for megi_js_native::Budget {
    fn from(value: crate::runtime::Budget) -> Self {
        Self {
            loop_iterations: value.loop_iterations,
            max_steps: value.loop_iterations.saturating_mul(4),
            recursion_limit: value.recursion_limit as u32,
            max_heap_bytes: value.stack_size_limit.saturating_mul(64),
        }
    }
}

/// Evaluate an ECMAScript subset script with Megi's own interpreter.
///
/// The completion value is stringified exactly as `JsRuntime::eval` does, so a
/// caller can A/B both engines without changing its result handling.
pub fn eval_native(source: &str, budget: Budget) -> Result<String, JsError> {
    if source.len() > 16 * 1024 * 1024 {
        return Err(JsError::Budget("script source exceeds byte cap".into()));
    }
    let mut interpreter = Interpreter::new(budget);
    match interpreter.eval(source, "<native>") {
        Ok(value) => Ok(value.to_js_string()),
        Err(error) => Err(map_native_error(&mut interpreter, error, source)),
    }
}

/// Maps a native error preserving what the Boa realm reports: the thrown
/// value's `Name: message` (ECMA-262 §20.5.1) and the source line of a
/// syntax error.
pub(crate) fn map_native_error(
    interpreter: &mut Interpreter,
    error: NativeError,
    source: &str,
) -> JsError {
    match error {
        NativeError::Syntax { message, offset } => {
            let offset = offset.min(source.len());
            let line = source.as_bytes()[..offset]
                .iter()
                .filter(|byte| **byte == b'\n')
                .count()
                + 1;
            JsError::Syntax(format!("{message} at line {line} (offset {offset})"))
        }
        NativeError::Thrown(value) => JsError::Runtime(interpreter.thrown_message(&value)),
        other => map_error(other),
    }
}

pub(crate) fn map_error(error: NativeError) -> JsError {
    match error {
        NativeError::Syntax { message, offset } => {
            JsError::Syntax(format!("{message} at {offset}"))
        }
        NativeError::Runtime(message) => JsError::Runtime(message),
        NativeError::Thrown(value) => JsError::Runtime(format!("thrown value: {value:?}")),
        NativeError::Budget(name) => JsError::Budget(name.into()),
        NativeError::Internal(message) => JsError::Internal(message),
    }
}
