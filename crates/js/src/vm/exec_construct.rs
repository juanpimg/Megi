//! Constructors (`new`) for user functions and built-in constructor objects.
//!
//! Split out of `exec_closure.rs`, which is at the AGENTS.md §4 file-size cap.

use super::exec::{CallFrame, Vm};
use super::heap::Heap;
use super::token::VmError;
use super::value::Value;

/// Boxes a primitive the way `new Number/String/Boolean` and
/// `Object(primitive)` do (§20.4.3): a wrapper holding `value`, with
/// `valueOf` (515) and `toString` (516) natives reading it back.
fn wrap_primitive(heap: &mut Heap, value: Value) -> Value {
    let wrapper = heap.alloc_object(None);
    let key = heap.intern("value");
    heap.set_prop(wrapper, key, value);
    let value_of_key = heap.intern("valueOf");
    heap.set_prop(wrapper, value_of_key, Value::NativeFunc(515));
    let to_string_key = heap.intern("toString");
    heap.set_prop(wrapper, to_string_key, Value::NativeFunc(516));
    for (name, mid) in [
        ("toFixed", 640_u16),
        ("toPrecision", 641),
        ("toExponential", 642),
    ] {
        let key = heap.intern(name);
        heap.set_prop(wrapper, key, Value::NativeFunc(mid));
    }
    Value::Obj(wrapper)
}

impl Vm {
    pub(super) fn exec_construct(
        &mut self,
        base: usize,
        dst: u16,
        callee_reg: u16,
        arg_start: u16,
        arg_count: u8,
    ) -> Result<(), VmError> {
        let callee = self.regs[base + callee_reg as usize];
        let args_begin = base + arg_start as usize;
        let argc = arg_count as usize;
        if let Some(marker) = self.marked_constructor(callee) {
            let args = self.regs[args_begin..args_begin + argc].to_vec();
            let result = self.construct_builtin(marker, &args);
            self.regs[base + dst as usize] = result;
            return Ok(());
        }
        match callee {
            Value::NativeFunc(id @ (210..=214 | 724..=727)) => {
                let args = self.regs[args_begin..args_begin + argc].to_vec();
                let res = super::exec_typed_array::typed_array_builtin(
                    id,
                    Value::Undefined,
                    &args,
                    &mut self.heap,
                );
                self.regs[base + dst as usize] = res;
                Ok(())
            }
            Value::NativeFunc(id @ (13 | 14 | 15 | 46)) => {
                // `new String/Number/Boolean(x)` returns a wrapper object.
                let primitive = self.call_native(id, Value::Undefined, args_begin, argc);
                let wrapper = self.heap.alloc_object(None);
                let key = self.heap.intern("value");
                self.heap.set_prop(wrapper, key, primitive);
                // ES2020 §20/§21: wrapper objects expose valueOf/toString.
                let value_of_key = self.heap.intern("valueOf");
                self.heap
                    .set_prop(wrapper, value_of_key, Value::NativeFunc(515));
                let to_string_key = self.heap.intern("toString");
                self.heap
                    .set_prop(wrapper, to_string_key, Value::NativeFunc(516));
                for (name, mid) in [
                    ("toFixed", 640_u16),
                    ("toPrecision", 641),
                    ("toExponential", 642),
                ] {
                    let key = self.heap.intern(name);
                    self.heap.set_prop(wrapper, key, Value::NativeFunc(mid));
                }
                self.regs[base + dst as usize] = Value::Obj(wrapper);
                Ok(())
            }
            Value::NativeFunc(id @ (90..=92)) => {
                // Error constructors already return a proper Error object.
                let res = self.call_native(id, Value::Undefined, args_begin, argc);
                self.regs[base + dst as usize] = res;
                Ok(())
            }
            Value::NativeFunc(id) => {
                let res = self.call_native(id, Value::Undefined, args_begin, argc);
                self.regs[base + dst as usize] = res;
                Ok(())
            }
            Value::Func(func_id) => {
                if self.bound_native_target(func_id).is_some() {
                    return Err(VmError::Type(
                        "bound function is not a constructor".to_owned(),
                    ));
                }
                if self.frames.len() >= self.budget.max_call_depth {
                    return Err(VmError::BudgetExceeded("call depth"));
                }
                self.ensure_heap_budget()?;
                let chunk_id = self.ensure_compiled(func_id)?;
                let proto = self.heap.ensure_function_prototype(func_id);
                let this_obj = self.heap.alloc_object(Some(proto));
                let (param_len, captured_env) = self
                    .heap
                    .function(func_id)
                    .map_or((0, None), |f| (f.params.len(), f.captured_env));
                let new_base = self.regs.len();
                let num_regs = self.heap.chunk(chunk_id).expect("chunk").num_regs as usize;
                self.regs
                    .resize(new_base + num_regs.max(param_len).max(1), Value::Undefined);
                let copy_count = argc.min(param_len);
                for i in 0..copy_count {
                    self.regs[new_base + i] = self.regs[args_begin + i];
                }
                self.frames.push(CallFrame {
                    chunk: chunk_id,
                    pc: 0,
                    base: new_base,
                    this_val: Value::Obj(this_obj),
                    ret_dst: dst,
                    try_depth: self.try_stack.len(),
                    env: captured_env,
                    func_id: Some(func_id),
                    construct_obj: Some(this_obj),
                    new_target: callee,
                    arguments: Some(
                        self.heap
                            .alloc_array(self.regs[args_begin..args_begin + argc].to_vec()),
                    ),
                });
                Ok(())
            }
            other => {
                // ECMA-262 §7.3.14: the failure is a TypeError *object*, so
                // `catch (e) { e.name }` and `e instanceof TypeError` work.
                let message = Value::Str(
                    self.heap
                        .intern(&format!("{} is not a constructor", other.typeof_str())),
                );
                let error = super::exec_collections::error_builtin(
                    91,
                    Value::Undefined,
                    &[message],
                    &mut self.heap,
                );
                Err(VmError::Thrown(error))
            }
        }
    }

    /// `Reflect.construct(target, argumentsList[, newTarget])` (ECMA-262 §26.1.2):
    /// runs `target` as a constructor whose `new.target` is `newTarget`, with the
    /// fresh object's prototype taken from `newTarget.prototype`.
    pub(super) fn exec_reflect_construct(
        &mut self,
        base: usize,
        dst: u16,
        arg_start: u16,
        arg_count: u8,
    ) -> Result<(), VmError> {
        let args_begin = base + arg_start as usize;
        let argc = arg_count as usize;
        let target = self
            .regs
            .get(args_begin)
            .copied()
            .unwrap_or(Value::Undefined);
        let args = match self.regs.get(args_begin + 1).copied() {
            Some(Value::Obj(list)) if argc > 1 => self
                .heap
                .array_elements(list)
                .map_or_else(Vec::new, <[Value]>::to_vec),
            _ => Vec::new(),
        };
        let new_target = if argc > 2 {
            self.regs[args_begin + 2]
        } else {
            target
        };
        let Value::Func(func_id) = target else {
            if let Some(marker) = self.marked_constructor(target) {
                let result = self.construct_builtin(marker, &args);
                self.regs[base + dst as usize] = result;
                return Ok(());
            }
            return Err(VmError::Type(
                "Reflect.construct target is not a constructor".to_owned(),
            ));
        };
        if self.bound_native_target(func_id).is_some() {
            return Err(VmError::Type(
                "Reflect.construct target is not a constructor".to_owned(),
            ));
        }
        // GetPrototypeFromConstructor (§10.1.13): read `newTarget.prototype`.
        let prototype = match new_target {
            Value::Func(id) => Some(self.heap.ensure_function_prototype(id)),
            Value::Obj(id) => {
                let key = self.heap.intern("prototype");
                match self.heap.get_prop(id, key).map(|(value, _)| value) {
                    Some(Value::Obj(proto)) => Some(proto),
                    _ => None,
                }
            }
            _ => {
                return Err(VmError::Type(
                    "Reflect.construct newTarget is not a constructor".to_owned(),
                ));
            }
        };
        self.ensure_heap_budget()?;
        let this_obj = self.heap.alloc_object(prototype);
        self.push_func_frame(base, dst, func_id, Value::Obj(this_obj), &args)?;
        if let Some(frame) = self.frames.last_mut() {
            // A bound target must not override the constructed `this`.
            frame.this_val = Value::Obj(this_obj);
            frame.construct_obj = Some(this_obj);
            frame.new_target = new_target;
        }
        Ok(())
    }

    /// ECMA-262 §19/§22: creates the object for `Object`, `Array` and
    /// `Function` constructor objects (marker ids 241..=243).
    pub(super) fn construct_builtin(&mut self, id: u16, args: &[Value]) -> Value {
        match id {
            550 => {
                let length = args
                    .first()
                    .copied()
                    .unwrap_or(Value::Undefined)
                    .to_f64(&self.heap)
                    .max(0.0) as usize;
                Value::Obj(
                    self.heap
                        .alloc_array(vec![Value::Int(0); length.min(1_000_000)]),
                )
            }
            241 => match args.first().copied() {
                // Object(primitive) boxes it (§20.4.3): a wrapper holding
                // `value` with inherited-style `valueOf`/`toString` (native
                // ids 515/516), mirroring `new Number/String/Boolean`.
                // Passing a marked symbol object through would keep
                // `typeof` as "symbol".
                Some(value @ (Value::Int(_) | Value::Num(_) | Value::Str(_) | Value::Bool(_))) => {
                    wrap_primitive(&mut self.heap, value)
                }
                Some(Value::Obj(existing)) => {
                    let symbol = self.heap.intern("__megiSymbol");
                    let bigint = self.heap.intern("__megiBigInt");
                    if self.heap.get_prop(existing, symbol).is_some() {
                        wrap_primitive(&mut self.heap, Value::Obj(existing))
                    } else if self.heap.get_prop(existing, bigint).is_some() {
                        // Object(bigint) keeps the numeric value but is an
                        // ordinary object for typeof (ECMA-262 §20.4.3/§21.2.3).
                        let wrapper = self.heap.alloc_object(None);
                        let wrapper_key = self.heap.intern("__bigintWrapper");
                        self.heap.set_prop(wrapper, wrapper_key, Value::Bool(true));
                        if let Some(value) = self.heap.find_prop_name(existing, "__bigintValue") {
                            let value_key = self.heap.intern("__bigintValue");
                            self.heap.set_prop(wrapper, value_key, value);
                        }
                        Value::Obj(wrapper)
                    } else {
                        Value::Obj(existing)
                    }
                }
                _ => Value::Obj(self.heap.alloc_object(None)),
            },
            242 => {
                // ECMA-262 §22.1.1: a single numeric argument is a length
                // (RangeError unless it is a uint32); anything else is the
                // element list. Allocation caps mirror the typed-array
                // path (id 550): absurd lengths truncate instead of OOM.
                if args.len() == 1
                    && let Some(&only) = args.first()
                    && matches!(only, Value::Int(_) | Value::Num(_))
                {
                    let length = match only {
                        Value::Int(n) => Some(i64::from(n)),
                        Value::Num(f) if f.is_finite() && f.fract() == 0.0 => Some(f as i64),
                        _ => None,
                    };
                    {
                        return match length {
                            Some(n) if (0..=1_000_000).contains(&n) => Value::Obj(
                                self.heap.alloc_array(vec![Value::Undefined; n as usize]),
                            ),
                            Some(n) if n > 0 => {
                                Value::Obj(self.heap.alloc_array(vec![Value::Undefined; 1_000_000]))
                            }
                            _ => {
                                let message = Value::Str(self.heap.intern("Invalid array length"));
                                let error = super::exec_collections::error_builtin(
                                    92,
                                    Value::Undefined,
                                    &[message],
                                    &mut self.heap,
                                );
                                self.last_error = Some(VmError::Thrown(error));
                                Value::Undefined
                            }
                        };
                    }
                }
                Value::Obj(self.heap.alloc_array(args.to_vec()))
            }
            243 => Value::NativeFunc(244), // an empty callable function
            245 => {
                let id = self.heap.alloc_object(None);
                let marker = self.heap.intern("__megiDate");
                self.heap.set_prop(id, marker, Value::Bool(true));
                let text_key = self.heap.intern("__dateText");
                let text = args
                    .first()
                    .map_or_else(|| "0".to_owned(), |value| value.format(&self.heap));
                let text_id = self.heap.intern(&text);
                self.heap.set_prop(id, text_key, Value::Str(text_id));
                // ECMA-262 §21.4.2: resolve the epoch-ms instant once, at
                // construction, and install the instance getters as own
                // properties (ids 563..=580 in exec_builtins).
                let now_ms = || {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0.0, |d| d.as_millis() as f64)
                };
                let ms = match args.len() {
                    0 => now_ms(),
                    1 => {
                        let arg = args[0];
                        let numeric = arg.to_f64(&self.heap);
                        if arg.format(&self.heap).trim().parse::<f64>().is_ok()
                            && !matches!(arg, Value::Str(_))
                        {
                            numeric
                        } else {
                            let s = arg.format(&self.heap);
                            super::date_calc::parse_iso_ms(&s)
                                .or_else(|| s.trim().parse::<f64>().ok())
                                .unwrap_or(f64::NAN)
                        }
                    }
                    _ => {
                        let part = |i: usize, fallback: i64| {
                            args.get(i)
                                .map_or(fallback, |v| v.to_f64(&self.heap) as i64)
                        };
                        let mut year = part(0, 0);
                        if (0..=99).contains(&year) {
                            year += 1900;
                        }
                        super::date_calc::make_epoch_ms(
                            year,
                            part(1, 0),
                            part(2, 1),
                            part(3, 0),
                            part(4, 0),
                            part(5, 0),
                        )
                    }
                };
                let ms_key = self.heap.intern("__dateMs");
                self.heap.set_prop(id, ms_key, Value::from_f64(ms));
                for (name, getter) in [
                    ("getTime", 563_u16),
                    ("getDay", 564),
                    ("getDate", 565),
                    ("getMonth", 566),
                    ("getFullYear", 567),
                    ("getHours", 568),
                    ("getMinutes", 569),
                    ("getSeconds", 570),
                    ("getMilliseconds", 571),
                    ("getUTCDay", 572),
                    ("getUTCDate", 573),
                    ("getUTCMonth", 574),
                    ("getUTCFullYear", 575),
                    ("getUTCHours", 576),
                    ("getUTCMinutes", 577),
                    ("getUTCSeconds", 578),
                    ("getUTCMilliseconds", 579),
                    ("toISOString", 580),
                ] {
                    let key = self.heap.intern(name);
                    self.heap.set_prop(id, key, Value::NativeFunc(getter));
                }
                Value::Obj(id)
            }
            255 => {
                // ES2020 §20.4: a Symbol is a unique, non-string primitive.
                // Represented as a marked object so no Value variant changes
                // are needed in the rest of the VM.
                let id = self.heap.alloc_object(None);
                let key = self.heap.intern("__megiSymbol");
                self.heap.set_prop(id, key, Value::Bool(true));
                let description = args
                    .first()
                    .map_or_else(String::new, |value| value.format(&self.heap));
                let description_key = self.heap.intern("__symbolDesc");
                let description_id = self.heap.intern(&description);
                self.heap
                    .set_prop(id, description_key, Value::Str(description_id));
                Value::Obj(id)
            }
            259 => {
                if let Some(Value::Obj(existing)) = args.first().copied()
                    && self.heap.find_prop_name(existing, "__megiBigInt").is_some()
                {
                    return Value::Obj(existing);
                }
                let id = self.heap.alloc_object(None);
                let key = self.heap.intern("__megiBigInt");
                self.heap.set_prop(id, key, Value::Bool(true));
                let value_key = self.heap.intern("__bigintValue");
                let raw = args
                    .first()
                    .copied()
                    .unwrap_or(Value::Undefined)
                    .format(&self.heap);
                let cleaned: String = raw.chars().filter(|&c| c != '_').collect();
                let decimal = if let Some(hex) = cleaned
                    .strip_prefix("0x")
                    .or_else(|| cleaned.strip_prefix("0X"))
                {
                    u128::from_str_radix(hex, 16).map_or(cleaned.clone(), |v| v.to_string())
                } else if let Some(bin) = cleaned
                    .strip_prefix("0b")
                    .or_else(|| cleaned.strip_prefix("0B"))
                {
                    u128::from_str_radix(bin, 2).map_or(cleaned.clone(), |v| v.to_string())
                } else if let Some(oct) = cleaned
                    .strip_prefix("0o")
                    .or_else(|| cleaned.strip_prefix("0O"))
                {
                    u128::from_str_radix(oct, 8).map_or(cleaned.clone(), |v| v.to_string())
                } else {
                    cleaned.clone()
                };
                let decimal_id = self.heap.intern(&decimal);
                self.heap.set_prop(id, value_key, Value::Str(decimal_id));
                Value::Obj(id)
            }
            256 => {
                // ECMA-262 §28.2.1 ProxyCreate: keep target *and* handler so a
                // later Get can dispatch the `get` trap.
                let target = args.first().copied().unwrap_or(Value::Undefined);
                let handler = args.get(1).copied().unwrap_or(Value::Undefined);
                let proxy = self.heap.alloc_object(None);
                let proxy_key = self.heap.intern("proxy");
                self.heap.set_prop(proxy, proxy_key, target);
                let handler_key = self.heap.intern("handler");
                self.heap.set_prop(proxy, handler_key, handler);
                let revoke_key = self.heap.intern("revoke");
                self.heap
                    .set_prop(proxy, revoke_key, Value::NativeFunc(258));
                Value::Obj(proxy)
            }
            _ => Value::Undefined,
        }
    }

    /// ECMA-262 §12.5.6: built-in constructor objects report "function".
    pub(super) fn typeof_value(&mut self, value: Value) -> &'static str {
        // ECMA-262 §28.2: typeof a Proxy matches the type of its target.
        if let Value::Obj(id) = value
            && let Some(target) = self.heap.find_prop_name(id, "proxy")
        {
            return self.typeof_value(target);
        }
        if let Value::Obj(id) = value {
            for (marker, name) in [("__megiSymbol", "symbol"), ("__megiBigInt", "bigint")] {
                let key = self.heap.intern(marker);
                if self.heap.get_prop(id, key).is_some() {
                    return name;
                }
            }
        }
        if self.marked_constructor(value).is_some() {
            "function"
        } else {
            value.typeof_str()
        }
    }

    pub(super) fn marked_constructor(&mut self, object: Value) -> Option<u16> {
        let Value::Obj(id) = object else {
            return None;
        };
        let key = self.heap.intern("__megiCtor");
        self.heap
            .get_prop(id, key)
            .and_then(|(value, _)| match value {
                Value::NativeFunc(marker @ (241..=256)) => Some(marker),
                _ => None,
            })
    }
}
