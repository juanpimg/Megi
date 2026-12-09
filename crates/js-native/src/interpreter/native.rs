//! Native built-in dispatch and comparison helpers.

use super::*;

/// Id of the global `Function` constructor. A sentinel outside every builtin
/// range and above any host id, intercepted before the host bridge.
pub(crate) const FUNCTION_CONSTRUCTOR: u32 = u32::MAX - 1;

impl Interpreter {
    /// ECMA-262 §20.1.1.1: builds a function from parameter and body strings.
    fn function_constructor(&mut self, args: &[Value]) -> Result<Value, JsError> {
        let mut texts: Vec<String> = args.iter().map(Value::to_js_string).collect();
        let body = texts.pop().unwrap_or_default();
        let params = texts.join(",");
        let source = format!("function anonymous({params}) {{\n{body}\n}}");
        let program = crate::parser::parse_program(&source).map_err(|error| JsError::Syntax {
            message: error.message,
            offset: error.offset,
        })?;
        let Some(crate::parser::Stmt::Function(_name, params, body, is_async)) =
            program.body.into_iter().next()
        else {
            return Err(JsError::Runtime(
                "Function constructor: source is not a function".into(),
            ));
        };
        let globals = self.globals;
        self.make_function(Some("anonymous".into()), params, body, globals, is_async)
    }

    pub(super) fn call_native(
        &mut self,
        id: u32,
        this: Value,
        args: &[Value],
    ) -> Result<Value, JsError> {
        // ECMA-262 §20.1.1: the Function constructor compiles source on demand.
        // Its id is outside every builtin range and is intercepted before the
        // host bridge (>= 100).
        if id == FUNCTION_CONSTRUCTOR {
            return self.function_constructor(args);
        }
        let arg = |index: usize| args.get(index).cloned().unwrap_or(Value::Undefined);
        // With an embedder, console levels go through the host bridge so every
        // entry keeps its call order; without one the realm captures them itself.
        let id = if self.host.is_some() {
            match id {
                20..=23 => id + 114,
                other => other,
            }
        } else {
            id
        };
        // String/array builtins remapped off the HEAD Math/Object ids; these
        // are interpreter builtins, not host bridge calls (#1189).
        if (220..=240).contains(&id) {
            return self.builtin(id, this, args);
        }
        if id >= 100 {
            // WHATWG HTML §8.5.2: history state is serialized with JSON.stringify before
            // it reaches the host provider. Native hosts only receive owned values.
            if id == 651 || id == 655 {
                let serialized = args
                    .first()
                    .map(|value| self.stringify(value))
                    .unwrap_or_else(|| "null".to_owned());
                let mut rewritten = args.to_vec();
                if rewritten.is_empty() {
                    rewritten.push(Value::Null);
                } else {
                    rewritten[0] = Value::String(serialized);
                }
                if let Some(host) = self.host.as_ref() {
                    return match host.call_result(id, &this, &rewritten) {
                        Ok(Some(value)) => Ok(value),
                        Ok(None) => Ok(Value::Undefined),
                        Err(thrown) => Err(JsError::Thrown(thrown)),
                    };
                }
                return Ok(Value::Undefined);
            }
            if let Some(host) = self.host.as_ref() {
                return match host.call_result(id, &this, args) {
                    Ok(Some(value)) => Ok(value),
                    Ok(None) => Ok(Value::Undefined),
                    Err(thrown) => Err(JsError::Thrown(thrown)),
                };
            }
            return Ok(Value::Undefined);
        }
        if matches!(id, 15..=19 | 24..=29 | 31..=39 | 47..=49) {
            return self.prototype_builtin(id, this, args);
        }
        if (80..=90).contains(&id) {
            return self.promise_builtin(id, this, args);
        }
        if (40..=75).contains(&id)
            || matches!(id, 9 | 15..=17 | 31..=39 | 76..=79 | 91..=98 | 200..=222 | 210..=238)
        {
            return self.builtin(id, this, args);
        }
        Ok(match id {
            30 => {
                let (source, flags) = match this {
                    Value::Regex(source, flags) => (source, flags),
                    _ => (String::new(), String::new()),
                };
                Value::Bool(crate::value::regex_test(
                    &source,
                    &flags,
                    &arg(0).to_js_string(),
                ))
            }
            0 | 20..=29 => {
                // WHATWG Console: no-op members (group, groupEnd, ...) produce no entry.
                if id == 29 {
                    return Ok(Value::Undefined);
                }
                if id == 25 && arg(0).is_truthy() {
                    return Ok(Value::Undefined);
                }
                let level = match id {
                    21 => "info",
                    22 => "warn",
                    23 => "error",
                    24 => "debug",
                    25 => "assert",
                    26 => "table",
                    27 => "dir",
                    28 => "trace",
                    _ => "log",
                };
                let mut parts = Vec::new();
                if id == 25 {
                    parts.push("Assertion failed".to_owned());
                    parts.extend(
                        args.get(1..)
                            .unwrap_or_default()
                            .iter()
                            .map(Value::to_js_string),
                    );
                } else {
                    parts.extend(args.iter().map(Value::to_js_string));
                }
                self.console.push((level.to_owned(), parts.join(" ")));
                Value::Undefined
            }
            10 => Value::Number(arg(0).to_number().floor()),
            11 => Value::Number(arg(0).to_number().ceil()),
            12 => Value::Number(arg(0).to_number().round()),
            13 => Value::Number(
                args.iter()
                    .map(Value::to_number)
                    .fold(f64::NEG_INFINITY, f64::max),
            ),
            14 => Value::Number(
                args.iter()
                    .map(Value::to_number)
                    .fold(f64::INFINITY, f64::min),
            ),
            // Math.pow (ECMA-262 §21.3.2.26).
            18 => Value::Number(arg(0).to_number().powf(arg(1).to_number())),
            2 => {
                let text = arg(0).to_js_string();
                let radix = arg(1).to_number() as u32;
                let digits = if radix == 0 || radix == 10 {
                    text.trim().parse::<f64>().unwrap_or(f64::NAN)
                } else {
                    i64::from_str_radix(text.trim(), radix)
                        .map(|v| v as f64)
                        .unwrap_or(f64::NAN)
                };
                Value::Number(digits)
            }
            3 => Value::Number(arg(0).to_number()),
            4 => Value::String(self.coerce_to_string(&arg(0))?),
            5 => Value::Bool(arg(0).is_truthy()),
            // ECMA-262 §21.4.1.1: Date.now(), milliseconds since the epoch.
            99 => {
                let millis = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|elapsed| elapsed.as_millis() as f64)
                    .unwrap_or(0.0);
                Value::Number(millis)
            }
            _ => Value::Undefined,
        })
    }
}

pub(super) fn strict_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => a == b,
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Object(a), Value::Object(b)) => a == b,
        (Value::Function(a, ea), Value::Function(b, eb)) => a == b && ea == eb,
        (Value::Native(a), Value::Native(b)) => a == b,
        (Value::Promise(a), Value::Promise(b)) => a == b,
        (Value::Regex(a, fa), Value::Regex(b, fb)) => a == b && fa == fb,
        (Value::Undefined, Value::Undefined) | (Value::Null, Value::Null) => true,
        _ => false,
    }
}

pub(super) fn loose_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Undefined, Value::Undefined)
        | (Value::Null, Value::Null)
        | (Value::Undefined, Value::Null)
        | (Value::Null, Value::Undefined) => true,
        (
            Value::Number(_) | Value::String(_) | Value::Bool(_),
            Value::Number(_) | Value::String(_) | Value::Bool(_),
        ) => left.to_number() == right.to_number(),
        _ => strict_equal(left, right),
    }
}

pub(super) fn compare<F: Fn(f64, f64) -> bool, S: Fn(&str, &str) -> bool>(
    left: &Value,
    right: &Value,
    numbers: F,
    strings: S,
) -> bool {
    match (left, right) {
        (Value::String(a), Value::String(b)) => strings(a, b),
        _ => numbers(left.to_number(), right.to_number()),
    }
}
