//! `Function.prototype.call`/`apply`/`bind` for JS and native functions.
//!
//! Split out of `exec_closure.rs`, which is at the AGENTS.md §4 file-size cap.
//! A native function is a `Value::NativeFunc(id)` with no `JsFunction`
//! descriptor, so binding one allocates a marker closure: its `props` object
//! records the native target id while `bound_this`/`bound_args` hold the
//! receiver and partial arguments (ECMA-262 §10.3.3 `BoundFunctionCreate`).
//! [`Vm::dispatch_call`] recognises the marker and forwards to the native.

use super::super::exec::{CallFrame, Vm};
use super::super::heap::{FuncBody, JsFunction};
use super::super::token::VmError;
use super::super::value::{ChunkId, FuncId, StrId, Value};
use super::exec_extra_native::{
    GET_OWN_PROPERTY_DESCRIPTOR, GET_OWN_PROPERTY_NAMES, PROPERTY_IS_ENUMERABLE,
    TYPED_ARRAY_BYTE_LENGTH,
};

/// Property on a marker closure's `props` object holding the bound native id.
const BOUND_NATIVE_KEY: &str = "__megiBoundNative";

/// Sentinel body for marker closures: never compiled or executed because
/// `dispatch_call` intercepts the marker first.
const MARKER_CHUNK: ChunkId = ChunkId(u32::MAX);

/// Upper bound for call/apply/bind indirection (`f.call.call(...)` chains).
const MAX_FORWARD_DEPTH: u32 = 32;

impl Vm {
    /// Native id bound into a marker closure, if `func_id` is one.
    #[must_use]
    pub(crate) fn bound_native_target(&self, func_id: FuncId) -> Option<u16> {
        let function = self.heap.function(func_id)?;
        if !matches!(function.body, FuncBody::Compiled(MARKER_CHUNK)) {
            return None;
        }
        let marker = function.props?;
        match self.heap.find_prop_name(marker, BOUND_NATIVE_KEY)? {
            Value::NativeFunc(id) => Some(id),
            _ => None,
        }
    }

    /// Property lookup for `Value::NativeFunc` receivers. Every native
    /// function inherits `Function.prototype`'s `call`/`apply`/`bind`.
    pub(crate) fn native_func_prop(&mut self, id: u16, key: StrId) -> Value {
        match (id, &*self.heap.get_str(key)) {
            (_, "call") => Value::NativeFunc(200),
            (_, "apply") => Value::NativeFunc(201),
            (_, "bind") => Value::NativeFunc(202),
            (id @ (210..=214 | 724..=727), "prototype") => self.typed_array_ctor_proto(id),
            (13, "fromCharCode") => Value::NativeFunc(530),
            (210, "isView") => Value::NativeFunc(671),
            (404, "UNSENT") => Value::Int(0),
            (404, "OPENED") => Value::Int(1),
            (404, "HEADERS_RECEIVED") => Value::Int(2),
            (404, "LOADING") => Value::Int(3),
            (404, "DONE") => Value::Int(4),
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
            (101, "prototype") => Value::Obj(self.promise_prototype()),
            (_, "toString") => Value::NativeFunc(523),
            (id, "name") => {
                let name = match id {
                    90 => "Error",
                    91 => "TypeError",
                    92 => "RangeError",
                    261 => "ReferenceError",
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

    /// Resolves `target` down to a JS function frame or a native result.
    ///
    /// `call`/`apply`/`bind` on either receiver kind rewrite the pending call,
    /// so `Function.prototype.call.bind(f)` ends up invoking `f` with the
    /// receiver supplied by the eventual call site (ECMA-262 §19.2.3.3).
    fn dispatch_call(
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
                    PROPERTY_IS_ENUMERABLE => {
                        let result = self.property_is_enumerable(this_val, &args);
                        self.regs[base + dst as usize] = result;
                        return Ok(());
                    }
                    id @ (GET_OWN_PROPERTY_DESCRIPTOR
                    | GET_OWN_PROPERTY_NAMES
                    | TYPED_ARRAY_BYTE_LENGTH) => {
                        let begin = self.regs.len();
                        self.regs.extend_from_slice(&args);
                        self.exec_extra_native(id, base, dst, this_val, begin, args.len());
                        self.regs.truncate(begin);
                        return Ok(());
                    }
                    _ => {
                        let begin = self.regs.len();
                        self.regs.extend_from_slice(&args);
                        let result = self.call_native(id, this_val, begin, args.len());
                        self.regs.truncate(begin);
                        self.regs[base + dst as usize] = result;
                        return Ok(());
                    }
                },
                _ => return Err(VmError::Type("call target is not a function".to_owned())),
            }
        }
        Err(VmError::Type(
            "call/apply/bind chain is too deep".to_owned(),
        ))
    }

    /// Pushes a frame for an ordinary (possibly bound) JS function.
    fn push_plain_func_frame(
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
            ret_dst: dst,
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

    /// Builds a bound function for `target` (§10.3.3), flattening an existing
    /// bound receiver/argument list as the spec requires.
    fn make_bound_function(
        &mut self,
        target: Value,
        this_arg: Value,
        partial: &[Value],
    ) -> Result<Value, VmError> {
        match target {
            Value::Func(func_id) => {
                let Some(template) = self.heap.function(func_id).cloned() else {
                    return Ok(Value::Undefined);
                };
                let bound_this = template.bound_this.or(Some(this_arg));
                let mut bound_args = template.bound_args;
                bound_args.extend_from_slice(partial);
                let bound_id = self.heap.alloc_function(JsFunction {
                    prototype: None,
                    bound_this,
                    bound_args,
                    ..template
                });
                Ok(Value::Func(bound_id))
            }
            Value::NativeFunc(native_id) => {
                let marker = self.heap.alloc_object(None);
                let key = self.heap.intern(BOUND_NATIVE_KEY);
                self.heap
                    .set_prop(marker, key, Value::NativeFunc(native_id));
                let marker_id = self.heap.alloc_function(JsFunction {
                    name: None,
                    params: Vec::new(),
                    body: FuncBody::Compiled(MARKER_CHUNK),
                    captured_env: None,
                    prototype: None,
                    bound_this: Some(this_arg),
                    bound_args: partial.to_vec(),
                    super_ctor: None,
                    props: Some(marker),
                });
                Ok(Value::Func(marker_id))
            }
            _ => Err(VmError::Type("bind target is not a function".to_owned())),
        }
    }

    /// Wraps a native id as a callable marker closure with bound args,
    /// for host-side callbacks that arrive as `Value::NativeFunc`
    /// (promise resolve/reject, timer callbacks). Dispatch goes through
    /// `bound_native_target` like `Function.prototype.bind` results.
    pub(crate) fn wrap_native_bound(
        &mut self,
        native_id: u16,
        bound_this: Option<Value>,
        bound_args: Vec<Value>,
    ) -> Value {
        let marker = self.heap.alloc_object(None);
        let key = self.heap.intern(BOUND_NATIVE_KEY);
        self.heap
            .set_prop(marker, key, Value::NativeFunc(native_id));
        let marker_id = self.heap.alloc_function(JsFunction {
            name: None,
            params: Vec::new(),
            body: FuncBody::Compiled(MARKER_CHUNK),
            captured_env: None,
            prototype: None,
            bound_this,
            bound_args,
            super_ctor: None,
            props: Some(marker),
        });
        Value::Func(marker_id)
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
}
