//! ES built-in methods shared by Megi's own preludes (ECMA-262 §20–§23).
//!
//! These are the "basics" a WebIDL prelude or a page script reaches for
//! before any platform API: own-property checks, object tags, number
//! formatting, string padding, array mutators and `Math` helpers. The
//! interpreter stores arrays as `Vec<Value>` and strings as UTF-8 `String`, so
//! the string algorithms below operate on Unicode scalar values; where the
//! spec counts UTF-16 code units this is a documented subset.

use super::*;

impl Interpreter {
    pub(super) fn prototype_builtin(
        &mut self,
        id: u32,
        this: Value,
        args: &[Value],
    ) -> Result<Value, JsError> {
        let arg = |index: usize| args.get(index).cloned().unwrap_or(Value::Undefined);
        match id {
            // ECMA-262 §20.1.3.2 / §20.1.2.13: HasOwnProperty(O, P).
            47 => Ok(Value::Bool(
                self.has_own_property(&this, &arg(0).to_js_string()),
            )),
            49 => Ok(Value::Bool(
                self.has_own_property(&arg(0), &arg(1).to_js_string()),
            )),
            // ECMA-262 §20.1.3.6: Object.prototype.toString.
            48 => Ok(Value::String(object_tag(&this, &self.objects))),
            // ECMA-262 §21.1.3.6: Number.prototype.toString(radix).
            24 => {
                let radix = match arg(0) {
                    Value::Undefined => 10,
                    value => value.to_number() as u32,
                };
                if !(2..=36).contains(&radix) {
                    let error = self.range_error("toString() radix must be between 2 and 36");
                    return Err(JsError::Thrown(error));
                }
                Ok(Value::String(number_to_radix(this.to_number(), radix)))
            }
            // ECMA-262 §21.1.3.3: Number.prototype.toFixed(fractionDigits).
            25 => {
                let digits = to_integer(arg(0).to_number());
                if !(0.0..=100.0).contains(&digits) {
                    let error =
                        self.range_error("toFixed() digits argument must be between 0 and 100");
                    return Err(JsError::Thrown(error));
                }
                // Range-checked above, so the cast is exact.
                Ok(Value::String(number_to_fixed(
                    this.to_number(),
                    digits as i32,
                )))
            }
            // ECMA-262 §20.4.3.2: Boolean.prototype.toString.
            26 => Ok(Value::String(this.to_js_string())),
            // ECMA-262 §22.1.2.1: String.fromCharCode(...codeUnits).
            28 => Ok(Value::String(
                args.iter()
                    .map(|value| {
                        let unit = to_uint16(value.to_number());
                        char::from_u32(u32::from(unit)).unwrap_or('\u{FFFD}')
                    })
                    .collect(),
            )),
            // ECMA-262 §21.1.2.4 / §21.1.2.2: Number.isNaN / Number.isFinite.
            29 => Ok(Value::Bool(
                matches!(arg(0), Value::Number(number) if number.is_nan()),
            )),
            31 => Ok(Value::Bool(
                matches!(arg(0), Value::Number(number) if number.is_finite()),
            )),
            // ECMA-262 §20.1.2.5: Object.freeze. The subset has no writable or
            // configurable attributes yet, so freezing is the identity.
            32 => Ok(arg(0)),
            // ECMA-262 §21.3.2: Math.abs / trunc / pow / sqrt.
            15 => Ok(Value::Number(arg(0).to_number().abs())),
            16 => Ok(Value::Number(arg(0).to_number().trunc())),
            17 => Ok(Value::Number(arg(0).to_number().powf(arg(1).to_number()))),
            18 => Ok(Value::Number(arg(0).to_number().sqrt())),
            // ECMA-262 §23.1.2.1: Array.from(items, mapFn).
            19 => {
                let items = self.iterable_values(&arg(0));
                let values = match arg(1) {
                    Value::Undefined => items,
                    callback => {
                        let mut mapped = Vec::with_capacity(items.len());
                        for (index, item) in items.into_iter().enumerate() {
                            mapped.push(self.call(
                                callback.clone(),
                                Value::Undefined,
                                &[item, Value::Number(index as f64)],
                            )?);
                        }
                        mapped
                    }
                };
                Ok(Value::Object(self.new_object(Some(values))))
            }
            // ECMA-262 §20.1.2.7: Object.fromEntries(iterable).
            27 => {
                let entries = self.iterable_values(&arg(0));
                let object = self.new_object(None);
                for entry in entries {
                    let pair = self.iterable_values(&entry);
                    let key = pair.first().cloned().unwrap_or(Value::Undefined);
                    let value = pair.get(1).cloned().unwrap_or(Value::Undefined);
                    self.objects[object as usize].set(key.to_js_string(), value);
                }
                Ok(Value::Object(object))
            }
            // ECMA-262 §23.1.3.4/28/29/32: concat, splice, shift, unshift.
            33..=36 => self.array_builtin(id, this, args),
            // ECMA-262 §22.1.3.17: String.prototype.padStart.
            37 => {
                let text = this.to_js_string();
                let max_length = to_integer(arg(0).to_number()).max(0.0);
                let chars: Vec<char> = text.chars().collect();
                let target = max_length as usize;
                if target <= chars.len() {
                    return Ok(Value::String(text));
                }
                let fill = match arg(1) {
                    Value::Undefined => " ".to_owned(),
                    value => value.to_js_string(),
                };
                if fill.is_empty() {
                    return Ok(Value::String(text));
                }
                let mut padding = String::new();
                while padding.chars().count() < target - chars.len() {
                    padding.push_str(&fill);
                }
                let keep = target - chars.len();
                let mut padded: String = padding.chars().take(keep).collect();
                padded.push_str(&text);
                Ok(Value::String(padded))
            }
            // Annex B §B.2.2.1: String.prototype.substr(start, length).
            38 => {
                let chars: Vec<char> = this.to_js_string().chars().collect();
                let size = chars.len() as f64;
                let start = to_integer(arg(0).to_number());
                let start = if start < 0.0 {
                    (size + start).max(0.0) as usize
                } else {
                    start.min(size) as usize
                };
                let length = match arg(1) {
                    Value::Undefined => size - start as f64,
                    value => to_integer(value.to_number()).clamp(0.0, size - start as f64),
                };
                let end = start + length as usize;
                Ok(Value::String(
                    chars[start..end.min(chars.len())].iter().collect(),
                ))
            }
            // ECMA-262 §22.1.3.4: String.prototype.codePointAt.
            39 => {
                let chars: Vec<char> = this.to_js_string().chars().collect();
                let index = to_integer(arg(0).to_number());
                let code = if index < 0.0 {
                    None
                } else {
                    chars.get(index as usize).map(|c| *c as u32)
                };
                Ok(Value::Number(code.map_or(f64::NAN, f64::from)))
            }
            _ => Err(JsError::Internal(format!("unknown prototype builtin {id}"))),
        }
    }

    /// ECMA-262 §7.3.13: HasOwnProperty(O, P) for the object shapes the subset
    /// owns (objects with an array payload, functions and string wrappers).
    fn has_own_property(&self, object: &Value, key: &str) -> bool {
        match object {
            Value::Object(handle) => {
                let Some(slot) = self.objects.get(*handle as usize) else {
                    return false;
                };
                if let Some(array) = &slot.array {
                    if key == "length" {
                        return true;
                    }
                    if let Ok(index) = key.parse::<usize>() {
                        return index < array.len();
                    }
                }
                slot.properties.iter().any(|(name, _)| name == key)
                    || slot.getters.contains_key(key)
                    || slot.setters.contains_key(key)
            }
            // ECMA-262 §10.4.3: a string object has indexed own properties
            // plus `length`.
            Value::String(text) => {
                key == "length"
                    || key
                        .parse::<usize>()
                        .is_ok_and(|index| index < text.chars().count())
            }
            Value::Function(handle, _) => self
                .functions
                .get(*handle as usize)
                .is_some_and(|slot| slot.properties.contains_key(key)),
            _ => false,
        }
    }

    /// ECMA-262 §23.1.3.4/28/29/32 over the owned array representation.
    fn array_builtin(&mut self, id: u32, this: Value, args: &[Value]) -> Result<Value, JsError> {
        let Value::Object(handle) = this else {
            return Err(JsError::Thrown(
                self.type_error("array method called on non-object"),
            ));
        };
        // `concat` reads the receiver without mutating it.
        if id == 34 {
            let mut values = match &self.objects[handle as usize].array {
                Some(array) => array.clone(),
                None => vec![Value::Object(handle)],
            };
            for argument in args {
                match argument {
                    Value::Object(other) => match &self.objects[*other as usize].array {
                        Some(array) => values.extend(array.clone()),
                        None => values.push(argument.clone()),
                    },
                    other => values.push(other.clone()),
                }
            }
            return Ok(Value::Object(self.new_object(Some(values))));
        }
        let arg = |index: usize| args.get(index).cloned().unwrap_or(Value::Undefined);
        let array = self.objects[handle as usize]
            .array
            .get_or_insert_with(Vec::new);
        match id {
            33 => {
                let len = array.len() as f64;
                let start = to_integer(arg(0).to_number());
                let start = if start < 0.0 {
                    (len + start).max(0.0) as usize
                } else {
                    start.min(len) as usize
                };
                let delete_count = if args.len() < 2 {
                    array.len() - start
                } else {
                    to_integer(arg(1).to_number()).clamp(0.0, (array.len() - start) as f64) as usize
                };
                let items: Vec<Value> = args.iter().skip(2).cloned().collect();
                let removed: Vec<Value> =
                    array.splice(start..start + delete_count, items).collect();
                Ok(Value::Object(self.new_object(Some(removed))))
            }
            35 => Ok(if array.is_empty() {
                Value::Undefined
            } else {
                array.remove(0)
            }),
            36 => {
                let items: Vec<Value> = args.to_vec();
                array.splice(0..0, items);
                Ok(Value::Number(array.len() as f64))
            }
            _ => Err(JsError::Internal(format!("unknown array builtin {id}"))),
        }
    }

    /// Creates a thrown native `RangeError` value (ECMA-262 §20.5.1.1).
    fn range_error(&mut self, message: &str) -> Value {
        let handle = self.new_object(None);
        self.objects[handle as usize].set("name".into(), Value::String("RangeError".into()));
        self.objects[handle as usize].set("message".into(), Value::String(message.into()));
        Value::Object(handle)
    }
}

/// ECMA-262 §20.1.3.6 steps 4–16: the `[object Tag]` builtin tag.
fn object_tag(value: &Value, objects: &[ObjectSlot]) -> String {
    let tag = match value {
        Value::Undefined => "Undefined",
        Value::Null => "Null",
        Value::Bool(_) => "Boolean",
        Value::Number(_) => "Number",
        Value::String(_) => "String",
        Value::Function(_, _) | Value::Bound(_, _, _) | Value::Native(_) => "Function",
        Value::Promise(_) => "Promise",
        Value::Regex(_, _) => "RegExp",
        Value::Symbol(_) => "Symbol",
        Value::Object(handle) => match objects.get(*handle as usize) {
            Some(slot) if slot.array.is_some() => "Array",
            // The subset models `new Error(...)` as an object carrying
            // `name`/`message` instead of an [[ErrorData]] internal slot.
            Some(slot) if matches!(slot.get("name"), Some(Value::String(name)) if name.ends_with("Error")) => {
                "Error"
            }
            _ => "Object",
        },
    };
    format!("[object {tag}]")
}

/// ECMA-262 §6.1.6.1.20: Number::toString with an explicit radix.
fn number_to_radix(value: f64, radix: u32) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-Infinity" } else { "Infinity" }.into();
    }
    if radix == 10 {
        return crate::value::format_number(value);
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let value = value.abs();
    let mut integer = value.trunc();
    let mut digits = Vec::new();
    if integer == 0.0 {
        digits.push('0');
    }
    while integer >= 1.0 {
        let remainder = (integer % f64::from(radix)) as u32;
        digits.push(char::from_digit(remainder, radix).unwrap_or('0'));
        integer = (integer / f64::from(radix)).trunc();
    }
    let mut out = String::from(sign);
    out.extend(digits.iter().rev());
    let mut fraction = value.fract();
    if fraction > 0.0 {
        out.push('.');
        // ECMA-262 leaves the fraction precision implementation-defined.
        for _ in 0..20 {
            fraction *= f64::from(radix);
            let digit = fraction.trunc();
            out.push(char::from_digit(digit as u32, radix).unwrap_or('0'));
            fraction -= digit;
            if fraction <= 0.0 {
                break;
            }
        }
    }
    out
}

/// ECMA-262 §21.1.3.3: Number.prototype.toFixed as an exact decimal string.
fn number_to_fixed(value: f64, digits: i32) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.abs() >= 1e21 {
        return crate::value::format_number(value);
    }
    let digits = digits as usize;
    let scale = 10f64.powi(digits as i32);
    let scaled = (value * scale).round();
    let negative = value < 0.0;
    let text = format!("{:.0}", scaled.abs());
    let sign = if negative { "-" } else { "" };
    if digits == 0 {
        return format!("{sign}{text}");
    }
    if text.len() <= digits {
        return format!("{sign}0.{}{text}", "0".repeat(digits - text.len()));
    }
    let split = text.len() - digits;
    format!("{sign}{}.{}", &text[..split], &text[split..])
}

/// ECMA-262 §7.1.5: ToIntegerOrInfinity.
fn to_integer(value: f64) -> f64 {
    if value.is_nan() {
        0.0
    } else if value.is_infinite() {
        value
    } else {
        value.trunc()
    }
}

/// ECMA-262 §7.1.11: ToUint16 (modulo 2^16, NaN and ±∞ map to +0).
fn to_uint16(value: f64) -> u16 {
    if !value.is_finite() {
        return 0;
    }
    let modulo = value.trunc() % 65536.0;
    if modulo < 0.0 {
        (modulo + 65536.0) as u16
    } else {
        modulo as u16
    }
}
