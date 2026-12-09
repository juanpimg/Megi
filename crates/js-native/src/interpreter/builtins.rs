//! Built-ins shared by Megi's own preludes: `Object`, `Array` and `JSON`.

use self::json::{Json, parse_json, quote_json};
use super::*;
use crate::value::format_number;

mod json;

impl Interpreter {
    pub(super) fn builtin(
        &mut self,
        id: u32,
        this: Value,
        args: &[Value],
    ) -> Result<Value, JsError> {
        let arg = |index: usize| args.get(index).cloned().unwrap_or(Value::Undefined);
        match id {
            40 => {
                let Value::Object(handle) = arg(0) else {
                    return Err(JsError::Runtime("Object.keys requires an object".into()));
                };
                let slot = &self.objects[handle as usize];
                let mut keys = Vec::new();
                if let Some(array) = &slot.array {
                    for index in 0..array.len() {
                        keys.push(Value::String(index.to_string()));
                    }
                }
                for (key, _) in &slot.properties {
                    if !keys
                        .iter()
                        .any(|value| value == &Value::String(key.clone()))
                    {
                        keys.push(Value::String(key.clone()));
                    }
                }
                Ok(Value::Object(self.new_object(Some(keys))))
            }
            41 => {
                let Value::Object(target) = arg(0) else {
                    return Err(JsError::Runtime("Object.assign requires an object".into()));
                };
                for source in &args[1..] {
                    let Value::Object(source) = source else {
                        continue;
                    };
                    let properties = self.objects[*source as usize].properties.clone();
                    for (key, value) in properties {
                        self.objects[target as usize].set(key, value);
                    }
                }
                Ok(Value::Object(target))
            }
            42 => {
                // ECMA-262 §20.1.2.3: functions are objects too. WebIDL
                // preludes rename generated constructors via
                // Object.defineProperty(C, 'name', { value: ... }).
                let key = arg(1).to_js_string();
                let value = match arg(2) {
                    Value::Object(descriptor) => self.objects[descriptor as usize]
                        .get("value")
                        .unwrap_or(Value::Undefined),
                    other => other,
                };
                match arg(0) {
                    Value::Object(target) => {
                        self.objects[target as usize].set(key, value);
                        Ok(Value::Object(target))
                    }
                    Value::Function(target, _) => {
                        self.functions[target as usize]
                            .properties
                            .insert(key, value);
                        Ok(arg(0).clone())
                    }
                    _ => Err(JsError::Runtime(
                        "Object.defineProperty requires an object".into(),
                    )),
                }
            }
            43 => {
                let Value::Object(handle) = arg(0) else {
                    return Err(JsError::Runtime(
                        "Object.getOwnPropertyNames requires an object".into(),
                    ));
                };
                let slot = &self.objects[handle as usize];
                let mut keys = Vec::new();
                if let Some(array) = &slot.array {
                    for index in 0..array.len() {
                        keys.push(Value::String(index.to_string()));
                    }
                }
                for (key, _) in &slot.properties {
                    keys.push(Value::String(key.clone()));
                }
                Ok(Value::Object(self.new_object(Some(keys))))
            }
            // Object.create (ECMA-262 §20.1.2.2): object with the given prototype.
            92 => {
                let prototype = match arg(0) {
                    Value::Object(handle) => Some(handle),
                    Value::Null => None,
                    _ => {
                        return Err(JsError::Runtime(
                            "Object.create: prototype must be an object or null".into(),
                        ));
                    }
                };
                let object = self.new_object(None);
                self.objects[object as usize].prototype = prototype;
                Ok(Value::Object(object))
            }
            // Object.setPrototypeOf (ECMA-262 §20.1.2.13).
            93 => {
                let Value::Object(target) = arg(0) else {
                    return Err(JsError::Runtime(
                        "Object.setPrototypeOf requires an object".into(),
                    ));
                };
                let prototype = match arg(1) {
                    Value::Object(handle) => Some(handle),
                    Value::Null => None,
                    _ => {
                        return Err(JsError::Runtime(
                            "Object.setPrototypeOf: prototype must be an object or null".into(),
                        ));
                    }
                };
                self.objects[target as usize].prototype = prototype;
                Ok(Value::Object(target))
            }
            // Object.getPrototypeOf (ECMA-262 §20.1.2.9).
            94 => Ok(match arg(0) {
                Value::Object(handle) => self.objects[handle as usize]
                    .prototype
                    .map_or(Value::Null, Value::Object),
                _ => Value::Null,
            }),
            // Object.getOwnPropertyDescriptor (ECMA-262 §20.1.2.6): minimal
            // value descriptor; accessors expose get/set when present.
            95 => {
                let Value::Object(handle) = arg(0) else {
                    return Err(JsError::Runtime(
                        "Object.getOwnPropertyDescriptor requires an object".into(),
                    ));
                };
                let key = arg(1).to_js_string();
                let (value, getter, setter) = {
                    let slot = &self.objects[handle as usize];
                    (
                        slot.get(&key),
                        slot.getters.get(&key).copied(),
                        slot.setters.get(&key).copied(),
                    )
                };
                if value.is_none() && getter.is_none() {
                    return Ok(Value::Undefined);
                }
                let descriptor = self.new_object(None);
                if let Some(value) = value {
                    let _ = self.set_property(descriptor, "value", value);
                    let _ = self.set_property(descriptor, "writable", Value::Bool(true));
                }
                if let Some(getter) = getter {
                    let _ = self.set_property(descriptor, "get", Value::Native(getter));
                }
                if let Some(setter) = setter {
                    let _ = self.set_property(descriptor, "set", Value::Native(setter));
                }
                let _ = self.set_property(descriptor, "enumerable", Value::Bool(true));
                let _ = self.set_property(descriptor, "configurable", Value::Bool(true));
                Ok(Value::Object(descriptor))
            }
            44 => Ok(Value::Bool(match arg(0) {
                Value::Object(handle) => self.objects[handle as usize].array.is_some(),
                _ => false,
            })),
            45 => Ok(Value::String(self.stringify(&arg(0)))),
            46 => {
                let json = crate::interpreter::builtins::parse_json(&arg(0).to_js_string())
                    .ok_or_else(|| JsError::Runtime("invalid JSON".into()))?;
                Ok(self.materialize(json))
            }
            50 => {
                let separator = if matches!(arg(0), Value::Undefined) {
                    ",".to_owned()
                } else {
                    arg(0).to_js_string()
                };
                match this {
                    Value::Object(handle) => {
                        let values = self.objects[handle as usize]
                            .array
                            .clone()
                            .unwrap_or_default();
                        let items = values
                            .iter()
                            .map(|value| match value {
                                Value::Undefined | Value::Null => String::new(),
                                other => other.to_js_string(),
                            })
                            .collect::<Vec<_>>()
                            .join(&separator);
                        Ok(Value::String(items))
                    }
                    _ => Err(JsError::Runtime("join requires an array".into())),
                }
            }
            51 => match this {
                Value::Object(handle) => {
                    let values = args.to_vec();
                    let slot = &mut self.objects[handle as usize];
                    let array = slot.array.get_or_insert_with(Vec::new);
                    array.extend(values);
                    Ok(Value::Number(array.len() as f64))
                }
                _ => Err(JsError::Runtime("push requires an array".into())),
            },
            52 => match this {
                Value::Object(handle) => {
                    let slot = &mut self.objects[handle as usize];
                    Ok(slot
                        .array
                        .get_or_insert_with(Vec::new)
                        .pop()
                        .unwrap_or(Value::Undefined))
                }
                _ => Err(JsError::Runtime("pop requires an array".into())),
            },
            53 => match this {
                Value::Object(handle) => {
                    let values = self.objects[handle as usize]
                        .array
                        .clone()
                        .unwrap_or_default();
                    let needle = arg(0);
                    Ok(Value::Number(
                        values
                            .iter()
                            .position(|value| value == &needle)
                            .map(|index| index as f64)
                            .unwrap_or(-1.0),
                    ))
                }
                _ => Err(JsError::Runtime("indexOf requires an array".into())),
            },
            54 | 55 => {
                let Value::Object(handle) = this else {
                    return Err(JsError::Runtime("iteration requires an array".into()));
                };
                let callback = arg(0);
                let array_value = Value::Object(handle);
                // ECMA-262 §23.1.3: the generic array methods use
                // `ToObject(this)` + `length` + indexed reads, so they work on
                // array-like platform objects (DOMTokenList, CSSStyleDeclaration)
                // as well as real arrays.
                let length = self
                    .member(Value::Object(handle), "length")
                    .ok()
                    .map(|value| value.to_number().max(0.0) as usize)
                    .unwrap_or(0);
                let values = (0..length)
                    .map(|index| {
                        self.member(Value::Object(handle), &index.to_string())
                            .unwrap_or(Value::Undefined)
                    })
                    .collect::<Vec<_>>();
                let mut mapped = Vec::with_capacity(values.len());
                for (index, value) in values.into_iter().enumerate() {
                    let result = self.call(
                        callback.clone(),
                        Value::Undefined,
                        &[value, Value::Number(index as f64), array_value.clone()],
                    )?;
                    if id == 55 {
                        mapped.push(result);
                    }
                }
                if id == 55 {
                    Ok(Value::Object(self.new_object(Some(mapped))))
                } else {
                    Ok(Value::Undefined)
                }
            }
            9 | 76..=79 => {
                let name = match id {
                    76 => "TypeError",
                    77 => "RangeError",
                    78 => "SyntaxError",
                    79 => "ReferenceError",
                    _ => "Error",
                };
                let handle = match this {
                    Value::Object(handle) => handle,
                    _ => self.new_object(None),
                };
                self.objects[handle as usize].set("name".into(), Value::String(name.into()));
                self.objects[handle as usize]
                    .set("message".into(), Value::String(arg(0).to_js_string()));
                Ok(Value::Undefined)
            }
            56..=59 => {
                let Value::Object(handle) = this else {
                    return Err(JsError::Runtime("iteration requires an array".into()));
                };
                let array_value = Value::Object(handle);
                let callback = arg(0);
                let values = self.objects[handle as usize]
                    .array
                    .clone()
                    .unwrap_or_default();
                if id == 56 {
                    let mut kept = Vec::new();
                    for (index, value) in values.into_iter().enumerate() {
                        let result = self.call(
                            callback.clone(),
                            Value::Undefined,
                            &[
                                value.clone(),
                                Value::Number(index as f64),
                                array_value.clone(),
                            ],
                        )?;
                        if result.is_truthy() {
                            kept.push(value);
                        }
                    }
                    return Ok(Value::Object(self.new_object(Some(kept))));
                }
                if id == 57 || id == 58 {
                    let wanted = id == 57;
                    for (index, value) in values.into_iter().enumerate() {
                        let result = self.call(
                            callback.clone(),
                            Value::Undefined,
                            &[value, Value::Number(index as f64), array_value.clone()],
                        )?;
                        if result.is_truthy() == wanted {
                            return Ok(Value::Bool(wanted));
                        }
                    }
                    return Ok(Value::Bool(!wanted));
                }
                let mut accumulator = if matches!(arg(1), Value::Undefined) {
                    values.first().cloned().unwrap_or(Value::Undefined)
                } else {
                    arg(1)
                };
                for (index, value) in values.into_iter().enumerate() {
                    if matches!(arg(1), Value::Undefined) && index == 0 {
                        continue;
                    }
                    accumulator = self.call(
                        callback.clone(),
                        Value::Undefined,
                        &[
                            accumulator,
                            value,
                            Value::Number(index as f64),
                            array_value.clone(),
                        ],
                    )?;
                }
                Ok(accumulator)
            }
            96..=98 => {
                let target = this;
                if id == 98 {
                    let bound_this = arg(0);
                    let bound_args = self.iterable_values(&arg(1));
                    return Ok(Value::Bound(
                        Box::new(target),
                        Box::new(bound_this),
                        bound_args,
                    ));
                }
                let this_arg = arg(0);
                let call_args = if id == 96 {
                    args[1..].to_vec()
                } else {
                    self.iterable_values(&arg(1))
                };
                self.call(target, this_arg, &call_args)
            }
            230..=238 => {
                let Value::Object(handle) = this else {
                    return Err(JsError::Runtime("array method requires an array".into()));
                };
                let values = self.objects[handle as usize]
                    .array
                    .clone()
                    .unwrap_or_default();
                let length = values.len();
                match id {
                    // ECMA-262 §23.1.3.25 slice.
                    230 => {
                        let clamp = |value: f64, default: f64| -> usize {
                            let raw = if value.is_nan() { default } else { value };
                            if raw < 0.0 {
                                (length as f64 + raw).max(0.0) as usize
                            } else {
                                raw.min(length as f64) as usize
                            }
                        };
                        let start = clamp(arg(0).to_number(), 0.0);
                        let end = if matches!(arg(1), Value::Undefined) {
                            length
                        } else {
                            clamp(arg(1).to_number(), length as f64)
                        };
                        let sliced = if start < end {
                            values[start..end].to_vec()
                        } else {
                            Vec::new()
                        };
                        Ok(Value::Object(self.new_object(Some(sliced))))
                    }
                    // ECMA-262 §23.1.3.13 includes.
                    231 => {
                        let needle = arg(0);
                        let from = arg(1).to_number().max(0.0) as usize;
                        let found = values
                            .iter()
                            .skip(from)
                            .any(|value| same_value_zero(value, &needle));
                        Ok(Value::Bool(found))
                    }
                    // ECMA-262 §23.1.3.10 find / §23.1.3.11 findIndex.
                    232 | 233 => {
                        let predicate = arg(0);
                        let array_value = Value::Object(handle);
                        for (index, value) in values.iter().enumerate() {
                            let keep = self.call(
                                predicate.clone(),
                                Value::Undefined,
                                &[
                                    value.clone(),
                                    Value::Number(index as f64),
                                    array_value.clone(),
                                ],
                            )?;
                            if keep.is_truthy() {
                                return Ok(if id == 232 {
                                    value.clone()
                                } else {
                                    Value::Number(index as f64)
                                });
                            }
                        }
                        Ok(if id == 232 {
                            Value::Undefined
                        } else {
                            Value::Number(-1.0)
                        })
                    }
                    // ECMA-262 §23.1.3.27 sort.
                    234 => {
                        let comparator = arg(0);
                        let mut sorted = values.clone();
                        if matches!(comparator, Value::Undefined) {
                            sorted.sort_by_key(|value| value.to_js_string());
                        } else {
                            for i in 1..sorted.len() {
                                let mut j = i;
                                while j > 0 {
                                    let order = self
                                        .call(
                                            comparator.clone(),
                                            Value::Undefined,
                                            &[sorted[j - 1].clone(), sorted[j].clone()],
                                        )?
                                        .to_number();
                                    if order > 0.0 {
                                        sorted.swap(j - 1, j);
                                        j -= 1;
                                    } else {
                                        break;
                                    }
                                }
                            }
                        }
                        self.objects[handle as usize].array = Some(sorted);
                        Ok(Value::Object(handle))
                    }
                    // ECMA-262 §23.1.3.6 concat.
                    235 => {
                        let mut combined = values.clone();
                        for value in args {
                            match value {
                                Value::Object(other) => {
                                    if let Some(inner) = self.objects[*other as usize].array.clone()
                                    {
                                        combined.extend(inner);
                                    } else {
                                        combined.push(value.clone());
                                    }
                                }
                                _ => combined.push(value.clone()),
                            }
                        }
                        Ok(Value::Object(self.new_object(Some(combined))))
                    }
                    // ECMA-262 §23.1.3.26 reverse.
                    236 => {
                        let mut reversed = values.clone();
                        reversed.reverse();
                        self.objects[handle as usize].array = Some(reversed);
                        Ok(Value::Object(handle))
                    }
                    // ECMA-262 §23.1.3.29 shift / §23.1.3.34 unshift.
                    237 => {
                        let array = self.objects[handle as usize]
                            .array
                            .get_or_insert_with(Vec::new);
                        Ok(if array.is_empty() {
                            Value::Undefined
                        } else {
                            array.remove(0)
                        })
                    }
                    _ => {
                        let array = self.objects[handle as usize]
                            .array
                            .get_or_insert_with(Vec::new);
                        for (offset, value) in args.iter().enumerate() {
                            array.insert(offset, value.clone());
                        }
                        Ok(Value::Number(array.len() as f64))
                    }
                }
            }
            240 => {
                // ECMA-262 §20.1.2.2: each argument is one UTF-16 code unit.
                let text = args
                    .iter()
                    .map(|value| char::from_u32((value.to_number() as u32) & 0xFFFF))
                    .map(|code| code.unwrap_or('\u{FFFD}'))
                    .collect();
                Ok(Value::String(text))
            }
            60..=72 | 220 | 91 => {
                let text = this.to_js_string();
                let chars = text.chars().collect::<Vec<_>>();
                let string = |value: String| Value::String(value);
                Ok(match id {
                    60 => string(
                        chars
                            .get(arg(0).to_number() as usize)
                            .map(char::to_string)
                            .unwrap_or_default(),
                    ),
                    61 => Value::Number(
                        chars
                            .get(arg(0).to_number() as usize)
                            .map(|c| *c as u32 as f64)
                            .unwrap_or(f64::NAN),
                    ),
                    62 => Value::Number(
                        text.find(&arg(0).to_js_string())
                            .map(|index| index as f64)
                            .unwrap_or(-1.0),
                    ),
                    63 => {
                        let start = arg(0).to_number().max(0.0) as usize;
                        let end = if matches!(arg(1), Value::Undefined) {
                            chars.len()
                        } else {
                            (arg(1).to_number() as usize).min(chars.len())
                        };
                        string(
                            chars
                                .get(start..end.min(chars.len()))
                                .unwrap_or_default()
                                .iter()
                                .collect(),
                        )
                    }
                    64 => {
                        let separator = arg(0).to_js_string();
                        let parts = if separator.is_empty() {
                            chars.iter().map(char::to_string).collect::<Vec<_>>()
                        } else {
                            text.split(&separator)
                                .map(str::to_owned)
                                .collect::<Vec<_>>()
                        };
                        Value::Object(
                            self.new_object(Some(parts.into_iter().map(Value::String).collect())),
                        )
                    }
                    65 => {
                        let start = arg(0).to_number().max(0.0) as usize;
                        let end = if matches!(arg(1), Value::Undefined) {
                            chars.len()
                        } else {
                            (arg(1).to_number() as usize).min(chars.len())
                        };
                        string(
                            chars
                                .get(start..end.min(chars.len()))
                                .unwrap_or_default()
                                .iter()
                                .collect(),
                        )
                    }
                    66 => string(text.to_lowercase()),
                    67 => string(text.to_uppercase()),
                    68 => string(text.trim().to_owned()),
                    69 => Value::Bool(text.starts_with(&arg(0).to_js_string())),
                    70 => Value::Bool(text.ends_with(&arg(0).to_js_string())),
                    71 => Value::Bool(text.contains(&arg(0).to_js_string())),
                    91 => {
                        let count = arg(0).to_number().max(0.0) as usize;
                        string(text.repeat(count))
                    }
                    220 => {
                        // Annex B.2.2.1: negative start counts from the end,
                        // length is clamped to the remaining characters.
                        let length = chars.len() as f64;
                        let raw = arg(0).to_number();
                        let start = if raw.is_nan() {
                            0.0
                        } else if raw < 0.0 {
                            (length + raw).max(0.0)
                        } else {
                            raw.min(length)
                        };
                        let end = if matches!(arg(1), Value::Undefined) {
                            chars.len()
                        } else {
                            (start + arg(1).to_number().max(0.0)).min(length) as usize
                        };
                        string(
                            chars
                                .get(start as usize..end.min(chars.len()))
                                .unwrap_or_default()
                                .iter()
                                .collect(),
                        )
                    }
                    _ => {
                        let replacement = arg(1).to_js_string();
                        match arg(0) {
                            Value::Regex(source, flags) => string(crate::value::regex_replace(
                                &source,
                                &flags,
                                &text,
                                &replacement,
                            )),
                            pattern => {
                                string(text.replacen(&pattern.to_js_string(), &replacement, 1))
                            }
                        }
                    }
                })
            }
            // String.prototype.match/search (ECMA-262 §22.1.3.12, §22.1.3.23).
            // Capture groups are not tracked yet: match returns the whole
            // matched text as element 0.
            221 | 222 => {
                let text = this.to_js_string();
                let (pattern, flags) = match arg(0) {
                    Value::Regex(source, flags) => (source, flags),
                    other => (other.to_js_string(), String::new()),
                };
                let found = crate::value::regex_find(&pattern, &flags, &text);
                if id == 222 {
                    Ok(Value::Number(
                        found.map(|(start, _)| start as f64).unwrap_or(-1.0),
                    ))
                } else {
                    Ok(match found {
                        Some((start, end)) => {
                            let matched = text
                                .chars()
                                .skip(start)
                                .take(end - start)
                                .collect::<String>();
                            Value::Object(self.new_object(Some(vec![Value::String(matched)])))
                        }
                        None => Value::Null,
                    })
                }
            }
            73..=75 => {
                let bound_this = arg(0);
                if id == 73 {
                    return self.call(this, bound_this, &args[1..]);
                }
                if id == 74 {
                    let values = match args.get(1) {
                        Some(Value::Object(handle)) => self.objects[*handle as usize]
                            .array
                            .clone()
                            .unwrap_or_default(),
                        _ => Vec::new(),
                    };
                    return self.call(this, bound_this, &values);
                }
                Ok(Value::Bound(
                    Box::new(this),
                    Box::new(bound_this),
                    args[1..].to_vec(),
                ))
            }
            _ => Err(JsError::Internal(format!("unknown builtin {id}"))),
        }
    }

    pub(crate) fn stringify(&self, value: &Value) -> String {
        match value {
            Value::Undefined
            | Value::Function(_, _)
            | Value::Bound(_, _, _)
            | Value::Native(_)
            | Value::Promise(_)
            | Value::Symbol(_) => "null".into(),
            Value::Null => "null".into(),
            Value::Bool(value) => value.to_string(),
            Value::Number(value) => format_number(*value),
            Value::String(value) => quote_json(value),
            Value::Regex(source, flags) => quote_json(&format!("/{source}/{flags}")),
            Value::Object(handle) => {
                let slot = &self.objects[*handle as usize];
                if let Some(array) = &slot.array {
                    let items = array
                        .iter()
                        .map(|value| self.stringify(value))
                        .collect::<Vec<_>>()
                        .join(",");
                    return format!("[{items}]");
                }
                let items = slot
                    .properties
                    .iter()
                    .filter(|(_, value)| {
                        !matches!(
                            value,
                            Value::Undefined | Value::Function(_, _) | Value::Native(_)
                        )
                    })
                    .map(|(key, value)| format!("{}:{}", quote_json(key), self.stringify(value)))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("{{{items}}}")
            }
        }
    }

    fn materialize(&mut self, json: Json) -> Value {
        match json {
            Json::Null => Value::Null,
            Json::Bool(value) => Value::Bool(value),
            Json::Number(value) => Value::Number(value),
            Json::String(value) => Value::String(value),
            Json::Array(items) => {
                let values = items
                    .into_iter()
                    .map(|item| self.materialize(item))
                    .collect::<Vec<_>>();
                Value::Object(self.new_object(Some(values)))
            }
            Json::Object(properties) => {
                let object = self.new_object(None);
                for (key, value) in properties {
                    let value = self.materialize(value);
                    self.objects[object as usize].set(key, value);
                }
                Value::Object(object)
            }
        }
    }
}

/// ECMA-262 §7.2.10 SameValueZero.
fn same_value_zero(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => (a.is_nan() && b.is_nan()) || a == b,
        _ => left == right,
    }
}
