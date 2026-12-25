//! Lexical closures, constructors (`new`), `prototype`, `instanceof`, `in`, and `delete`.

mod exec_bound;
mod exec_extra_native;
mod exec_function_native;

use super::exec::{CallFrame, Vm};
use super::token::VmError;
use super::value::{AccessorId, StrId, Value};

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
                let raw = self.heap.get_str(param);
                let binding = raw
                    .strip_prefix("\u{0}rest:")
                    .unwrap_or_else(|| raw.split('\u{0}').next().unwrap_or(&raw));
                let key = self.heap.intern(binding);
                self.heap.set_prop(env, key, val);
            }
        }
        if let Some(top) = self.frames.last_mut() {
            top.env = Some(env);
        }
        Ok(())
    }

    pub(super) fn exec_push_block_env(&mut self, frame: CallFrame) -> Result<(), VmError> {
        self.ensure_heap_budget()?;
        let env = self.heap.alloc_object(frame.env);
        if let Some(top) = self.frames.last_mut() {
            top.env = Some(env);
        }
        Ok(())
    }

    pub(super) fn exec_pop_env(&mut self) {
        if let Some(top) = self.frames.last_mut()
            && let Some(env) = top.env
        {
            top.env = self.heap.object(env).and_then(|object| object.proto);
        }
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
            // Own-only per level: this loop already walks the env chain,
            // so a full get_prop per level re-walked every suffix
            // (quadratic on a miss, the common `typeof` probe path).
            // Env objects are plain (see exec_get_var), so own slots are
            // the only readings the chain walk can resolve.
            if self.heap.get_own_prop(env, name).is_some() {
                found = true;
                break;
            }
            scope = self.heap.object(env).and_then(|object| object.proto);
        }
        if !found && self.heap.get_prop(self.global_obj, name).is_some() {
            found = true;
        }
        if !found {
            let label = self.heap.get_str(name);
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
            // Own-only: the env chain is walked explicitly by following
            // `proto` links below via get_prop on the global fallback;
            // per-level prototype walks here duplicated that traversal
            // (measured: ~2k reads with >=6 hops on a trivial realm).
            val = self.heap.get_own_prop(env, name);
            if val.is_none() {
                // Fall through to the next env level via proto link.
                let mut cur = self.heap.object(env).and_then(|o| o.proto);
                while val.is_none() {
                    match cur {
                        Some(e) => {
                            val = self.heap.get_own_prop(e, name);
                            cur = self.heap.object(e).and_then(|o| o.proto);
                        }
                        None => break,
                    }
                }
            }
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
            if self.heap.set_own_prop(env_id, name, val) {
                return;
            }
            cur = self.heap.object(env_id).and_then(|o| o.proto);
        }
        self.heap.set_prop(self.global_obj, name, val);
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
        // TypedArray/ArrayBuffer constructors (210..=214): instances are
        // byte-backed objects whose identity is their bytes_kind tag, so
        // instanceof answers from the tag instead of a prototype chain.
        if let (Value::Obj(object), Value::NativeFunc(ctor_id)) = (lhs_value, rhs_value)
            && ((210..=214).contains(&ctor_id) || (724..=727).contains(&ctor_id))
            && self.heap.is_byte_backed(object)
            && let Some(kind) = self.heap.object(object).map(|o| o.bytes_kind)
        {
            let matches = match ctor_id {
                210 => kind == super::typed_data::KIND_ARRAY_BUFFER,
                211 => kind == super::typed_data::KIND_UINT8,
                212 => kind == super::typed_data::KIND_UINT8_CLAMPED,
                213 => kind == super::typed_data::KIND_INT32,
                724 => kind == super::typed_data::KIND_UINT16,
                725 => kind == super::typed_data::KIND_INT16,
                726 => kind == super::typed_data::KIND_UINT32,
                727 => kind == super::typed_data::KIND_INT8,
                _ => kind == super::typed_data::KIND_FLOAT64,
            };
            self.regs[base + dst as usize] = Value::Bool(matches);
            return;
        }
        // XMLHttpRequest (NativeFunc 404): instances chain to the shared
        // prototype stashed on the global by `create_xhr`.
        if let (Value::Obj(object), Value::NativeFunc(404)) = (lhs_value, rhs_value) {
            let key = self.heap.intern("__megi_xhr_prototype");
            if let Some((Value::Obj(proto), _)) = self.heap.get_prop(self.global_obj, key) {
                let mut cur = self.heap.object(object).and_then(|o| o.proto);
                while let Some(id) = cur {
                    if id == proto {
                        result = true;
                        break;
                    }
                    cur = self.heap.object(id).and_then(|o| o.proto);
                }
            }
            self.regs[base + dst as usize] = Value::Bool(result);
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
            // Built-in constructors expose their prototype through
            // `native_func_prop` (e.g. `Promise.prototype`).
            Value::NativeFunc(id) => {
                let key = self.heap.intern("prototype");
                match self.native_func_prop(id, key) {
                    Value::Obj(proto) => Some(proto),
                    _ => None,
                }
            }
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
        match self.regs[base + obj_reg as usize] {
            Value::Obj(obj_id) => {
                let key_str = self.regs[base + key_reg as usize].format(&self.heap);
                let key = self.heap.intern(&key_str);
                result = self.heap.get_prop(obj_id, key).is_some();
            }
            Value::Func(func_id) => {
                let key_str = self.regs[base + key_reg as usize].format(&self.heap);
                let key = self.heap.intern(&key_str);
                let mut current = Some(func_id);
                while let Some(fid) = current {
                    let Some(function) = self.heap.function(fid) else {
                        break;
                    };
                    if let Some(props) = function.props
                        && self.heap.get_prop(props, key).is_some()
                    {
                        result = true;
                        break;
                    }
                    current = function.super_ctor;
                }
                if !result {
                    result = ["prototype", "name", "call", "apply", "bind", "toString"]
                        .iter()
                        .any(|name| self.heap.str_eq_ascii(key, name));
                }
            }
            _ => {}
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

    pub(super) fn exec_set_class_super(
        &mut self,
        base: usize,
        ctor_reg: u16,
        super_reg: u16,
    ) -> Result<(), VmError> {
        let ctor = self.regs[base + ctor_reg as usize];
        let super_value = self.regs[base + super_reg as usize];
        let Value::Func(ctor_id) = ctor else {
            return Err(VmError::Type(
                "extends target must be a constructor".to_owned(),
            ));
        };
        let super_native = match super_value {
            Value::Func(super_id) => {
                let ctor_proto = self.heap.ensure_function_prototype(ctor_id);
                let super_proto = self.heap.ensure_function_prototype(super_id);
                if let Some(proto_obj) = self.heap.object_mut(ctor_proto) {
                    proto_obj.proto = Some(super_proto);
                }
                if let Some(ctor_fn) = self.heap.function_mut(ctor_id) {
                    ctor_fn.super_ctor = Some(super_id);
                    ctor_fn.super_native = None;
                }
                return Ok(());
            }
            Value::NativeFunc(native_id) if matches!(native_id, 90..=92 | 261) => native_id,
            other => {
                let Some(marker) = self.marked_constructor(other) else {
                    return Err(VmError::Type(
                        "extends target must be a constructor".to_owned(),
                    ));
                };
                if let Value::Obj(super_obj) = other {
                    let key = self.heap.intern("prototype");
                    if let Some((Value::Obj(super_proto), _)) = self.heap.get_prop(super_obj, key) {
                        let ctor_proto = self.heap.ensure_function_prototype(ctor_id);
                        if let Some(proto_obj) = self.heap.object_mut(ctor_proto) {
                            proto_obj.proto = Some(super_proto);
                        }
                    }
                }
                marker
            }
        };
        if let Some(ctor_fn) = self.heap.function_mut(ctor_id) {
            ctor_fn.super_ctor = None;
            ctor_fn.super_native = Some(super_native);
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
        let Some((super_ctor, super_native)) = frame
            .func_id
            .and_then(|fid| self.heap.function(fid))
            .map(|f| (f.super_ctor, f.super_native))
        else {
            return Err(VmError::Type(
                "super() has no parent constructor".to_owned(),
            ));
        };
        let begin = frame.base + arg_start as usize;
        let args = self.regs[begin..begin + arg_count as usize].to_vec();
        if let Some(native_id) = super_native {
            return self.exec_native_super(frame, native_id, &args, dst);
        }
        let Some(super_id) = super_ctor else {
            return Err(VmError::Type(
                "super() has no parent constructor".to_owned(),
            ));
        };
        self.push_func_frame(frame.base, dst, super_id, frame.this_val, &args)?;
        // ECMA-262 §9.2.2: a `super()` call keeps the derived constructor's
        // `new.target` instead of replacing it with the parent constructor.
        if let Some(callee_frame) = self.frames.last_mut() {
            callee_frame.new_target = frame.new_target;
        }
        Ok(())
    }

    pub(super) fn exec_super_call_spread(
        &mut self,
        frame: CallFrame,
        dst: u16,
        args_reg: u16,
    ) -> Result<(), VmError> {
        let Some((super_ctor, super_native)) = frame
            .func_id
            .and_then(|fid| self.heap.function(fid))
            .map(|f| (f.super_ctor, f.super_native))
        else {
            return Err(VmError::Type(
                "super() has no parent constructor".to_owned(),
            ));
        };
        let begin = frame.base + args_reg as usize;
        let args = match self.regs[begin] {
            Value::Obj(id) => self.heap.array_elements(id).map(<[Value]>::to_vec),
            _ => None,
        }
        .unwrap_or_default();
        if let Some(native_id) = super_native {
            return self.exec_native_super(frame, native_id, &args, dst);
        }
        let Some(super_id) = super_ctor else {
            return Err(VmError::Type(
                "super() has no parent constructor".to_owned(),
            ));
        };
        self.push_func_frame(frame.base, dst, super_id, frame.this_val, &args)?;
        if let Some(callee_frame) = self.frames.last_mut() {
            callee_frame.new_target = frame.new_target;
        }
        Ok(())
    }

    fn exec_native_super(
        &mut self,
        frame: CallFrame,
        native_id: u16,
        args: &[Value],
        dst: u16,
    ) -> Result<(), VmError> {
        let begin = self.regs.len();
        self.regs.extend_from_slice(args);
        let result = self.call_native(native_id, frame.this_val, begin, args.len());
        self.regs.truncate(begin);
        if let (Value::Obj(this_id), Value::Obj(src_id)) = (frame.this_val, result) {
            let keys = self.heap.enum_keys(src_id);
            let mut pairs = Vec::with_capacity(keys.len());
            for key in keys {
                if let Some(value) = self.heap.get_own_prop(src_id, key) {
                    pairs.push((key, value));
                }
            }
            for (key, value) in pairs {
                self.heap.set_prop(this_id, key, value);
            }
        }
        self.regs[frame.base + dst as usize] = frame.this_val;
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

    /// Host-side getter invocation for embedders outside the vm module
    /// (module export reads in `native_vm_runtime`).
    #[cfg(feature = "native-vm")]
    pub(crate) fn invoke_getter_for_host(&mut self, aid: AccessorId, this_val: Value) -> Value {
        let value = self.invoke_getter(aid, this_val);
        let _ = self.last_error.take();
        value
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
