//! Inline-cached property/index accessors for the VM dispatch loop.

use super::bytecode::UNINIT_SHAPE;
use super::dom_host_state::node_from;
use super::exec::{CallFrame, Vm};
use super::value::{FuncId, ObjId, StrId, Value};

impl Vm {
    /// CSSStyleDeclaration dynamic routing: objects marked
    /// `__megiStyleDecl` resolve misses (and arbitrary dashed/camelCase
    /// names) through the style attribute instead of a plain property.
    pub(super) fn style_decl_node(&self, obj: ObjId) -> Option<megi_core::NodeId> {
        if !matches!(
            self.heap.find_prop_name(obj, "__megiStyleDecl"),
            Some(Value::Bool(true))
        ) {
            return None;
        }
        node_from(Value::Obj(obj), &self.heap)
    }

    pub(super) fn style_dynamic_get(&mut self, obj: ObjId, name: &str) -> Option<Value> {
        let nid = self.style_decl_node(obj)?;
        let (_state, document) = self.dom_state.clone()?;
        super::dom_style::style_dynamic_get(&document, &mut self.heap, nid, name)
    }

    pub(super) fn dataset_object_node(&self, obj: ObjId) -> Option<megi_core::NodeId> {
        if !matches!(
            self.heap.find_prop_name(obj, "__megiDataset"),
            Some(Value::Bool(true))
        ) {
            return None;
        }
        node_from(Value::Obj(obj), &self.heap)
    }

    pub(super) fn dataset_dynamic_get(&mut self, obj: ObjId, name: &str) -> Option<Value> {
        let nid = self.dataset_object_node(obj)?;
        let (_state, document) = self.dom_state.clone()?;
        super::dom_style::dataset_dynamic_get(&document, &mut self.heap, nid, name)
    }

    pub(super) fn exec_get_index(&mut self, base: usize, dst: u16, obj: u16, idx: u16) {
        let val = match self.regs[base + obj as usize] {
            Value::Obj(id) => {
                let i = self.regs[base + idx as usize];
                match self.heap.get_index(id, i) {
                    Value::Accessor(aid) => self.invoke_getter(aid, Value::Obj(id)),
                    Value::Undefined => {
                        let key = self.heap.index_key(i);
                        let name = self.heap.get_str(key);
                        self.style_dynamic_get(id, &name)
                            .or_else(|| self.dataset_dynamic_get(id, &name))
                            .unwrap_or(Value::Undefined)
                    }
                    other => other,
                }
            }
            Value::Func(func_id) => {
                // Functions are objects: `fn[key]` reads prototype/name/props.
                let i = self.regs[base + idx as usize];
                let key = self.heap.index_key(i);
                self.exec_get_func_prop(func_id, key)
            }
            Value::Str(sid) => {
                let i = self.regs[base + idx as usize].to_f64(&self.heap) as usize;
                let unit = self.heap.get_units(sid).get(i).copied();
                match unit {
                    Some(unit) => Value::Str(self.heap.intern_units(&[unit])),
                    None => Value::Undefined,
                }
            }
            _ => Value::Undefined,
        };
        self.regs[base + dst as usize] = val;
    }

    pub(super) fn exec_return(&mut self, base: usize, reg: u16) {
        let mut ret_val = self.regs[base + reg as usize];
        let popped = self.frames.pop().expect("frame");
        if let Some(obj) = popped.construct_obj
            && !matches!(ret_val, Value::Obj(_))
        {
            ret_val = Value::Obj(obj);
        }
        self.try_stack.truncate(popped.try_depth);
        if self.frames.is_empty() {
            // call_callback invokes functions from the top level with a ret_dst
            // pointing at its scratch register; the program frame uses 0.
            self.regs[popped.ret_dst] = ret_val;
        } else {
            self.regs.truncate(popped.base);
            let caller_base = self.frames.last().expect("caller").base;
            self.regs[caller_base + popped.ret_dst] = ret_val;
        }
    }

    pub(super) fn exec_get_prop(
        &mut self,
        frame: CallFrame,
        dst: u16,
        obj: u16,
        key: StrId,
        ic_idx: u16,
    ) {
        let base = frame.base;
        let val = match self.regs[base + obj as usize] {
            Value::Obj(obj_id) => {
                let ic = self.heap.chunk(frame.chunk).expect("chunk").ic_slots[ic_idx as usize];
                if ic.shape != UNINIT_SHAPE
                    && let Some(o) = self.heap.object(obj_id)
                    && o.shape == ic.shape
                    && let Some(&cached) = o.slots.get(ic.slot as usize)
                {
                    self.stats.ic_hits += 1;
                    self.regs[base + dst as usize] = cached;
                    return;
                }
                if self.heap.array_elements(obj_id).is_some()
                    && let Some(id) = super::exec_array::array_method(&self.heap.get_str(key))
                {
                    Value::NativeFunc(id)
                } else if self
                    .heap
                    .object(obj_id)
                    .is_some_and(|o| o.bytes_kind == super::typed_data::KIND_DATA_VIEW)
                    && let Some(id) =
                        super::exec_data_view::data_view_method(&self.heap.get_str(key))
                {
                    Value::NativeFunc(id)
                } else if self.heap.is_byte_backed(obj_id)
                    && let Some(id) =
                        super::exec_typed_array::typed_array_method(&self.heap.get_str(key))
                {
                    Value::NativeFunc(id)
                } else if self.heap.str_eq_ascii(key, "buffer")
                    && let Some(kind) = self.heap.object(obj_id).map(|o| o.bytes_kind)
                    && kind != super::typed_data::KIND_ARRAY_BUFFER
                    && let Some((root, _, _)) = self.heap.byte_view(obj_id)
                {
                    // TypedArray.prototype.buffer (ECMA-262 §23.2.3.2): the
                    // ArrayBuffer this view was created over.
                    Value::Obj(root)
                } else if let Some((found, cache_info)) = self.heap.get_prop(obj_id, key) {
                    self.stats.ic_misses += 1;
                    if let Value::Accessor(aid) = found {
                        let resolved = self.invoke_getter(aid, Value::Obj(obj_id));
                        self.regs[base + dst as usize] = resolved;
                        return;
                    }
                    if let Some((shape, slot)) = cache_info
                        && let Some(chunk) = self.heap.chunk_mut(frame.chunk)
                    {
                        chunk.ic_slots[ic_idx as usize].shape = shape;
                        chunk.ic_slots[ic_idx as usize].slot = slot;
                    }
                    found
                } else if self.heap.str_eq_ascii(key, "toString")
                    && self.heap.find_prop_name(obj_id, "__megiSymbol").is_some()
                {
                    Value::NativeFunc(521)
                } else if self.heap.str_eq_ascii(key, "toString")
                    && self.heap.find_prop_name(obj_id, "__megiDate").is_some()
                {
                    Value::NativeFunc(528)
                } else if self.heap.str_eq_ascii(key, "toString")
                    && self.heap.own_prop_count(obj_id) == 0
                {
                    Value::NativeFunc(529)
                } else if self.heap.str_eq_ascii(key, "hasOwnProperty") {
                    Value::NativeFunc(517)
                } else if let Some(found) = {
                    let name = self.heap.get_str(key);
                    self.style_dynamic_get(obj_id, &name)
                } {
                    self.stats.ic_misses += 1;
                    found
                } else if let Some(found) = {
                    let name = self.heap.get_str(key);
                    self.dataset_dynamic_get(obj_id, &name)
                } {
                    self.stats.ic_misses += 1;
                    found
                } else {
                    self.stats.ic_misses += 1;
                    Value::Undefined
                }
            }
            Value::NativeFunc(101) => self.promise_ctor_prop(key),
            Value::NativeFunc(fid) => self.native_func_prop(fid, key),
            Value::Str(sid) => {
                if self.heap.str_eq_ascii(key, "length") {
                    Value::Int(self.heap.get_units(sid).len() as i32)
                } else if self.heap.str_eq_ascii(key, "charAt") {
                    Value::NativeFunc(20)
                } else if self.heap.str_eq_ascii(key, "slice") {
                    Value::NativeFunc(21)
                } else if self.heap.str_eq_ascii(key, "indexOf") {
                    Value::NativeFunc(22)
                } else if self.heap.str_eq_ascii(key, "lastIndexOf") {
                    Value::NativeFunc(1083)
                } else if self.heap.str_eq_ascii(key, "toUpperCase") {
                    Value::NativeFunc(23)
                } else if self.heap.str_eq_ascii(key, "toLowerCase") {
                    Value::NativeFunc(24)
                } else if self.heap.str_eq_ascii(key, "trim") {
                    Value::NativeFunc(25)
                } else if self.heap.str_eq_ascii(key, "includes") {
                    Value::NativeFunc(26)
                } else if self.heap.str_eq_ascii(key, "split") {
                    Value::NativeFunc(27)
                } else if self.heap.str_eq_ascii(key, "charCodeAt") {
                    Value::NativeFunc(40)
                } else if self.heap.str_eq_ascii(key, "substring") {
                    Value::NativeFunc(41)
                } else if self.heap.str_eq_ascii(key, "substr") {
                    Value::NativeFunc(1213)
                } else if self.heap.str_eq_ascii(key, "startsWith") {
                    Value::NativeFunc(42)
                } else if self.heap.str_eq_ascii(key, "endsWith") {
                    Value::NativeFunc(43)
                } else if self.heap.str_eq_ascii(key, "padStart") {
                    Value::NativeFunc(44)
                } else if self.heap.str_eq_ascii(key, "replace") {
                    Value::NativeFunc(45)
                } else if self.heap.str_eq_ascii(key, "match") {
                    Value::NativeFunc(607)
                } else if self.heap.str_eq_ascii(key, "trimStart") {
                    Value::NativeFunc(112)
                } else if self.heap.str_eq_ascii(key, "trimEnd") {
                    Value::NativeFunc(113)
                } else if self.heap.str_eq_ascii(key, "repeat") {
                    Value::NativeFunc(114)
                } else if self.heap.str_eq_ascii(key, "at") {
                    Value::NativeFunc(116)
                } else if self.heap.str_eq_ascii(key, "padEnd") {
                    Value::NativeFunc(115)
                } else if self.heap.str_eq_ascii(key, "valueOf")
                    || self.heap.str_eq_ascii(key, "toString")
                {
                    Value::NativeFunc(643)
                } else {
                    Value::Undefined
                }
            }
            Value::Int(_) | Value::Num(_) => {
                if self.heap.str_eq_ascii(key, "toString") {
                    Value::NativeFunc(639)
                } else if self.heap.str_eq_ascii(key, "toLocaleString") {
                    Value::NativeFunc(1104)
                } else if self.heap.str_eq_ascii(key, "toFixed") {
                    Value::NativeFunc(640)
                } else if self.heap.str_eq_ascii(key, "toPrecision") {
                    Value::NativeFunc(641)
                } else if self.heap.str_eq_ascii(key, "toExponential") {
                    Value::NativeFunc(642)
                } else if self.heap.str_eq_ascii(key, "valueOf") {
                    Value::NativeFunc(643)
                } else {
                    Value::Undefined
                }
            }
            Value::Bool(_) => {
                if self.heap.str_eq_ascii(key, "toString") {
                    Value::NativeFunc(639)
                } else if self.heap.str_eq_ascii(key, "valueOf") {
                    Value::NativeFunc(643)
                } else {
                    Value::Undefined
                }
            }
            Value::Func(fid) => self.exec_get_func_prop(fid, key),
            _ => Value::Undefined,
        };
        self.regs[base + dst as usize] = val;
    }

    pub(super) fn exec_set_prop(
        &mut self,
        frame: CallFrame,
        obj: u16,
        key: StrId,
        val: u16,
        ic_idx: u16,
    ) {
        let base = frame.base;
        let v = self.regs[base + val as usize];
        if let Value::Func(fid) = self.regs[base + obj as usize] {
            self.exec_set_func_prop(fid, key, v);
            return;
        }
        if let Value::Obj(obj_id) = self.regs[base + obj as usize] {
            // WebIDL read-only attributes: JS assignment is silently ignored
            // (Rust-side internal updates use `heap.set_prop` directly).
            if self.heap.is_frozen(obj_id) || self.heap.is_immutable(obj_id, key) {
                return;
            }
            let ic = self.heap.chunk(frame.chunk).expect("chunk").ic_slots[ic_idx as usize];
            if ic.shape != UNINIT_SHAPE
                && let Some(o) = self.heap.object_mut(obj_id)
                && o.shape == ic.shape
                && let Some(slot_ref) = o.slots.get_mut(ic.slot as usize)
            {
                *slot_ref = v;
                self.stats.ic_hits += 1;
                return;
            }
            self.stats.ic_misses += 1;
            if let Some((Value::Accessor(aid), _)) = self.heap.get_prop(obj_id, key) {
                self.invoke_setter(aid, Value::Obj(obj_id), v);
                return;
            }
            if self.style_decl_node(obj_id).is_some()
                && let Some((_state, document)) = self.dom_state.clone()
                && let Some(nid) = self.style_decl_node(obj_id)
            {
                let name = self.heap.get_str(key);
                let text = v.format(&self.heap);
                if super::dom_style::style_dynamic_set(&document, nid, &name, &text) {
                    return;
                }
            }
            if let Some(nid) = self.dataset_object_node(obj_id)
                && let Some((_state, document)) = self.dom_state.clone()
            {
                let name = self.heap.get_str(key);
                let text = v.format(&self.heap);
                if super::dom_style::dataset_dynamic_set(&document, nid, &name, &text) {
                    let stored = Value::Str(self.heap.intern(&text));
                    let (shape, slot) = self.heap.set_prop(obj_id, key, stored);
                    if let Some(chunk) = self.heap.chunk_mut(frame.chunk) {
                        chunk.ic_slots[ic_idx as usize].shape = shape;
                        chunk.ic_slots[ic_idx as usize].slot = slot;
                    }
                    return;
                }
            }
            let (shape, slot) = self.heap.set_prop(obj_id, key, v);
            if let Some(chunk) = self.heap.chunk_mut(frame.chunk) {
                chunk.ic_slots[ic_idx as usize].shape = shape;
                chunk.ic_slots[ic_idx as usize].slot = slot;
            }
        }
    }

    /// Arithmetic with a compile-time integer operand (no register read or
    /// constant-pool lookup for the right-hand side).
    pub(super) fn num_imm(
        &mut self,
        base: usize,
        dst: u16,
        lhs: u16,
        rhs: i32,
        f: fn(f64, f64) -> f64,
    ) {
        let a = self.regs[base + lhs as usize].to_f64(&self.heap);
        self.regs[base + dst as usize] = Value::from_f64(f(a, rhs as f64));
    }

    /// Comparison against a compile-time integer operand.
    pub(super) fn cmp_imm(
        &mut self,
        base: usize,
        dst: u16,
        lhs: u16,
        rhs: i32,
        f: fn(f64, f64) -> bool,
    ) {
        let a = self.regs[base + lhs as usize].to_f64(&self.heap);
        self.regs[base + dst as usize] = Value::Bool(f(a, rhs as f64));
    }
}

impl Vm {
    /// Property lookup for function values, including `__proto__` and the
    /// builtin `prototype`/`name`/`call`/`apply`/`bind` properties.
    pub(super) fn exec_get_func_prop(&mut self, func_id: FuncId, key: StrId) -> Value {
        // Name dispatch without allocating the decoded key string.
        if self.heap.str_eq_ascii(key, "__proto__") {
            if let Some(super_id) = self.heap.function(func_id).and_then(|f| f.super_ctor) {
                return Value::Func(super_id);
            }
            return self
                .heap
                .function_proto
                .map_or(Value::Undefined, Value::Obj);
        }
        if self.heap.str_eq_ascii(key, "prototype") {
            return Value::Obj(self.heap.ensure_function_prototype(func_id));
        }
        if self.heap.str_eq_ascii(key, "name") {
            return self
                .heap
                .function(func_id)
                .and_then(|func| func.name)
                .map_or(Value::Undefined, Value::Str);
        }
        if self.heap.str_eq_ascii(key, "call") {
            return Value::NativeFunc(200);
        }
        if self.heap.str_eq_ascii(key, "apply") {
            return Value::NativeFunc(201);
        }
        if self.heap.str_eq_ascii(key, "bind") {
            return Value::NativeFunc(202);
        }
        let mut cur = Some(func_id);
        while let Some(fid) = cur {
            let (props, super_ctor) = match self.heap.function(fid) {
                Some(function) => (function.props, function.super_ctor),
                None => break,
            };
            if let Some(props) = props
                && let Some((val, _)) = self.heap.get_prop(props, key)
            {
                return match val {
                    Value::Accessor(aid) => self.invoke_getter(aid, Value::Func(func_id)),
                    other => other,
                };
            }
            cur = super_ctor;
        }
        if self.heap.str_eq_ascii(key, "toString") {
            Value::NativeFunc(523)
        } else {
            Value::Undefined
        }
    }

    pub(super) fn exec_set_func_prop(&mut self, func_id: FuncId, key: StrId, val: Value) {
        if self.heap.str_eq_ascii(key, "__proto__") {
            match val {
                Value::Func(super_id) => {
                    if let Some(func) = self.heap.function_mut(func_id) {
                        func.super_ctor = Some(super_id);
                    }
                }
                Value::Null => {
                    if let Some(func) = self.heap.function_mut(func_id) {
                        func.super_ctor = None;
                    }
                }
                _ => {}
            }
            return;
        }
        if self.heap.str_eq_ascii(key, "prototype") {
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
}
