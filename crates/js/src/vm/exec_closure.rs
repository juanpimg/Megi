//! Lexical closures, constructors (`new`), `prototype`, `instanceof`, `in`, and `delete`.

use super::exec::{CallFrame, Vm};
use super::heap::JsFunction;
use super::token::VmError;
use super::value::{AccessorId, FuncId, StrId, Value};

impl Vm {
    pub(super) fn exec_push_env(&mut self, frame: CallFrame) -> Result<(), VmError> {
        self.ensure_heap_budget()?;
        let env = self.heap.alloc_object(frame.env);
        if let Some(fid) = frame.func_id {
            let params: Vec<StrId> = self
                .heap
                .function(fid)
                .map_or_else(Vec::new, |f| f.params.clone());
            for (i, param) in params.into_iter().enumerate() {
                let val = self
                    .regs
                    .get(frame.base + i)
                    .copied()
                    .unwrap_or(Value::Undefined);
                self.heap.set_prop(env, param, val);
            }
        }
        if let Some(top) = self.frames.last_mut() {
            top.env = Some(env);
        }
        Ok(())
    }

    pub(super) fn exec_def_lex(&mut self, frame: CallFrame, name: StrId, src: u16) {
        let val = self.regs[frame.base + src as usize];
        let target = frame.env.unwrap_or(self.global_obj);
        self.heap.set_prop(target, name, val);
    }

    /// ECMA-262 §6.2.3: a reference with an unresolvable base throws before
    /// property access, even under `typeof`.
    pub(super) fn exec_get_var_strict(
        &mut self,
        frame: CallFrame,
        dst: u16,
        name: StrId,
    ) -> Result<(), VmError> {
        let mut scope = frame.env;
        let mut found = false;
        while let Some(env) = scope {
            if self.heap.get_prop(env, name).is_some() {
                found = true;
                break;
            }
            scope = self.heap.object(env).and_then(|object| object.proto);
        }
        if !found && self.heap.get_prop(self.global_obj, name).is_some() {
            found = true;
        }
        if !found {
            let label = self.heap.get_str(name).to_owned();
            let message = Value::Str(self.heap.intern(&format!("{label} is not defined")));
            let error = super::exec_collections::error_builtin(
                261,
                Value::Undefined,
                &[message],
                &mut self.heap,
            );
            return Err(VmError::Thrown(error));
        }
        self.exec_get_var(frame, dst, name);
        Ok(())
    }

    pub(super) fn exec_get_var(&mut self, frame: CallFrame, dst: u16, name: StrId) {
        let mut val = None;
        if let Some(env) = frame.env {
            val = self.heap.get_prop(env, name).map(|(v, _)| v);
        }
        let mut resolved = val.unwrap_or_else(|| {
            self.heap
                .get_prop(self.global_obj, name)
                .map_or(Value::Undefined, |(v, _)| v)
        });
        if let Value::Accessor(aid) = resolved {
            resolved = self.invoke_getter(aid, Value::Obj(self.global_obj));
        }
        self.regs[frame.base + dst as usize] = resolved;
    }

    pub(super) fn exec_set_var(&mut self, frame: CallFrame, name: StrId, src: u16) {
        let val = self.regs[frame.base + src as usize];
        let mut cur = frame.env;
        while let Some(env_id) = cur {
            let has_own = self
                .heap
                .object(env_id)
                .is_some_and(|o| self.heap.shape(o.shape).props.contains_key(&name));
            if has_own {
                self.heap.set_prop(env_id, name, val);
                return;
            }
            cur = self.heap.object(env_id).and_then(|o| o.proto);
        }
        self.heap.set_prop(self.global_obj, name, val);
    }

    pub(super) fn exec_make_closure(&mut self, frame: CallFrame, dst: u16, func_id: FuncId) {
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

    pub(super) fn exec_instanceof(&mut self, base: usize, dst: u16, lhs: u16, rhs: u16) {
        let mut result = false;
        let rhs_value = self.regs[base + rhs as usize];
        let lhs_value = self.regs[base + lhs as usize];
        // Native error constructors have no function prototype object; their
        // instances carry `constructor` instead (ECMA-262 §19.2 / §13.10).
        if let (Value::Obj(object), Value::NativeFunc(id)) = (lhs_value, rhs_value)
            && ((90..=92).contains(&id) || id == 261)
            && matches!(
                self.heap.find_prop_name(object, "constructor"),
                Some(Value::NativeFunc(constructor)) if constructor == id
            )
        {
            self.regs[base + dst as usize] = Value::Bool(true);
            return;
        }
        let target_proto = match rhs_value {
            Value::Func(func_id) => self.heap.function(func_id).and_then(|f| f.prototype),
            Value::Obj(ctor) => self
                .heap
                .find_prop_name(ctor, "prototype")
                .and_then(|value| match value {
                    Value::Obj(id) => Some(id),
                    _ => None,
                }),
            _ => None,
        };
        if let (Value::Obj(mut cur), Some(target_proto)) = (lhs_value, target_proto) {
            while let Some(next) = self.heap.object(cur).and_then(|o| o.proto) {
                if next == target_proto {
                    result = true;
                    break;
                }
                cur = next;
            }
        }
        self.regs[base + dst as usize] = Value::Bool(result);
    }

    pub(super) fn exec_has_prop(&mut self, base: usize, dst: u16, key_reg: u16, obj_reg: u16) {
        let mut result = false;
        if let Value::Obj(obj_id) = self.regs[base + obj_reg as usize] {
            let key_str = self.regs[base + key_reg as usize].format(&self.heap);
            let key = self.heap.intern(&key_str);
            result = self.heap.get_prop(obj_id, key).is_some();
        }
        self.regs[base + dst as usize] = Value::Bool(result);
    }

    pub(super) fn exec_delete_prop(&mut self, base: usize, dst: u16, obj_reg: u16, key: StrId) {
        let ok = !matches!(self.regs[base + obj_reg as usize], Value::Obj(id) if !self.heap.delete_prop(id, key));
        self.regs[base + dst as usize] = Value::Bool(ok);
    }

    pub(super) fn exec_delete_index(&mut self, base: usize, dst: u16, obj_reg: u16, idx_reg: u16) {
        let ok = match self.regs[base + obj_reg as usize] {
            Value::Obj(obj_id) => {
                let idx_val = self.regs[base + idx_reg as usize];
                if let Value::Int(i) = idx_val
                    && i >= 0
                    && let Some(o) = self.heap.object_mut(obj_id)
                    && let Some(elems) = &mut o.array_elements
                {
                    if (i as usize) < elems.len() {
                        elems[i as usize] = Value::Undefined;
                    }
                    true
                } else {
                    let s = idx_val.format(&self.heap);
                    let key = self.heap.intern(&s);
                    self.heap.delete_prop(obj_id, key)
                }
            }
            _ => true,
        };
        self.regs[base + dst as usize] = Value::Bool(ok);
    }

    pub(super) fn exec_get_func_prop(&mut self, func_id: FuncId, key: StrId) -> Value {
        match self.heap.get_str(key) {
            "prototype" => Value::Obj(self.heap.ensure_function_prototype(func_id)),
            "call" => Value::NativeFunc(200),
            "apply" => Value::NativeFunc(201),
            "bind" => Value::NativeFunc(202),
            _ => {
                let mut cur = Some(func_id);
                while let Some(fid) = cur {
                    let Some(f) = self.heap.function(fid) else {
                        break;
                    };
                    if let Some(props) = f.props
                        && let Some((val, _)) = self.heap.get_prop(props, key)
                    {
                        return val;
                    }
                    cur = f.super_ctor;
                }
                if self.heap.get_str(key) == "toString" {
                    Value::NativeFunc(523)
                } else {
                    Value::Undefined
                }
            }
        }
    }

    pub(super) fn exec_keys(&mut self, base: usize, dst: u16, obj_reg: u16) -> Result<(), VmError> {
        self.ensure_heap_budget()?;
        let elems: Vec<Value> = match self.regs[base + obj_reg as usize] {
            Value::Obj(oid) => self
                .heap
                .enum_keys(oid)
                .into_iter()
                .map(Value::Str)
                .collect(),
            _ => Vec::new(),
        };
        let arr = self.heap.alloc_array(elems);
        self.regs[base + dst as usize] = Value::Obj(arr);
        Ok(())
    }

    pub(super) fn push_func_frame(
        &mut self,
        base: usize,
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
        let _ = base;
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

    pub(super) fn exec_func_or_proto_native(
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
                let Value::Func(fid) = this_val else {
                    return Err(VmError::Type(
                        "call/apply target is not a function".to_owned(),
                    ));
                };
                let target_this = args.first().copied().unwrap_or(Value::Undefined);
                let forward: Vec<Value> = if id == 200 {
                    args.get(1..).unwrap_or(&[]).to_vec()
                } else if let Some(Value::Obj(arr_id)) = args.get(1).copied() {
                    self.heap
                        .array_elements(arr_id)
                        .map_or_else(Vec::new, <[Value]>::to_vec)
                } else {
                    Vec::new()
                };
                self.push_func_frame(base, dst, fid, target_this, &forward)
            }
            202 => {
                let Value::Func(fid) = this_val else {
                    return Err(VmError::Type("bind target is not a function".to_owned()));
                };
                let Some(template) = self.heap.function(fid).cloned() else {
                    self.regs[base + dst as usize] = Value::Undefined;
                    return Ok(());
                };
                let bound_this = template
                    .bound_this
                    .or_else(|| Some(args.first().copied().unwrap_or(Value::Undefined)));
                let mut bound_args = template.bound_args;
                if args.len() > 1 {
                    bound_args.extend_from_slice(&args[1..]);
                }
                let bound_id = self.heap.alloc_function(JsFunction {
                    prototype: None,
                    bound_this,
                    bound_args,
                    ..template
                });
                self.regs[base + dst as usize] = Value::Func(bound_id);
                Ok(())
            }
            203..=206 | 218 => {
                let res = super::exec_object::object_proto_builtin(id, &args, &mut self.heap);
                self.regs[base + dst as usize] = res;
                Ok(())
            }
            210..=217 => {
                let res = super::exec_typed_array::typed_array_builtin(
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

    pub(super) fn exec_set_func_prop(&mut self, func_id: FuncId, key: StrId, val: Value) {
        if self.heap.get_str(key) == "prototype" {
            if let Value::Obj(oid) = val
                && let Some(func) = self.heap.function_mut(func_id)
            {
                func.prototype = Some(oid);
            }
            return;
        }
        let existing = self.heap.function(func_id).and_then(|f| f.props);
        let props = match existing {
            Some(oid) => oid,
            None => {
                let oid = self.heap.alloc_object(None);
                if let Some(func) = self.heap.function_mut(func_id) {
                    func.props = Some(oid);
                }
                oid
            }
        };
        self.heap.set_prop(props, key, val);
    }

    pub(super) fn exec_set_class_super(
        &mut self,
        base: usize,
        ctor_reg: u16,
        super_reg: u16,
    ) -> Result<(), VmError> {
        let (Value::Func(ctor_id), Value::Func(super_id)) = (
            self.regs[base + ctor_reg as usize],
            self.regs[base + super_reg as usize],
        ) else {
            return Err(VmError::Type(
                "extends target must be a constructor".to_owned(),
            ));
        };
        let ctor_proto = self.heap.ensure_function_prototype(ctor_id);
        let super_proto = self.heap.ensure_function_prototype(super_id);
        if let Some(proto_obj) = self.heap.object_mut(ctor_proto) {
            proto_obj.proto = Some(super_proto);
        }
        if let Some(ctor_fn) = self.heap.function_mut(ctor_id) {
            ctor_fn.super_ctor = Some(super_id);
        }
        Ok(())
    }

    pub(super) fn exec_super_call(
        &mut self,
        frame: CallFrame,
        dst: u16,
        arg_start: u16,
        arg_count: u8,
    ) -> Result<(), VmError> {
        let Some(super_id) = frame
            .func_id
            .and_then(|fid| self.heap.function(fid))
            .and_then(|f| f.super_ctor)
        else {
            return Err(VmError::Type(
                "super() has no parent constructor".to_owned(),
            ));
        };
        let begin = frame.base + arg_start as usize;
        let args = self.regs[begin..begin + arg_count as usize].to_vec();
        self.push_func_frame(frame.base, dst, super_id, frame.this_val, &args)?;
        // ECMA-262 §9.2.2: a `super()` call keeps the derived constructor's
        // `new.target` instead of replacing it with the parent constructor.
        if let Some(callee_frame) = self.frames.last_mut() {
            callee_frame.new_target = frame.new_target;
        }
        Ok(())
    }

    pub(super) fn exec_super_get(&mut self, frame: CallFrame, dst: u16, key: StrId) {
        let val = if let Value::Obj(oid) = frame.this_val
            && let Some(own_proto) = self.heap.object(oid).and_then(|o| o.proto)
            && let Some(parent_proto) = self.heap.object(own_proto).and_then(|o| o.proto)
        {
            self.heap
                .get_prop(parent_proto, key)
                .map_or(Value::Undefined, |(v, _)| v)
        } else {
            Value::Undefined
        };
        self.regs[frame.base + dst as usize] = val;
    }

    pub(super) fn invoke_getter(&mut self, aid: AccessorId, this_val: Value) -> Value {
        let Some(acc) = self.heap.accessor(aid) else {
            return Value::Undefined;
        };
        match acc.get {
            Some(Value::Func(fid)) => self.call_callback_with_this(fid, this_val, Vec::new()),
            Some(Value::NativeFunc(nid)) => {
                let mut host = self.host.take();
                let res = host
                    .as_mut()
                    .map_or(Value::Undefined, |h| h.call(nid, this_val, &[], self));
                self.host = host;
                res
            }
            _ => Value::Undefined,
        }
    }

    pub(super) fn invoke_setter(&mut self, aid: AccessorId, this_val: Value, val: Value) {
        let Some(acc) = self.heap.accessor(aid) else {
            return;
        };
        match acc.set {
            Some(Value::Func(fid)) => {
                self.call_callback_with_this(fid, this_val, vec![val]);
            }
            Some(Value::NativeFunc(nid)) => {
                let mut host = self.host.take();
                if let Some(h) = host.as_mut() {
                    h.call(nid, this_val, &[val], self);
                }
                self.host = host;
            }
            _ => {}
        }
    }
}
