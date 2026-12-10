//! Iterator protocol ops backing `for...of` (ECMA-262 §7.4.2–§7.4.6, §14.7.5.6).
//!
//! Split out of `exec_ops.rs`, which is over the AGENTS.md §4 size cap. An
//! iterator record is an internal heap object tagged by `__iter_kind`:
//! `0` drives a user iterator (`__iter_target` plus the cached
//! `__iter_next` method, §7.4.1), `1` walks one of the engine's built-in
//! indexables (`__iter_target` plus `__iter_index`).

use super::bytecode::Op;
use super::exec::Vm;
use super::token::VmError;
use super::value::{ObjId, Value};

const KIND_INDEXED: i32 = 1;

impl Vm {
    pub(super) fn exec_iter_op(&mut self, base: usize, op: Op) -> Result<(), VmError> {
        match op {
            Op::GetIterator { dst, src } => {
                let source = self.regs[base + src as usize];
                let record = self.get_iterator(source)?;
                self.regs[base + dst as usize] = record;
            }
            Op::IteratorNext { value, done, iter } => {
                let record = self.regs[base + iter as usize];
                let (step_value, step_done) = self.iterator_next(record)?;
                self.regs[base + value as usize] = step_value;
                self.regs[base + done as usize] = Value::Bool(step_done);
            }
            Op::IteratorClose { iter } => {
                let record = self.regs[base + iter as usize];
                self.iterator_close(record)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// `SpreadArray` driven by the standard iterator protocol so errors from
    /// `@@iterator`, `next()` and value reads propagate to the caller.
    pub(super) fn exec_spread_iter(
        &mut self,
        base: usize,
        dst: u16,
        src: u16,
    ) -> Result<(), VmError> {
        let source = self.regs[base + src as usize];
        let record = self.get_iterator(source)?;
        loop {
            let (value, done) = self.iterator_next(record)?;
            if done {
                break;
            }
            let target = self.regs[base + dst as usize];
            if let Value::Obj(id) = target
                && let Some(array) = self.heap.array_elements_mut(id)
            {
                array.push(value);
            }
        }
        Ok(())
    }

    /// `GetIterator(obj, sync)` (§7.4.2), returning an iterator record.
    ///
    /// Objects without `@@iterator` fall back to index iteration when they are
    /// array-like: the engine's DOM collections are platform objects that only
    /// expose `length` and indexed getters so far, and this keeps them
    /// iterable exactly as the previous length-based `for...of` did.
    fn get_iterator(&mut self, source: Value) -> Result<Value, VmError> {
        if matches!(source, Value::Undefined | Value::Null) {
            return Err(self.not_iterable(source));
        }
        let mut method = self.get_prop_value(source, "__megiIterator")?;
        if matches!(method, Value::Undefined | Value::Null) {
            method = self.get_prop_value(source, "__megiAsyncIterator")?;
        }
        if !matches!(method, Value::Undefined | Value::Null) {
            let iterator = self.call_value(method, source, "iterator method")?;
            if !matches!(iterator, Value::Obj(_)) {
                return Err(self.type_error("Iterator result is not an object"));
            }
            let next = self.get_prop_value(iterator, "next")?;
            if !is_callable(next) {
                return Err(self.type_error("Iterator next is not a function"));
            }
            return self.make_iterator_record(0, iterator, next, 0);
        }
        match source {
            Value::Str(_) => self.make_iterator_record(KIND_INDEXED, source, Value::Undefined, 0),
            Value::Obj(id) => {
                let length = self.heap.intern("length");
                if self.heap.array_elements(id).is_some()
                    || self.heap.get_prop(id, length).is_some()
                {
                    self.make_iterator_record(KIND_INDEXED, source, Value::Undefined, 0)
                } else {
                    Err(self.not_iterable(source))
                }
            }
            _ => Err(self.not_iterable(source)),
        }
    }

    fn make_iterator_record(
        &mut self,
        kind: i32,
        target: Value,
        next: Value,
        index: i32,
    ) -> Result<Value, VmError> {
        self.ensure_heap_budget()?;
        let id = self.heap.alloc_object(None);
        let kind_key = self.heap.intern("__iter_kind");
        self.heap.set_prop(id, kind_key, Value::Int(kind));
        let target_key = self.heap.intern("__iter_target");
        self.heap.set_prop(id, target_key, target);
        let next_key = self.heap.intern("__iter_next");
        self.heap.set_prop(id, next_key, next);
        let index_key = self.heap.intern("__iter_index");
        self.heap.set_prop(id, index_key, Value::Int(index));
        Ok(Value::Obj(id))
    }

    /// `IteratorNext` + `IteratorComplete`/`IteratorValue` (§7.4.4–§7.4.5).
    fn iterator_next(&mut self, record: Value) -> Result<(Value, bool), VmError> {
        let Value::Obj(id) = record else {
            return Err(self.type_error("Iterator record is not an object"));
        };
        if self.record_int(id, "__iter_kind") == KIND_INDEXED {
            let index = self.record_int(id, "__iter_index").max(0) as usize;
            let source = self.record_prop(id, "__iter_target");
            let (value, done) = self.indexed_step(source, index)?;
            let next_index = i32::try_from(index.saturating_add(1)).unwrap_or(i32::MAX);
            let index_key = self.heap.intern("__iter_index");
            self.heap.set_prop(id, index_key, Value::Int(next_index));
            return Ok((value, done));
        }
        let target = self.record_prop(id, "__iter_target");
        let next = self.record_prop(id, "__iter_next");
        let mut result = self.call_value(next, target, "next")?;
        if let (Value::Obj(id), true) = (
            result,
            matches!(result, Value::Obj(id) if self.heap.find_prop_name(id, "done").is_none()),
        ) && let Some(value) = self.heap.find_prop_name(id, "__value")
        {
            result = value;
        }
        let Value::Obj(result_id) = result else {
            return Err(self.type_error("Iterator result is not an object"));
        };
        let done = self
            .get_prop_value(Value::Obj(result_id), "done")?
            .to_bool(&self.heap);
        if done {
            Ok((Value::Undefined, true))
        } else {
            Ok((self.get_prop_value(result, "value")?, false))
        }
    }

    /// One step of the built-in index iterator over an array-like or string.
    fn indexed_step(&mut self, source: Value, index: usize) -> Result<(Value, bool), VmError> {
        match source {
            Value::Str(sid) => {
                let ch = self.heap.get_str(sid).chars().nth(index);
                match ch {
                    Some(ch) => {
                        let mut buf = [0_u8; 4];
                        let text = ch.encode_utf8(&mut buf);
                        Ok((Value::Str(self.heap.intern(text)), false))
                    }
                    None => Ok((Value::Undefined, true)),
                }
            }
            Value::Obj(id) => {
                let length = self.get_prop_value(source, "length")?.to_f64(&self.heap);
                // Stop on NaN (missing length) as well as on a finished walk.
                if !matches!(
                    (index as f64).partial_cmp(&length),
                    Some(std::cmp::Ordering::Less)
                ) {
                    return Ok((Value::Undefined, true));
                }
                let index_value = Value::Int(i32::try_from(index).unwrap_or(i32::MAX));
                let mut element = self.heap.get_index(id, index_value);
                if let Value::Accessor(aid) = element {
                    element = self.invoke_getter(aid, source);
                    if let Some(err) = self.last_error.take() {
                        return Err(err);
                    }
                }
                Ok((element, false))
            }
            _ => Ok((Value::Undefined, true)),
        }
    }

    /// `IteratorClose(iterator, normalCompletion)` (§7.4.6).
    fn iterator_close(&mut self, record: Value) -> Result<(), VmError> {
        let Value::Obj(id) = record else {
            return Ok(());
        };
        if self.record_int(id, "__iter_kind") == KIND_INDEXED {
            return Ok(());
        }
        let target = self.record_prop(id, "__iter_target");
        let method = self.get_prop_value(target, "return")?;
        match method {
            Value::Undefined | Value::Null => Ok(()),
            _ => {
                let result = self.call_value(method, target, "return")?;
                if matches!(result, Value::Obj(_)) {
                    Ok(())
                } else {
                    Err(self.type_error("Iterator result is not an object"))
                }
            }
        }
    }

    fn record_prop(&mut self, id: ObjId, name: &str) -> Value {
        let key = self.heap.intern(name);
        self.heap
            .get_prop(id, key)
            .map_or(Value::Undefined, |(value, _)| value)
    }

    fn record_int(&mut self, id: ObjId, name: &str) -> i32 {
        self.record_prop(id, name).to_i32(&self.heap)
    }

    /// Property read with accessor resolution, mirroring `exec_get_prop`.
    fn get_prop_value(&mut self, value: Value, name: &str) -> Result<Value, VmError> {
        let key = self.heap.intern(name);
        let found = match value {
            Value::Obj(id) => self.heap.get_prop(id, key),
            Value::Str(sid) => {
                if name == "length" {
                    return Ok(Value::Int(self.heap.get_str(sid).chars().count() as i32));
                }
                None
            }
            _ => None,
        };
        match found {
            Some((Value::Accessor(aid), _)) => {
                let resolved = self.invoke_getter(aid, value);
                if let Some(err) = self.last_error.take() {
                    return Err(err);
                }
                Ok(resolved)
            }
            Some((other, _)) => Ok(other),
            None => Ok(Value::Undefined),
        }
    }

    fn call_value(&mut self, callee: Value, this_val: Value, what: &str) -> Result<Value, VmError> {
        let result = match callee {
            Value::Func(func) => self.call_callback_with_this(func, this_val, Vec::new()),
            Value::NativeFunc(id) => self.call_native(id, this_val, 0, 0),
            _ => return Err(self.type_error(&format!("{what} is not a function"))),
        };
        if let Some(err) = self.last_error.take() {
            return Err(err);
        }
        Ok(result)
    }

    fn type_error(&mut self, message: &str) -> VmError {
        let message = Value::Str(self.heap.intern(message));
        let error = super::exec_collections::error_builtin(
            91,
            Value::Undefined,
            &[message],
            &mut self.heap,
        );
        VmError::Thrown(error)
    }

    fn not_iterable(&mut self, value: Value) -> VmError {
        let message = format!("{} is not iterable", value.format(&self.heap));
        self.type_error(&message)
    }
}

fn is_callable(value: Value) -> bool {
    matches!(value, Value::Func(_) | Value::NativeFunc(_))
}
