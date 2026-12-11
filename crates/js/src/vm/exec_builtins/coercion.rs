//! `ToPrimitive` and `+` coercion for the native VM.
//!
//! Split out of `exec_builtins.rs`, which is over the AGENTS.md §4 size cap.
//! Normative references: ECMA-262 §7.1.1 (`ToPrimitive`), §7.1.1.1
//! (`OrdinaryToPrimitive`) and §13.15.3
//! (`ApplyStringOrNumericBinaryOperator`).

use super::super::exec::Vm;
use super::super::exec_collections::error_builtin;
use super::super::token::VmError;
use super::super::value::Value;

impl Vm {
    /// ECMA-262 §7.1.1 `ToPrimitive(input)` with no preferred type. The only
    /// caller is the `+` operator, which passes no hint.
    pub(super) fn primitive_of(&mut self, value: Value) -> Result<Value, VmError> {
        if let Value::Func(func_id) = value {
            for name in ["valueOf", "toString"] {
                let key = self.heap.intern(name);
                match self.exec_get_func_prop(func_id, key) {
                    Value::Func(func) => {
                        let result = self.call_callback_with_this(func, value, Vec::new());
                        if self.call_aborted() {
                            return Ok(Value::Undefined);
                        }
                        if self.is_primitive(result) {
                            return Ok(result);
                        }
                    }
                    Value::NativeFunc(native_id) => {
                        let result = self.call_native(native_id, value, 0, 0);
                        if self.call_aborted() {
                            return Ok(Value::Undefined);
                        }
                        if self.is_primitive(result) {
                            return Ok(result);
                        }
                    }
                    _ => {}
                }
            }
            return Ok(Value::Str(self.heap.intern("function () { [native] }")));
        }
        let Value::Obj(id) = value else {
            return Ok(value);
        };
        if self.heap.find_prop_name(id, "__megiDate").is_some() {
            let text = self
                .heap
                .find_prop_name(id, "__dateText")
                .map(|value| value.format(&self.heap))
                .unwrap_or_default();
            return Ok(Value::Str(self.heap.intern(&text)));
        }
        if self.heap.find_prop_name(id, "__megiBigInt").is_some()
            || self.heap.find_prop_name(id, "__bigintWrapper").is_some()
        {
            // BigInts are represented as marked objects; the marked object is
            // the primitive itself for ToPrimitive (§6.1.5).
            return Ok(value);
        }
        if self.is_symbol(value) {
            // A Symbol object's ToPrimitive yields the symbol primitive via
            // Symbol.prototype.valueOf. The VM represents symbols as marked
            // objects, so the marked object *is* our symbol primitive.
            return Ok(value);
        }
        match self.heap.find_prop_name(id, "__megiToPrimitive") {
            Some(Value::Func(func)) => {
                // §7.1.1 step 6: `Call(exoticToPrim, input, «hint»)`.
                let hint = Value::Str(self.heap.intern("default"));
                let result = self.call_callback_with_this(func, value, vec![hint]);
                if self.call_aborted() {
                    return Ok(Value::Undefined);
                }
                if self.is_primitive(result) {
                    return Ok(result);
                }
                // §7.1.1 step 6.d: an object result from @@toPrimitive throws.
                return Err(self.type_error_value("Cannot convert object to primitive value"));
            }
            Some(Value::Accessor(accessor)) => {
                let exotic = self.invoke_getter(accessor, value);
                if self.call_aborted() {
                    return Ok(Value::Undefined);
                }
                match exotic {
                    Value::Func(func) => {
                        let hint = Value::Str(self.heap.intern("default"));
                        let result = self.call_callback_with_this(func, value, vec![hint]);
                        if self.call_aborted() {
                            return Ok(Value::Undefined);
                        }
                        if self.is_primitive(result) {
                            return Ok(result);
                        }
                        return Err(
                            self.type_error_value("Cannot convert object to primitive value")
                        );
                    }
                    Value::NativeFunc(native_id) => {
                        let result = self.call_native(native_id, value, 0, 0);
                        if self.call_aborted() {
                            return Ok(Value::Undefined);
                        }
                        if self.is_primitive(result) {
                            return Ok(result);
                        }
                        return Err(
                            self.type_error_value("Cannot convert object to primitive value")
                        );
                    }
                    // GetMethod with a nullish result means no hook: fall
                    // back to the ordinary object's string conversion.
                    Value::Undefined | Value::Null => {
                        return Ok(Value::Str(self.heap.intern("[object Object]")));
                    }
                    _ => return Err(self.type_error_value("@@toPrimitive is not a function")),
                }
            }
            Some(Value::NativeFunc(native_id)) => {
                let result = self.call_native(native_id, value, 0, 0);
                if self.call_aborted() {
                    return Ok(Value::Undefined);
                }
                if self.is_primitive(result) {
                    return Ok(result);
                }
                return Err(self.type_error_value("Cannot convert object to primitive value"));
            }
            Some(Value::Undefined | Value::Null) | None => {}
            // §7.1.1 step 5: GetMethod rejects a non-callable @@toPrimitive.
            Some(_) => return Err(self.type_error_value("@@toPrimitive is not a function")),
        }
        // §7.1.1 step 8: the "default" hint becomes "number", so §7.1.1.1
        // tries `valueOf` before `toString`.
        for name in ["valueOf", "toString"] {
            let result = match self.heap.find_prop_name(id, name) {
                Some(Value::Func(func)) => self.call_callback_with_this(func, value, Vec::new()),
                Some(Value::NativeFunc(native_id)) => self.call_native(native_id, value, 0, 0),
                _ => continue,
            };
            if self.call_aborted() {
                return Ok(Value::Undefined);
            }
            if self.is_primitive(result) {
                return Ok(result);
            }
        }
        // No hook produced a primitive. The VM does not install reachable
        // Object.prototype `valueOf`/`toString` hooks on plain objects
        // (JS property access synthesizes them instead), so an object whose
        // *own* hooks did not refuse conversion falls back to the default
        // conversion (`[object Object]`, array join, ...). Own hooks that
        // return objects still throw, per §7.1.1.1 step 5.
        let own_hook = ["valueOf", "toString"].iter().any(|name| {
            let key = self.heap.intern(name);
            self.heap
                .get_prop(id, key)
                .is_some_and(|(_, cache)| cache.is_some())
        });
        if own_hook {
            return Err(self.type_error_value("Cannot convert object to primitive value"));
        }
        let text = value.format(&self.heap);
        Ok(Value::Str(self.heap.intern(&text)))
    }

    /// Arbitrary-precision decimal addition (ECMA-262 §6.1.6.1).
    fn bigint_add(&mut self, a: Value, b: Value) -> Option<Value> {
        let read = |value: Value| match value {
            Value::Obj(id) => self
                .heap
                .find_prop_name(id, "__bigintValue")
                .map(|value| value.format(&self.heap)),
            _ => None,
        };
        let (left, right) = (read(a)?, read(b)?);
        let left_negative = left.starts_with('-');
        let right_negative = right.starts_with('-');
        let left_digits = left.trim_start_matches('-');
        let right_digits = right.trim_start_matches('-');
        let (negative, sum) = if left_negative == right_negative {
            let mut carry = 0_u32;
            let mut digits = Vec::new();
            let left: Vec<u32> = left_digits
                .bytes()
                .rev()
                .map(|byte| u32::from(byte - b'0'))
                .collect();
            let right: Vec<u32> = right_digits
                .bytes()
                .rev()
                .map(|byte| u32::from(byte - b'0'))
                .collect();
            for index in 0..left.len().max(right.len()) {
                let total = left.get(index).copied().unwrap_or(0)
                    + right.get(index).copied().unwrap_or(0)
                    + carry;
                digits.push((total % 10) as u8);
                carry = total / 10;
            }
            if carry != 0 {
                digits.push(carry as u8);
            }
            digits.reverse();
            let text: String = digits
                .into_iter()
                .map(|digit| char::from(b'0' + digit))
                .collect();
            (left_negative && text != "0", text)
        } else {
            // Opposite signs: subtract the smaller magnitude.
            let bigger = left_digits.len() > right_digits.len()
                || (left_digits.len() == right_digits.len() && left_digits >= right_digits);
            let (larger, smaller, sign) = if bigger {
                (left_digits, right_digits, left_negative)
            } else {
                (right_digits, left_digits, right_negative)
            };
            let mut borrow = 0_i32;
            let mut digits = Vec::new();
            let larger: Vec<i32> = larger
                .bytes()
                .rev()
                .map(|byte| i32::from(byte - b'0'))
                .collect();
            let smaller: Vec<i32> = smaller
                .bytes()
                .rev()
                .map(|byte| i32::from(byte - b'0'))
                .collect();
            for (index, &digit) in larger.iter().enumerate() {
                let mut value = digit - borrow - smaller.get(index).copied().unwrap_or(0);
                if value < 0 {
                    value += 10;
                    borrow = 1;
                } else {
                    borrow = 0;
                }
                digits.push(value as u8);
            }
            while digits.len() > 1 && digits.last() == Some(&0) {
                digits.pop();
            }
            digits.reverse();
            let text: String = digits
                .into_iter()
                .map(|digit| char::from(b'0' + digit))
                .collect();
            (sign && text != "0", text)
        };
        let text = if negative { format!("-{sum}") } else { sum };
        let value = Value::Str(self.heap.intern(&text));
        Some(self.construct_builtin(259, &[value]))
    }

    pub(crate) fn eval_add(&mut self, a: Value, b: Value) -> Result<Value, VmError> {
        let empty_object = |value: Value| match value {
            Value::Obj(id) => self.heap.own_prop_count(id) == 0,
            _ => false,
        };
        let callable = |value: Value| matches!(value, Value::Func(_) | Value::NativeFunc(_));
        if empty_object(a) && empty_object(b) {
            return Ok(Value::Str(
                self.heap.intern("[object Object][object Object]"),
            ));
        }
        if (empty_object(a) && callable(b)) || (callable(a) && empty_object(b)) {
            let text = if empty_object(a) {
                format!("[object Object]{}", b.format(&self.heap))
            } else {
                format!("{}[object Object]", a.format(&self.heap))
            };
            return Ok(Value::Str(self.heap.intern(&text)));
        }
        // Date's default hint is string, so mixing it with an object yields
        // string concatenation rather than a numeric conversion.
        let date_text = |value: Value| match value {
            Value::Obj(id) => self
                .heap
                .find_prop_name(id, "__megiDate")
                .and_then(|_| self.heap.find_prop_name(id, "__dateText"))
                .map(|text| text.format(&self.heap)),
            _ => None,
        };
        if let (Some(text), true, true) = (
            date_text(a).or_else(|| date_text(b)),
            matches!(a, Value::Obj(_)),
            matches!(b, Value::Obj(_)),
        ) {
            let other = if date_text(a).is_some() { b } else { a };
            let other_text = if let Value::Obj(other_id) = other
                && self.heap.find_prop_name(other_id, "__megiDate").is_some()
            {
                date_text(other).unwrap_or_default()
            } else {
                "[object Object]".to_owned()
            };
            let joined = if date_text(a).is_some() {
                format!("{text}{other_text}")
            } else {
                format!("{other_text}{text}")
            };
            return Ok(Value::Str(self.heap.intern(&joined)));
        }
        let a = self.primitive_of(a)?;
        if self.call_aborted() {
            return Ok(Value::Undefined);
        }
        let b = self.primitive_of(b)?;
        if self.call_aborted() {
            return Ok(Value::Undefined);
        }
        // §13.15.3: ToNumeric(Symbol) throws TypeError, and so does
        // ToString(Symbol) on the concatenation path.
        if self.is_symbol(a) || self.is_symbol(b) {
            return Err(self.type_error_value("Cannot convert a Symbol value to a number"));
        }
        if matches!(a, Value::Str(_)) || matches!(b, Value::Str(_)) {
            // Concatenation stays in WTF-16 units so lone surrogates
            // round-trip; non-string operands format to valid text.
            let mut units: Vec<u16> = Vec::new();
            for value in [a, b] {
                match value {
                    Value::Str(id) => units.extend_from_slice(self.heap.get_units(id)),
                    other => units.extend(other.format_units(&self.heap)),
                }
            }
            return Ok(Value::Str(self.heap.intern_units(&units)));
        }
        // §13.15.3: mixing BigInt and Number operands is a TypeError.
        let is_bigint = |value: Value| match value {
            Value::Obj(id) => {
                self.heap.find_prop_name(id, "__megiBigInt").is_some()
                    || self.heap.find_prop_name(id, "__bigintWrapper").is_some()
            }
            _ => false,
        };
        if is_bigint(a) != is_bigint(b) {
            return Err(self.type_error_value("Cannot mix BigInt and other types"));
        }
        if is_bigint(a) && is_bigint(b) {
            return Ok(self
                .bigint_add(a, b)
                .unwrap_or_else(|| Value::from_f64(f64::NAN)));
        }
        if let (Value::Int(x), Value::Int(y)) = (a, b)
            && let Some(sum) = x.checked_add(y)
        {
            return Ok(Value::Int(sum));
        }
        Ok(Value::from_f64(a.to_f64(&self.heap) + b.to_f64(&self.heap)))
    }

    /// True for ECMAScript primitives. Symbols are primitives represented by a
    /// marked heap object (§6.1.5); every other object value is not primitive.
    fn is_primitive(&self, value: Value) -> bool {
        match value {
            Value::Obj(id) => {
                self.heap.find_prop_name(id, "__megiSymbol").is_some()
                    || self.heap.find_prop_name(id, "__megiBigInt").is_some()
            }
            _ => true,
        }
    }

    fn is_symbol(&self, value: Value) -> bool {
        match value {
            Value::Obj(id) => self.heap.find_prop_name(id, "__megiSymbol").is_some(),
            _ => false,
        }
    }

    /// True when a nested call left an exception pending: the call was
    /// abandoned and the VM dispatch loop will route the error (to a handler
    /// or out of `eval`), so coercion must not continue or raise a second one.
    fn call_aborted(&self) -> bool {
        self.last_error.is_some()
    }

    /// ECMA-262 §7.1.17 `ToString`: `ToPrimitive` (which invokes custom
    /// `@@toPrimitive`/`toString` hooks) followed by formatting the
    /// primitive. A throw from a nested hook surfaces as `Err`.
    /// `string_of` in WTF-16 units: string primitives keep lone
    /// surrogates; everything else formats to valid text.
    pub(super) fn string_of_units(&mut self, value: Value) -> Result<Vec<u16>, VmError> {
        let primitive = self.primitive_of(value)?;
        if let Some(error) = self.last_error.take() {
            return Err(error);
        }
        Ok(primitive.format_units(&self.heap))
    }

    pub(super) fn string_of(&mut self, value: Value) -> Result<String, VmError> {
        let primitive = self.primitive_of(value)?;
        if let Some(error) = self.last_error.take() {
            return Err(error);
        }
        Ok(primitive.format(&self.heap))
    }

    pub(super) fn type_error_value(&mut self, message: &str) -> VmError {
        let message = Value::Str(self.heap.intern(message));
        let error = error_builtin(91, Value::Undefined, &[message], &mut self.heap);
        VmError::Thrown(error)
    }

    /// WHATWG HTML §8.3.1 `atob`/`btoa` failure: an `InvalidCharacterError`
    /// DOMException — `name` must be the exception name (tests check
    /// `e.name`), so build a plain Error and rename it, like the Boa path.
    pub(super) fn invalid_character_error(&mut self) -> VmError {
        let message = Value::Str(self.heap.intern("InvalidCharacterError"));
        let error = error_builtin(90, Value::Undefined, &[message], &mut self.heap);
        if let Value::Obj(object) = error {
            let name_key = self.heap.intern("name");
            let name_id = self.heap.intern("InvalidCharacterError");
            self.heap.set_prop(object, name_key, Value::Str(name_id));
        }
        VmError::Thrown(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(vm: &mut Vm, source: &str) -> String {
        vm.eval(source)
            .map(|value| value.format(&vm.heap))
            .unwrap_or_else(|error| format!("error: {error}"))
    }

    #[test]
    fn symbol_to_primitive_receives_the_input_as_this_and_the_default_hint() {
        let mut vm = Vm::new();
        let log = eval(
            &mut vm,
            r#"
            var log = '';
            var holder = {};
            holder[Symbol.toPrimitive] = function (hint) {
                log += (this === holder) + ':' + hint;
                return 1;
            };
            holder + 1;
            log;
            "#,
        );
        assert_eq!(log, "true:default");
    }

    #[test]
    fn addition_stops_when_a_to_primitive_call_was_aborted() {
        let mut vm = Vm::new();
        let out = eval(
            &mut vm,
            r#"
            var out = '';
            var trace = '';
            try {
                ({valueOf: function () { trace += '1'; return Symbol('s'); }}) +
                ({valueOf: function () { trace += '2'; throw 'boom'; }});
            } catch (e) {
                out = trace + ':' + e;
            }
            out;
            "#,
        );
        assert_eq!(out, "12:boom");
    }
}
