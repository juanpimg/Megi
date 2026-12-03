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
    let value = interpreter.eval(source, "<native>").map_err(map_error)?;
    Ok(value.to_js_string())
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
