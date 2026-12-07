//! Native built-in dispatch and comparison helpers.

use super::*;

impl Interpreter {
    pub(super) fn call_native(
        &mut self,
        id: u32,
        this: Value,
        args: &[Value],
    ) -> Result<Value, JsError> {
        let arg = |index: usize| args.get(index).cloned().unwrap_or(Value::Undefined);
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
        if (40..=75).contains(&id) || matches!(id, 9 | 76..=79 | 91..=98) {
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
            0 | 20 | 21 | 22 | 23 => {
                let level = match id {
                    21 => "info",
                    22 => "warn",
                    23 => "error",
                    _ => "log",
                };
                self.console.push((
                    level.to_owned(),
                    args.iter()
                        .map(Value::to_js_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                ));
                Value::Undefined
            }
            // WHATWG Console §2.2/§2.3: `assert` only reports a failing
            // condition; `debug` and `table` are capture levels of their own.
            24 => {
                if !arg(0).is_truthy() {
                    self.console.push((
                        "assert".to_owned(),
                        args.iter()
                            .skip(1)
                            .map(Value::to_js_string)
                            .collect::<Vec<_>>()
                            .join(" "),
                    ));
                }
                Value::Undefined
            }
            25 | 26 => {
                self.console.push((
                    if id == 25 { "debug" } else { "table" }.to_owned(),
                    args.iter()
                        .map(Value::to_js_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                ));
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
            4 => Value::String(arg(0).to_js_string()),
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
