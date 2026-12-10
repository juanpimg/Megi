//! Grouped opcode arms extracted from `exec_op` (spread, optional chains,
//! array construction) to keep the dispatch file under the size cap.

use super::bytecode::Op;
use super::exec::{CallFrame, Vm};
use super::token::VmError;
use std::collections::HashSet;

use super::value::{StrId, Value};

impl Vm {
    pub(super) fn exec_op_spread_object(
        &mut self,
        frame: CallFrame,
        op: Op,
    ) -> Result<bool, VmError> {
        let base = frame.base;
        match op {
            Op::SpreadObject { dst, src } => {
                if let Value::Obj(target) = self.regs[base + dst as usize]
                    && let Value::Str(sid) = self.regs[base + src as usize]
                {
                    // CopyDataProperties over a string copies its code-unit
                    // indices ("0", "1", ...), ECMA-262 §12.2.1.
                    let text = self.heap.get_str(sid).to_owned();
                    for index in 0..text.encode_utf16().count() {
                        if let Some(unit) = super::exec_string::utf16_unit_string(&text, index) {
                            let key = self.heap.intern(&index.to_string());
                            let value = self.heap.intern(&unit);
                            self.heap.set_prop(target, key, Value::Str(value));
                        }
                    }
                } else if let Value::Obj(target) = self.regs[base + dst as usize]
                    && let Value::Obj(source) = self.regs[base + src as usize]
                {
                    // ECMA-262 §12.2.1: CopyDataProperties invokes getters
                    // while enumerating own properties.
                    let mut properties: Vec<(StrId, u32, Value)> = self
                        .heap
                        .object(source)
                        .map(|object| {
                            self.heap
                                .shape(object.shape)
                                .props
                                .iter()
                                .filter_map(|(&key, &slot)| {
                                    object
                                        .slots
                                        .get(slot as usize)
                                        .copied()
                                        .map(|value| (key, slot, value))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    // Array elements live outside shape props: copy them as
                    // index properties too (§12.2.1).
                    if let Some(elements) = self.heap.array_elements(source) {
                        let existing: HashSet<StrId> =
                            properties.iter().map(|(key, _, _)| *key).collect();
                        let elements = elements.to_vec();
                        for (index, element) in elements.into_iter().enumerate() {
                            let key = self.heap.intern(&index.to_string());
                            if !existing.contains(&key) {
                                properties.push((key, 0, element));
                            }
                        }
                    }
                    // ECMA-262 §20.1.3.2: integer indices first (ascending),
                    // then string keys, then symbol keys.
                    let mut properties: Vec<(u8, u64, u32, StrId, Value)> = properties
                        .into_iter()
                        .map(|(key, slot, value)| {
                            let text = self.heap.get_str(key).to_owned();
                            let (class, index) = if text.starts_with("\u{0}symbol:") {
                                (2, 0)
                            } else if let Ok(number) = text.parse::<u64>() {
                                (0, number)
                            } else {
                                (1, 0)
                            };
                            (class, index, slot, key, value)
                        })
                        .collect();
                    properties.sort_by_key(|item| (item.0, item.1, item.2));
                    for (_, _, _, key, value) in properties {
                        if !self.heap.is_enumerable(source, key) {
                            continue;
                        }
                        let value = if let Value::Accessor(accessor) = value {
                            let resolved = self.invoke_getter(accessor, Value::Obj(source));
                            if let Some(error) = self.last_error.take() {
                                return Err(error);
                            }
                            resolved
                        } else {
                            value
                        };
                        self.heap.set_prop(target, key, value);
                    }
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(super) fn exec_op_optional(&mut self, frame: CallFrame, op: Op) -> Result<bool, VmError> {
        let base = frame.base;
        match op {
            Op::OptionalGetProp {
                dst,
                obj,
                key,
                ic,
                guard,
            } => {
                if matches!(
                    self.regs[base + obj as usize],
                    Value::Null | Value::Undefined
                ) {
                    self.regs[base + dst as usize] = Value::Undefined;
                    if let Some(guard) = guard {
                        self.regs[base + guard as usize] = Value::Bool(true);
                    }
                } else {
                    self.exec_get_prop(frame, dst, obj, key, ic);
                }
            }
            Op::OptionalGetIndex {
                dst,
                obj,
                idx,
                guard,
            } => {
                if matches!(
                    self.regs[base + obj as usize],
                    Value::Null | Value::Undefined
                ) {
                    self.regs[base + dst as usize] = Value::Undefined;
                    if let Some(guard) = guard {
                        self.regs[base + guard as usize] = Value::Bool(true);
                    }
                } else {
                    self.exec_get_index(base, dst, obj, idx);
                }
            }
            Op::OptionalCall {
                dst,
                callee,
                this_reg,
                arg_start,
                arg_count,
                guard,
            } => {
                if matches!(
                    self.regs[base + callee as usize],
                    Value::Null | Value::Undefined
                ) {
                    self.regs[base + dst as usize] = Value::Undefined;
                    if let Some(guard) = guard {
                        self.regs[base + guard as usize] = Value::Bool(true);
                    }
                } else {
                    self.exec_call(base, dst, callee, this_reg, arg_start, arg_count)?;
                }
            }
            Op::GuardedCall {
                dst,
                callee,
                this_reg,
                arg_start,
                arg_count,
                guard,
            } => {
                if matches!(self.regs[base + guard as usize], Value::Bool(true)) {
                    self.regs[base + dst as usize] = Value::Undefined;
                } else {
                    self.exec_call(base, dst, callee, this_reg, arg_start, arg_count)?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(super) fn exec_op_array(&mut self, frame: CallFrame, op: Op) -> Result<bool, VmError> {
        let base = frame.base;
        match op {
            Op::AppendArray { dst, src } => {
                let source = self.regs[base + src as usize];
                let elements: Vec<Value> = match source {
                    Value::Obj(id) => self
                        .heap
                        .array_elements(id)
                        .map_or_else(Vec::new, |values| values.to_vec()),
                    _ => Vec::new(),
                };
                if let Value::Obj(id) = self.regs[base + dst as usize]
                    && let Some(array) = self.heap.array_elements_mut(id)
                {
                    array.extend(elements);
                }
            }
            Op::SpreadIter { dst, src } => {
                self.exec_spread_iter(base, dst, src)?;
            }
            Op::SpreadArray { dst, src } => {
                let source = self.regs[base + src as usize];
                let elements: Vec<Value> = match source {
                    Value::Obj(id) => {
                        let iterator_hook = self
                            .heap
                            .find_prop_name(id, "__megiIterator")
                            .and_then(|value| match value {
                                Value::Func(func) => Some(func),
                                _ => None,
                            });
                        if let Some(hook) = iterator_hook {
                            let iterator =
                                self.call_callback_with_this(hook, Value::Obj(id), Vec::new());
                            let mut collected = Vec::new();
                            if let Value::Obj(iterator_id) = iterator {
                                for _ in 0..10_000 {
                                    let next = self.heap.find_prop_name(iterator_id, "next");
                                    let Value::Func(next_func) = next.unwrap_or(Value::Undefined)
                                    else {
                                        break;
                                    };
                                    let step = self.call_callback_with_this(
                                        next_func,
                                        Value::Obj(iterator_id),
                                        Vec::new(),
                                    );
                                    let Value::Obj(step_id) = step else { break };
                                    let done = self
                                        .heap
                                        .find_prop_name(step_id, "done")
                                        .is_some_and(|value| value.to_bool(&self.heap));
                                    if done {
                                        break;
                                    }
                                    collected.push(
                                        self.heap
                                            .find_prop_name(step_id, "value")
                                            .unwrap_or(Value::Undefined),
                                    );
                                }
                            }
                            collected
                        } else {
                            self.heap
                                .array_elements(id)
                                .map_or_else(Vec::new, |values| values.to_vec())
                        }
                    }
                    Value::Str(sid) => {
                        let chars: Vec<char> = self.heap.get_str(sid).chars().collect();
                        chars
                            .into_iter()
                            .map(|ch| Value::Str(self.heap.intern(&ch.to_string())))
                            .collect()
                    }
                    _ => Vec::new(),
                };
                if let Value::Obj(id) = self.regs[base + dst as usize]
                    && let Some(array) = self.heap.array_elements_mut(id)
                {
                    array.extend(elements);
                }
            }
            Op::NewArray { dst, start, count } => {
                self.ensure_heap_budget()?;
                let begin = base + start as usize;
                let elems = self.regs[begin..begin + count as usize].to_vec();
                let id = self.heap.alloc_array(elems);
                let proto_key = self.heap.intern("__MegiArrayProto");
                if let Some((Value::Obj(proto), _)) = self.heap.get_prop(self.global_obj, proto_key)
                {
                    self.heap.set_proto(id, proto);
                }
                self.regs[base + dst as usize] = Value::Obj(id);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
