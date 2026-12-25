//! `Function.prototype.call`/`apply`/`bind` for JS and native functions.
//!
//! Split out of `exec_closure.rs`, which is at the AGENTS.md §4 file-size cap.
//! A native function is a `Value::NativeFunc(id)` with no `JsFunction`
//! descriptor, so binding one allocates a marker closure: its `props` object
//! records the native target id while `bound_this`/`bound_args` hold the
//! receiver and partial arguments (ECMA-262 §10.3.3 `BoundFunctionCreate`).
//! [`Vm::dispatch_call`] recognises the marker and forwards to the native.

use super::super::exec::{CallFrame, Vm};
use super::super::heap::JsFunction;
use super::super::token::VmError;
use super::super::value::{FuncId, StrId, Value};
use super::exec_extra_native::{
    GET_OWN_PROPERTY_DESCRIPTOR, GET_OWN_PROPERTY_NAMES, GET_OWN_PROPERTY_SYMBOLS,
    PROPERTY_IS_ENUMERABLE, TYPED_ARRAY_BYTE_LENGTH,
};

/// Upper bound for call/apply/bind indirection (`f.call.call(...)` chains).
pub(super) const MAX_FORWARD_DEPTH: u32 = 32;

impl Vm {
    /// Property lookup for `Value::NativeFunc` receivers. Every native
    /// function inherits `Function.prototype`'s `call`/`apply`/`bind`.
    pub(crate) fn native_func_prop(&mut self, id: u16, key: StrId) -> Value {
        match (id, &*self.heap.get_str(key)) {
            (_, "call") => Value::NativeFunc(200),
            (_, "apply") => Value::NativeFunc(201),
            (_, "bind") => Value::NativeFunc(202),
            (id @ (210..=214 | 724..=727), "prototype") => self.typed_array_ctor_proto(id),
            (1161, "prototype") => {
                super::super::exec_data_view::data_view_prototype(&mut self.heap, self.global_obj)
                    .map_or(Value::Undefined, Value::Obj)
            }
            (13, "fromCharCode") => Value::NativeFunc(530),
            (13, "fromCodePoint") => Value::NativeFunc(1183),
            (210, "isView") => Value::NativeFunc(671),
            (404, "UNSENT") => Value::Int(0),
            (404, "OPENED") => Value::Int(1),
            (404, "HEADERS_RECEIVED") => Value::Int(2),
            (404, "LOADING") => Value::Int(3),
            (404, "DONE") => Value::Int(4),
            (1131, "imports") => Value::NativeFunc(1133),
            (1131, "exports") => Value::NativeFunc(1134),
            (id @ (1131 | 1132 | 1140), "prototype") => {
                let key_name = match id {
                    1131 => "__MegiWasmModuleProto",
                    1132 => "__MegiWasmInstanceProto",
                    _ => "__MegiWasmMemoryProto",
                };
                let key = self.heap.intern(key_name);
                self.heap
                    .get_prop(self.global_obj, key)
                    .map_or(Value::Undefined, |(v, _)| v)
            }
            (1116, "prototype") => {
                let key = self.heap.intern("__MegiSheetProto");
                self.heap
                    .get_prop(self.global_obj, key)
                    .map_or(Value::Undefined, |(v, _)| v)
            }
            (14, "isNaN") => Value::NativeFunc(96),
            (14, "isInteger") => Value::NativeFunc(94),
            (14, "isFinite") => Value::NativeFunc(95),
            (14, "parseInt") => Value::NativeFunc(11),
            (14, "parseFloat") => Value::NativeFunc(12),
            (14, "NaN") => Value::from_f64(f64::NAN),
            (14, "POSITIVE_INFINITY") => Value::from_f64(f64::INFINITY),
            (14, "NEGATIVE_INFINITY") => Value::from_f64(f64::NEG_INFINITY),
            (14, "MAX_VALUE") => Value::from_f64(f64::MAX),
            (14, "MIN_VALUE") => Value::from_f64(f64::MIN_POSITIVE),
            (14, "EPSILON") => Value::from_f64(f64::EPSILON),
            (101, "resolve") => Value::NativeFunc(99),
            (101, "all") => Value::NativeFunc(111),
            (101, "race") => Value::NativeFunc(1218),
            (101, "prototype") => Value::Obj(self.promise_prototype()),
            (_, "toString") => Value::NativeFunc(523),
            (id, "name") => {
                let name = match id {
                    90 => "Error",
                    91 => "TypeError",
                    92 => "RangeError",
                    261 => "ReferenceError",
                    1137 => "CompileError",
                    1138 => "LinkError",
                    1139 => "RuntimeError",
                    _ => "",
                };
                if name.is_empty() {
                    Value::Undefined
                } else {
                    Value::Str(self.heap.intern(name))
                }
            }
            _ => Value::Undefined,
        }
    }

    /// Resolves `target` down to a JS function frame or a native result.
    ///
    /// `call`/`apply`/`bind` on either receiver kind rewrite the pending call,
    /// so `Function.prototype.call.bind(f)` ends up invoking `f` with the
    /// receiver supplied by the eventual call site (ECMA-262 §19.2.3.3).
    pub(crate) fn dispatch_call(
        &mut self,
        base: usize,
        dst: u16,
        mut target: Value,
        mut this_val: Value,
        mut args: Vec<Value>,
    ) -> Result<(), VmError> {
        for _ in 0..MAX_FORWARD_DEPTH {
            match target {
                Value::Func(func_id) => {
                    let Some(native_id) = self.bound_native_target(func_id) else {
                        return self.push_plain_func_frame(base, dst, func_id, this_val, &args);
                    };
                    let (bound_this, bound_args) = self
                        .heap
                        .function(func_id)
                        .map_or((None, Vec::new()), |f| (f.bound_this, f.bound_args.clone()));
                    if let Some(bound) = bound_this {
                        this_val = bound;
                    }
                    let mut forwarded = bound_args;
                    forwarded.extend_from_slice(&args);
                    args = forwarded;
                    target = Value::NativeFunc(native_id);
                }
                Value::NativeFunc(id) => match id {
                    200 => {
                        let next_this = args.first().copied().unwrap_or(Value::Undefined);
                        let forwarded = args.get(1..).unwrap_or(&[]).to_vec();
                        target = this_val;
                        this_val = next_this;
                        args = forwarded;
                    }
                    201 => {
                        let next_this = args.first().copied().unwrap_or(Value::Undefined);
                        let forwarded = match args.get(1).copied() {
                            Some(Value::Obj(array)) => self
                                .heap
                                .array_elements(array)
                                .map_or_else(Vec::new, <[Value]>::to_vec),
                            _ => Vec::new(),
                        };
                        target = this_val;
                        this_val = next_this;
                        args = forwarded;
                    }
                    202 => {
                        let this_arg = args.first().copied().unwrap_or(Value::Undefined);
                        let partial = args.get(1..).unwrap_or(&[]);
                        let bound = self.make_bound_function(this_val, this_arg, partial)?;
                        self.regs[base + dst as usize] = bound;
                        return Ok(());
                    }
                    id @ (203..=206 | 210..=218) => {
                        let begin = self.regs.len();
                        self.regs.extend_from_slice(&args);
                        let result = self.exec_native_func_method(
                            id,
                            base,
                            dst,
                            this_val,
                            begin,
                            args.len(),
                        );
                        self.regs.truncate(begin);
                        return result;
                    }
                    420 => {
                        let mut host = self.host.take();
                        let allowed = host.as_mut().is_none_or(|h| {
                            h.call(420, Value::Undefined, &[], self).to_bool(&self.heap)
                        });
                        self.host = host;
                        if !allowed {
                            super::super::dom_interfaces::throw_named(
                                self,
                                "EvalError",
                                "Content-Security-Policy: 'unsafe-eval' is required for eval/Function",
                            );
                            let error = self.last_error.take().unwrap_or(VmError::Type(
                                "Content-Security-Policy: 'unsafe-eval' is required for eval/Function"
                                    .to_owned(),
                            ));
                            return Err(error);
                        }
                        let val = if let Some(src) = args.first() {
                            let source = src.format(&self.heap);
                            self.eval_dynamic(&source)?
                        } else {
                            Value::Undefined
                        };
                        self.regs[base + dst as usize] = val;
                        self.drain_pending_callbacks();
                        return Ok(());
                    }
                    262 => {
                        return self.exec_reflect_construct_args(base, dst, &args);
                    }
                    super::super::exec_promise::PROMISE_REJECT => {
                        self.call_promise_reject_args(base, dst, &args);
                        return Ok(());
                    }
                    PROPERTY_IS_ENUMERABLE => {
                        let result = self.property_is_enumerable(this_val, &args);
                        self.regs[base + dst as usize] = result;
                        return Ok(());
                    }
                    id @ (GET_OWN_PROPERTY_DESCRIPTOR
                    | GET_OWN_PROPERTY_NAMES
                    | GET_OWN_PROPERTY_SYMBOLS
                    | TYPED_ARRAY_BYTE_LENGTH) => {
                        let begin = self.regs.len();
                        self.regs.extend_from_slice(&args);
                        self.exec_extra_native(id, base, dst, this_val, begin, args.len());
                        self.regs.truncate(begin);
                        return Ok(());
                    }
                    _ => {
                        let caller_depth = self.frames.len();
                        let begin = self.regs.len();
                        self.regs.extend_from_slice(&args);
                        let result = self.call_native(id, this_val, begin, args.len());
                        self.regs.truncate(begin);
                        if self.frames.len() < caller_depth
                            || self.frames.last().map(|frame| frame.base) != Some(base)
                        {
                            return Ok(());
                        }
                        self.regs[base + dst as usize] = result;
                        self.drain_pending_callbacks();
                        return Ok(());
                    }
                },
                Value::Obj(callee_obj) => {
                    let wasm_index = self
                        .heap
                        .find_prop_name(callee_obj, "__wasmFuncIndex")
                        .map(|v| v.to_i32(&self.heap));
                    let wasm_instance = self
                        .heap
                        .find_prop_name(callee_obj, "__wasmInstance")
                        .and_then(|v| match v {
                            Value::Obj(id) => Some(id),
                            _ => None,
                        });
                    if let (Some(func_idx), Some(instance_id)) = (wasm_index, wasm_instance) {
                        let call_args: Vec<super::super::wasm_interp::WasmValue> = args
                            .iter()
                            .map(|v| super::super::wasm_interp::WasmValue::from_js(*v, &self.heap))
                            .collect();
                        let result =
                            self.call_wasm_exported(instance_id, func_idx as u32, call_args);
                        let value = result?;
                        self.regs[base + dst as usize] = value;
                        self.drain_pending_callbacks();
                        return Ok(());
                    }
                    if let Some(marker) = self.marked_constructor(Value::Obj(callee_obj)) {
                        let result = if marker == 245 {
                            let begin = self.regs.len();
                            self.regs.extend_from_slice(&args);
                            let res = self.call_native(46, Value::Undefined, begin, args.len());
                            self.regs.truncate(begin);
                            res
                        } else {
                            self.construct_builtin(marker, &args)
                        };
                        self.regs[base + dst as usize] = result;
                        self.drain_pending_callbacks();
                        return Ok(());
                    }
                    return Err(VmError::Type("object is not a function".to_owned()));
                }
                _ => return Err(VmError::Type("call target is not a function".to_owned())),
            }
        }
        Err(VmError::Type(
            "call/apply/bind chain is too deep".to_owned(),
        ))
    }

    /// Pushes a call frame for `func_id`, honouring bound receiver/arguments
    /// and forwarding marker closures to their native target.
    pub(crate) fn push_func_frame(
        &mut self,
        base: usize,
        dst: u16,
        func_id: FuncId,
        this_val: Value,
        call_args: &[Value],
    ) -> Result<(), VmError> {
        self.dispatch_call(
            base,
            dst,
            Value::Func(func_id),
            this_val,
            call_args.to_vec(),
        )
    }

    /// Pushes a frame for an ordinary (possibly bound) JS function.
    pub(super) fn push_plain_func_frame(
        &mut self,
        _base: usize,
        dst: u16,
        func_id: FuncId,
        this_val: Value,
        call_args: &[Value],
    ) -> Result<(), VmError> {
        if self.frames.len() >= self.budget.max_call_depth {
            return Err(VmError::BudgetExceeded("call depth"));
        }
        let chunk_id = self.ensure_compiled(func_id)?;
        let (param_len, captured_env, bound_this, bound_args) =
            self.heap.function(func_id).map_or_else(
                || (0, None, None, Vec::new()),
                |f| {
                    (
                        f.params.len(),
                        f.captured_env,
                        f.bound_this,
                        f.bound_args.clone(),
                    )
                },
            );
        let new_base = self.regs.len();
        let num_regs = self.heap.chunk(chunk_id).expect("chunk").num_regs as usize;
        self.regs
            .resize(new_base + num_regs.max(param_len).max(1), Value::Undefined);
        let total_bound = bound_args.len();
        for (i, val) in bound_args.iter().take(param_len).enumerate() {
            self.regs[new_base + i] = *val;
        }
        for (i, &val) in call_args
            .iter()
            .take(param_len.saturating_sub(total_bound))
            .enumerate()
        {
            self.regs[new_base + total_bound + i] = val;
        }
        self.frames.push(CallFrame {
            chunk: chunk_id,
            pc: 0,
            base: new_base,
            this_val: bound_this.unwrap_or(this_val),
            ret_dst: usize::from(dst),
            try_depth: self.try_stack.len(),
            env: captured_env,
            func_id: Some(func_id),
            construct_obj: None,
            new_target: Value::Undefined,
            arguments: Some({
                let mut all = bound_args.clone();
                all.extend_from_slice(call_args);
                self.heap.alloc_array(all)
            }),
        });
        Ok(())
    }

    /// Native ids 200..=206 and 210..=218 dispatched from `Op::Call`.
    pub(crate) fn exec_native_func_method(
        &mut self,
        id: u16,
        base: usize,
        dst: u16,
        this_val: Value,
        args_begin: usize,
        argc: usize,
    ) -> Result<(), VmError> {
        let args: Vec<Value> = self.regs[args_begin..args_begin + argc].to_vec();
        match id {
            200 | 201 => {
                let next_this = args.first().copied().unwrap_or(Value::Undefined);
                let forwarded: Vec<Value> = if id == 200 {
                    args.get(1..).unwrap_or(&[]).to_vec()
                } else if let Some(Value::Obj(arr_id)) = args.get(1).copied() {
                    self.heap
                        .array_elements(arr_id)
                        .map_or_else(Vec::new, <[Value]>::to_vec)
                } else {
                    Vec::new()
                };
                self.dispatch_call(base, dst, this_val, next_this, forwarded)
            }
            202 => {
                let this_arg = args.first().copied().unwrap_or(Value::Undefined);
                let partial = args.get(1..).unwrap_or(&[]);
                let bound = self.make_bound_function(this_val, this_arg, partial)?;
                self.regs[base + dst as usize] = bound;
                Ok(())
            }
            203..=206 | 218 => {
                let res =
                    super::super::exec_object::object_proto_builtin(id, &args, &mut self.heap);
                self.regs[base + dst as usize] = res;
                Ok(())
            }
            210..=217 => {
                let res = super::super::exec_typed_array::typed_array_builtin(
                    id,
                    this_val,
                    &args,
                    &mut self.heap,
                );
                self.regs[base + dst as usize] = res;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub(in crate::vm) fn exec_make_closure(&mut self, frame: CallFrame, dst: u16, func_id: FuncId) {
        let base = frame.base;
        let Some(env) = frame.env else {
            self.regs[base + dst as usize] = Value::Func(func_id);
            return;
        };
        let Some(template) = self.heap.function(func_id).cloned() else {
            self.regs[base + dst as usize] = Value::Func(func_id);
            return;
        };
        let closure = JsFunction {
            captured_env: Some(env),
            prototype: None,
            ..template
        };
        let new_id = self.heap.alloc_function(closure);
        self.regs[base + dst as usize] = Value::Func(new_id);
    }

    /// ECMA-262 §15.2.5: a named FunctionExpression binds its own name in an
    /// immutable declarative environment outside its parameter scope.
    pub(in crate::vm) fn exec_make_named_closure(
        &mut self,
        frame: CallFrame,
        dst: u16,
        func_id: FuncId,
    ) {
        let base = frame.base;
        let Some(template) = self.heap.function(func_id).cloned() else {
            self.regs[base + dst as usize] = Value::Func(func_id);
            return;
        };
        let Some(name) = template.name else {
            self.exec_make_closure(frame, dst, func_id);
            return;
        };
        let closure = JsFunction {
            captured_env: None,
            prototype: None,
            ..template
        };
        let new_id = self.heap.alloc_function(closure);
        let self_env = self.heap.alloc_object(frame.env);
        self.heap.set_prop(self_env, name, Value::Func(new_id));
        if let Some(function) = self.heap.function_mut(new_id) {
            function.captured_env = Some(self_env);
        }
        self.regs[base + dst as usize] = Value::Func(new_id);
    }

    /// Arrow functions capture the creating frame's `this` lexically
    /// (ECMA-262 §15.3.4) and ignore a receiver supplied at call time.
    pub(in crate::vm) fn exec_make_arrow_closure(
        &mut self,
        frame: CallFrame,
        dst: u16,
        func_id: FuncId,
    ) {
        let base = frame.base;
        let Some(template) = self.heap.function(func_id).cloned() else {
            self.regs[base + dst as usize] = Value::Func(func_id);
            return;
        };
        let closure = JsFunction {
            captured_env: frame.env.or(template.captured_env),
            prototype: None,
            bound_this: Some(frame.this_val),
            ..template
        };
        let new_id = self.heap.alloc_function(closure);
        self.regs[base + dst as usize] = Value::Func(new_id);
    }

    /// ECMA-262 §12.5.6: built-in constructor objects report "function".
    pub(in crate::vm) fn typeof_value(&mut self, value: Value) -> &'static str {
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

    pub(in crate::vm) fn marked_constructor(&mut self, object: Value) -> Option<u16> {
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
