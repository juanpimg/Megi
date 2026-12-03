//! Built-in native globals and arithmetic/comparison helpers for [`Vm`].

use super::exec::Vm;
use super::exec_array::array_builtin;
use super::exec_json::json_builtin;
use super::exec_string::string_builtin;
use super::value::Value;

/// ECMAScript `parseInt` on a decoded string: radix 2..=36, optional sign and
/// `0x` prefix, digits consumed until the first invalid character (ES §18.2.5).
fn global_parse_int(text: &str, radix: i32) -> f64 {
    let mut rest = text.trim_start();
    let negative = rest.starts_with('-');
    if negative || rest.starts_with('+') {
        rest = &rest[1..];
    }
    // ES §18.2.5: an absent/0 radix becomes 16 for a `0x` prefix, else 10.
    let radix = if radix == 0 {
        if rest.starts_with("0x") || rest.starts_with("0X") {
            16
        } else {
            10
        }
    } else {
        radix
    };
    if !(2..=36).contains(&radix) {
        return f64::NAN;
    }
    let base = radix as u32;
    if base == 16 && (rest.starts_with("0x") || rest.starts_with("0X")) {
        rest = &rest[2..];
    }
    let mut value = 0.0;
    let mut digits = 0;
    for ch in rest.chars() {
        match ch.to_digit(base) {
            Some(digit) => {
                value = value * f64::from(base) + f64::from(digit);
                digits += 1;
            }
            None => break,
        }
    }
    if digits == 0 {
        f64::NAN
    } else if negative {
        -value
    } else {
        value
    }
}

/// ECMAScript `parseFloat`: longest numeric prefix, including a decimal point,
/// exponent and `Infinity`; no digits means NaN (ES §18.2.4).
fn global_parse_float(text: &str) -> f64 {
    let rest = text.trim_start();
    if let Some(tail) = rest.strip_prefix('-') {
        -global_parse_float_positive(tail)
    } else if let Some(tail) = rest.strip_prefix('+') {
        global_parse_float_positive(tail)
    } else {
        global_parse_float_positive(rest)
    }
}

fn global_parse_float_positive(text: &str) -> f64 {
    if text.starts_with("Infinity") {
        return f64::INFINITY;
    }
    let bytes = text.as_bytes();
    let mut end = 0;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end < bytes.len() && bytes[end] == b'.' {
        end += 1;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
    }
    if end > 0 && end < bytes.len() && matches!(bytes[end], b'e' | b'E') {
        let mark = end;
        end += 1;
        if end < bytes.len() && matches!(bytes[end], b'+' | b'-') {
            end += 1;
        }
        let exp_start = end;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end == exp_start {
            end = mark;
        }
    }
    if end == 0 {
        return f64::NAN;
    }
    match text[..end].parse::<f64>() {
        Ok(value) => value,
        Err(_) => f64::NAN,
    }
}

impl Vm {
    pub(super) fn install_builtins(&mut self) {
        let console = self.heap.alloc_object(None);
        let log_key = self.heap.intern("log");
        self.heap.set_prop(console, log_key, Value::NativeFunc(0));
        let console_key = self.heap.intern("console");
        self.heap
            .set_prop(self.global_obj, console_key, Value::Obj(console));

        let math = self.heap.alloc_object(None);
        for (name, id) in [
            ("floor", 1_u16),
            ("ceil", 2),
            ("abs", 3),
            ("max", 4),
            ("min", 5),
            ("sqrt", 6),
            ("round", 16),
            ("trunc", 17),
            ("sign", 18),
            ("pow", 19),
        ] {
            let k = self.heap.intern(name);
            self.heap.set_prop(math, k, Value::NativeFunc(id));
        }
        let math_key = self.heap.intern("Math");
        self.heap
            .set_prop(self.global_obj, math_key, Value::Obj(math));

        let array_obj = self.heap.alloc_object(None);
        let is_arr = self.heap.intern("isArray");
        self.heap.set_prop(array_obj, is_arr, Value::NativeFunc(7));
        let arr_key = self.heap.intern("Array");
        self.heap
            .set_prop(self.global_obj, arr_key, Value::Obj(array_obj));

        let obj_ctor = self.heap.alloc_object(None);
        let keys_fn = self.heap.intern("keys");
        self.heap.set_prop(obj_ctor, keys_fn, Value::NativeFunc(8));
        let obj_key = self.heap.intern("Object");
        self.heap
            .set_prop(self.global_obj, obj_key, Value::Obj(obj_ctor));

        let json = self.heap.alloc_object(None);
        for (name, id) in [("parse", 37_u16), ("stringify", 38)] {
            let k = self.heap.intern(name);
            self.heap.set_prop(json, k, Value::NativeFunc(id));
        }
        let json_key = self.heap.intern("JSON");
        self.heap
            .set_prop(self.global_obj, json_key, Value::Obj(json));

        let isnan_key = self.heap.intern("isNaN");
        self.heap
            .set_prop(self.global_obj, isnan_key, Value::NativeFunc(9));
        for (name, id) in [
            ("parseInt", 11_u16),
            ("parseFloat", 12),
            ("String", 13),
            ("Number", 14),
            ("Boolean", 15),
        ] {
            let key = self.heap.intern(name);
            self.heap
                .set_prop(self.global_obj, key, Value::NativeFunc(id));
        }
    }

    pub(super) fn call_native(
        &mut self,
        id: u16,
        this_val: Value,
        args_begin: usize,
        argc: usize,
    ) -> Value {
        let args = &self.regs[args_begin..args_begin + argc];
        match id {
            0 => {
                let parts: Vec<String> = args.iter().map(|v| v.format(&self.heap)).collect();
                self.console_log.push(parts.join(" "));
                Value::Undefined
            }
            1 => Value::from_f64(
                args.first()
                    .copied()
                    .unwrap_or(Value::Undefined)
                    .to_f64(&self.heap)
                    .floor(),
            ),
            2 => Value::from_f64(
                args.first()
                    .copied()
                    .unwrap_or(Value::Undefined)
                    .to_f64(&self.heap)
                    .ceil(),
            ),
            3 => Value::from_f64(
                args.first()
                    .copied()
                    .unwrap_or(Value::Undefined)
                    .to_f64(&self.heap)
                    .abs(),
            ),
            4 => Value::from_f64(
                args.iter()
                    .map(|v| v.to_f64(&self.heap))
                    .fold(f64::NEG_INFINITY, f64::max),
            ),
            5 => Value::from_f64(
                args.iter()
                    .map(|v| v.to_f64(&self.heap))
                    .fold(f64::INFINITY, f64::min),
            ),
            6 => Value::from_f64(
                args.first()
                    .copied()
                    .unwrap_or(Value::Undefined)
                    .to_f64(&self.heap)
                    .sqrt(),
            ),
            7 => Value::Bool(matches!(
                args.first().copied(),
                Some(Value::Obj(oid)) if self.heap.array_elements(oid).is_some()
            )),
            8 => {
                let arr = self.heap.alloc_array(Vec::new());
                Value::Obj(arr)
            }
            9 => Value::Bool(
                args.first()
                    .copied()
                    .unwrap_or(Value::Undefined)
                    .to_f64(&self.heap)
                    .is_nan(),
            ),
            10 => {
                let pushed: Vec<Value> = args.to_vec();
                if let Value::Obj(oid) = this_val
                    && let Some(obj) = self.heap.object_mut(oid)
                    && let Some(elems) = &mut obj.array_elements
                {
                    elems.extend(pushed);
                    return Value::Int(elems.len() as i32);
                }
                Value::Undefined
            }
            11 => {
                let text = args
                    .first()
                    .copied()
                    .unwrap_or(Value::Undefined)
                    .format(&self.heap);
                let radix = args
                    .get(1)
                    .copied()
                    .unwrap_or(Value::Undefined)
                    .to_i32(&self.heap);
                Value::from_f64(global_parse_int(&text, radix))
            }
            12 => {
                let text = args
                    .first()
                    .copied()
                    .unwrap_or(Value::Undefined)
                    .format(&self.heap);
                Value::from_f64(global_parse_float(&text))
            }
            13 => {
                let value = args.first().copied().unwrap_or(Value::Undefined);
                Value::Str(self.heap.intern(&value.format(&self.heap)))
            }
            14 => Value::from_f64(
                args.first()
                    .copied()
                    .unwrap_or(Value::Undefined)
                    .to_f64(&self.heap),
            ),
            15 => Value::Bool(
                args.first()
                    .copied()
                    .unwrap_or(Value::Undefined)
                    .to_bool(&self.heap),
            ),
            16 => Value::from_f64(args.first().copied().map_or(f64::NAN, |v| {
                let n = v.to_f64(&self.heap);
                if n.is_finite() { (n + 0.5).floor() } else { n }
            })),
            17 => Value::from_f64(
                args.first()
                    .copied()
                    .map_or(f64::NAN, |v| v.to_f64(&self.heap).trunc()),
            ),
            18 => Value::from_f64(args.first().copied().map_or(f64::NAN, |v| {
                let n = v.to_f64(&self.heap);
                if n == 0.0 || n.is_nan() {
                    n
                } else {
                    n.signum()
                }
            })),
            19 => {
                let base = args
                    .first()
                    .copied()
                    .map_or(f64::NAN, |v| v.to_f64(&self.heap));
                let exponent = args
                    .get(1)
                    .copied()
                    .map_or(f64::NAN, |v| v.to_f64(&self.heap));
                Value::from_f64(base.powf(exponent))
            }
            _ => {
                let value = string_builtin(id, this_val, args, &mut self.heap);
                if value != Value::Undefined {
                    return value;
                }
                let value = array_builtin(id, this_val, args, &mut self.heap);
                if value != Value::Undefined {
                    return value;
                }
                json_builtin(id, args, &mut self.heap)
            }
        }
    }

    pub(super) fn eval_add(&mut self, a: Value, b: Value) -> Value {
        if matches!(a, Value::Str(_)) || matches!(b, Value::Str(_)) {
            let mut s = a.format(&self.heap);
            s.push_str(&b.format(&self.heap));
            return Value::Str(self.heap.intern(&s));
        }
        if let (Value::Int(x), Value::Int(y)) = (a, b)
            && let Some(sum) = x.checked_add(y)
        {
            return Value::Int(sum);
        }
        Value::from_f64(a.to_f64(&self.heap) + b.to_f64(&self.heap))
    }

    pub(super) fn num_bin(
        &mut self,
        base: usize,
        dst: u16,
        lhs: u16,
        rhs: u16,
        f: fn(f64, f64) -> f64,
    ) {
        let a = self.regs[base + lhs as usize].to_f64(&self.heap);
        let b = self.regs[base + rhs as usize].to_f64(&self.heap);
        self.regs[base + dst as usize] = Value::from_f64(f(a, b));
    }

    pub(super) fn bit_bin(
        &mut self,
        base: usize,
        dst: u16,
        lhs: u16,
        rhs: u16,
        f: fn(i32, i32) -> i32,
    ) {
        let a = self.regs[base + lhs as usize].to_i32(&self.heap);
        let b = self.regs[base + rhs as usize].to_i32(&self.heap);
        self.regs[base + dst as usize] = Value::Int(f(a, b));
    }

    pub(super) fn cmp_bin(
        &mut self,
        base: usize,
        dst: u16,
        lhs: u16,
        rhs: u16,
        f: fn(f64, f64) -> bool,
    ) {
        let a = self.regs[base + lhs as usize];
        let b = self.regs[base + rhs as usize];
        let res = if let (Value::Str(sa), Value::Str(sb)) = (a, b) {
            let la = self.heap.get_str(sa);
            let lb = self.heap.get_str(sb);
            la < lb && f(0.0, 1.0)
                || la <= lb && f(0.0, 0.0) && !f(1.0, 0.0)
                || la > lb && f(1.0, 0.0)
                || la >= lb && f(0.0, 0.0) && !f(0.0, 1.0)
        } else {
            f(a.to_f64(&self.heap), b.to_f64(&self.heap))
        };
        self.regs[base + dst as usize] = Value::Bool(res);
    }

    pub(super) fn abstract_eq(&self, a: Value, b: Value) -> bool {
        if matches!(
            (a, b),
            (Value::Null, Value::Undefined) | (Value::Undefined, Value::Null)
        ) {
            return true;
        }
        if a.strict_eq(b) {
            return true;
        }
        match (a, b) {
            (Value::Str(_), Value::Int(_) | Value::Num(_))
            | (Value::Int(_) | Value::Num(_), Value::Str(_))
            | (Value::Bool(_), _)
            | (_, Value::Bool(_)) => a.to_f64(&self.heap) == b.to_f64(&self.heap),
            _ => false,
        }
    }
}
