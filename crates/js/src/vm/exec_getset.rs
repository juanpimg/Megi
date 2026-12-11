//! Inline-cached property/index accessors for the VM dispatch loop.

use super::bytecode::UNINIT_SHAPE;
use super::exec::{CallFrame, Vm};
use super::value::{StrId, Value};

impl Vm {
    pub(super) fn exec_get_index(&mut self, base: usize, dst: u16, obj: u16, idx: u16) {
        let val = match self.regs[base + obj as usize] {
            Value::Obj(id) => {
                let i = self.regs[base + idx as usize];
                self.heap.get_index(id, i)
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
            self.regs[popped.ret_dst as usize] = ret_val;
        } else {
            self.regs.truncate(popped.base);
            let caller_base = self.frames.last().expect("caller").base;
            self.regs[caller_base + popped.ret_dst as usize] = ret_val;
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
                } else if self.heap.is_byte_backed(obj_id)
                    && let Some(id) =
                        super::exec_typed_array::typed_array_method(&self.heap.get_str(key))
                {
                    Value::NativeFunc(id)
                } else if self.heap.get_str(key) == "buffer"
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
                } else if self.heap.get_str(key) == "toString"
                    && self.heap.find_prop_name(obj_id, "__megiSymbol").is_some()
                {
                    Value::NativeFunc(521)
                } else if self.heap.get_str(key) == "toString"
                    && self.heap.find_prop_name(obj_id, "__megiDate").is_some()
                {
                    Value::NativeFunc(528)
                } else if self.heap.get_str(key) == "toString"
                    && self.heap.own_prop_count(obj_id) == 0
                {
                    Value::NativeFunc(529)
                } else if self.heap.get_str(key) == "hasOwnProperty" {
                    Value::NativeFunc(517)
                } else {
                    self.stats.ic_misses += 1;
                    Value::Undefined
                }
            }
            Value::NativeFunc(101) => self.promise_ctor_prop(key),
            Value::NativeFunc(fid) => self.native_func_prop(fid, key),
            Value::Str(sid) => match &*self.heap.get_str(key) {
                "length" => Value::Int(self.heap.get_units(sid).len() as i32),
                "charAt" => Value::NativeFunc(20),
                "slice" => Value::NativeFunc(21),
                "indexOf" => Value::NativeFunc(22),
                "lastIndexOf" => Value::NativeFunc(1083),
                "toUpperCase" => Value::NativeFunc(23),
                "toLowerCase" => Value::NativeFunc(24),
                "trim" => Value::NativeFunc(25),
                "includes" => Value::NativeFunc(26),
                "split" => Value::NativeFunc(27),
                "charCodeAt" => Value::NativeFunc(40),
                "substring" => Value::NativeFunc(41),
                "startsWith" => Value::NativeFunc(42),
                "endsWith" => Value::NativeFunc(43),
                "padStart" => Value::NativeFunc(44),
                "replace" => Value::NativeFunc(45),
                "match" => Value::NativeFunc(607),
                "trimStart" => Value::NativeFunc(112),
                "trimEnd" => Value::NativeFunc(113),
                "repeat" => Value::NativeFunc(114),
                "at" => Value::NativeFunc(116),
                "padEnd" => Value::NativeFunc(115),
                "valueOf" => Value::NativeFunc(643),
                _ => Value::Undefined,
            },
            Value::Int(_) | Value::Num(_) => match &*self.heap.get_str(key) {
                "toString" => Value::NativeFunc(639),
                "toFixed" => Value::NativeFunc(640),
                "toPrecision" => Value::NativeFunc(641),
                "toExponential" => Value::NativeFunc(642),
                "valueOf" => Value::NativeFunc(643),
                _ => Value::Undefined,
            },
            Value::Bool(_) => match &*self.heap.get_str(key) {
                "toString" => Value::NativeFunc(639),
                "valueOf" => Value::NativeFunc(643),
                _ => Value::Undefined,
            },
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
            if self.heap.is_immutable(obj_id, key) {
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
