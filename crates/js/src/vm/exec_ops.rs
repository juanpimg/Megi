//! Bytecode dispatch, inline-cached property access, and function calls for [`Vm`].

use super::bytecode::{ImmCmp, Op, UNINIT_SHAPE};
use super::exec::{CallFrame, TryHandler, Vm};
use super::token::VmError;
use super::value::{StrId, Value};

impl Vm {
    pub(super) fn exec_op(&mut self, frame: CallFrame, op: Op) -> Result<(), VmError> {
        let base = frame.base;
        match op {
            Op::LoadConst { dst, idx } => {
                let val = self.heap.chunk(frame.chunk).expect("chunk").constants[idx as usize];
                self.regs[base + dst as usize] = val;
            }
            Op::LoadInt { dst, val } => self.regs[base + dst as usize] = Value::Int(val),
            Op::LoadUndef(dst) => self.regs[base + dst as usize] = Value::Undefined,
            Op::LoadNull(dst) => self.regs[base + dst as usize] = Value::Null,
            Op::LoadBool { dst, val } => self.regs[base + dst as usize] = Value::Bool(val),
            Op::Move { dst, src } => {
                self.regs[base + dst as usize] = self.regs[base + src as usize];
            }
            Op::LoadThis(dst) => self.regs[base + dst as usize] = frame.this_val,
            Op::LoadNewTarget(dst) => self.regs[base + dst as usize] = frame.new_target,
            Op::GetGlobal { dst, name } => self.exec_get_var(frame, dst, name),
            Op::GetGlobalStrict { dst, name } => self.exec_get_var_strict(frame, dst, name)?,
            Op::SetGlobal { name, src } => self.exec_set_var(frame, name, src),
            Op::Add { dst, lhs, rhs } => {
                let a = self.regs[base + lhs as usize];
                let b = self.regs[base + rhs as usize];
                let value = self.eval_add(a, b)?;
                self.set_reg(base + dst as usize, value);
            }
            Op::AddLocalImm { slot, dst, val } => {
                let a = self.regs[base + slot as usize];
                let result = self.eval_add(a, Value::Int(val))?;
                self.set_reg(base + dst as usize, result);
                self.set_reg(base + slot as usize, result);
            }
            Op::AddLocalLocal {
                slot,
                dst,
                lhs,
                rhs,
            } => {
                let a = self.regs[base + lhs as usize];
                let b = self.regs[base + rhs as usize];
                let result = self.eval_add(a, b)?;
                self.set_reg(base + dst as usize, result);
                self.set_reg(base + slot as usize, result);
            }
            Op::SubLocalLocal {
                slot,
                dst,
                lhs,
                rhs,
            } => {
                let a = self.regs[base + lhs as usize].to_f64(&self.heap);
                let b = self.regs[base + rhs as usize].to_f64(&self.heap);
                let result = Value::from_f64(a - b);
                self.set_reg(base + dst as usize, result);
                self.set_reg(base + slot as usize, result);
            }
            Op::MulLocalLocal {
                slot,
                dst,
                lhs,
                rhs,
            } => {
                let a = self.regs[base + lhs as usize].to_f64(&self.heap);
                let b = self.regs[base + rhs as usize].to_f64(&self.heap);
                let result = Value::from_f64(a * b);
                self.set_reg(base + dst as usize, result);
                self.set_reg(base + slot as usize, result);
            }
            Op::SubLocalImm { slot, dst, val } => {
                let a = self.regs[base + slot as usize].to_f64(&self.heap);
                let result = Value::from_f64(a - val as f64);
                self.set_reg(base + dst as usize, result);
                self.set_reg(base + slot as usize, result);
            }
            Op::MulLocalImm { slot, dst, val } => {
                let a = self.regs[base + slot as usize].to_f64(&self.heap);
                let result = Value::from_f64(a * val as f64);
                self.set_reg(base + dst as usize, result);
                self.set_reg(base + slot as usize, result);
            }
            Op::AddImm { dst, lhs, val } => {
                let a = self.regs[base + lhs as usize];
                let value = self.eval_add(a, Value::Int(val))?;
                self.set_reg(base + dst as usize, value);
            }
            Op::SubImm { dst, lhs, val } => {
                self.num_imm(base, dst, lhs, val, |a, b| a - b);
            }
            Op::MulImm { dst, lhs, val } => {
                self.num_imm(base, dst, lhs, val, |a, b| a * b);
            }
            Op::Sub { dst, lhs, rhs } => self.num_bin(base, dst, lhs, rhs, |a, b| a - b),
            Op::Mul { dst, lhs, rhs } => self.num_bin(base, dst, lhs, rhs, |a, b| a * b),
            Op::Div { dst, lhs, rhs } => self.num_bin(base, dst, lhs, rhs, |a, b| a / b),
            Op::Mod { dst, lhs, rhs } => self.num_bin(base, dst, lhs, rhs, |a, b| a % b),
            Op::Pow { dst, lhs, rhs } => self.num_bin(base, dst, lhs, rhs, f64::powf),
            Op::BitAnd { dst, lhs, rhs } => self.bit_bin(base, dst, lhs, rhs, |a, b| a & b),
            Op::BitOr { dst, lhs, rhs } => self.bit_bin(base, dst, lhs, rhs, |a, b| a | b),
            Op::BitXor { dst, lhs, rhs } => self.bit_bin(base, dst, lhs, rhs, |a, b| a ^ b),
            Op::Shl { dst, lhs, rhs } => {
                self.bit_bin(base, dst, lhs, rhs, |a, b| a.wrapping_shl(b as u32 & 31));
            }
            Op::Shr { dst, lhs, rhs } => {
                self.bit_bin(base, dst, lhs, rhs, |a, b| a.wrapping_shr(b as u32 & 31));
            }
            Op::Ushr { dst, lhs, rhs } => {
                let a = self.regs[base + lhs as usize].to_i32(&self.heap) as u32;
                let b = self.regs[base + rhs as usize].to_i32(&self.heap) as u32 & 31;
                self.regs[base + dst as usize] = Value::from_f64(f64::from(a >> b));
            }
            Op::Eq { dst, lhs, rhs } => {
                let a = self.regs[base + lhs as usize];
                let b = self.regs[base + rhs as usize];
                self.regs[base + dst as usize] = Value::Bool(self.abstract_eq(a, b));
            }
            Op::StrictEq { dst, lhs, rhs } => {
                let a = self.regs[base + lhs as usize];
                let b = self.regs[base + rhs as usize];
                let bigint = |value: Value| match value {
                    Value::Obj(id) if self.heap.find_prop_name(id, "__megiBigInt").is_some() => {
                        Some(
                            self.heap
                                .find_prop_name(id, "__bigintValue")
                                .map(|v| v.format(&self.heap))
                                .unwrap_or_else(|| "0".to_owned()),
                        )
                    }
                    _ => None,
                };
                let equal = match (bigint(a), bigint(b)) {
                    (Some(x), Some(y)) => x == y,
                    (Some(_), None) | (None, Some(_)) => false,
                    _ => a.strict_eq(b),
                };
                self.regs[base + dst as usize] = Value::Bool(equal);
            }
            Op::Ne { dst, lhs, rhs } => {
                let a = self.regs[base + lhs as usize];
                let b = self.regs[base + rhs as usize];
                self.regs[base + dst as usize] = Value::Bool(!self.abstract_eq(a, b));
            }
            Op::StrictNe { dst, lhs, rhs } => {
                let a = self.regs[base + lhs as usize];
                let b = self.regs[base + rhs as usize];
                self.regs[base + dst as usize] = Value::Bool(!a.strict_eq(b));
            }
            Op::Lt { dst, lhs, rhs } => self.cmp_bin(base, dst, lhs, rhs, |a, b| a < b),
            Op::Le { dst, lhs, rhs } => self.cmp_bin(base, dst, lhs, rhs, |a, b| a <= b),
            Op::Gt { dst, lhs, rhs } => self.cmp_bin(base, dst, lhs, rhs, |a, b| a > b),
            Op::Ge { dst, lhs, rhs } => self.cmp_bin(base, dst, lhs, rhs, |a, b| a >= b),
            Op::LtImm { dst, lhs, val } => self.cmp_imm(base, dst, lhs, val, |a, b| a < b),
            Op::LeImm { dst, lhs, val } => self.cmp_imm(base, dst, lhs, val, |a, b| a <= b),
            Op::GtImm { dst, lhs, val } => self.cmp_imm(base, dst, lhs, val, |a, b| a > b),
            Op::GeImm { dst, lhs, val } => self.cmp_imm(base, dst, lhs, val, |a, b| a >= b),
            Op::Neg { dst, src } => {
                let value = self.regs[base + src as usize];
                if let Value::Obj(id) = value
                    && self.heap.find_prop_name(id, "__megiBigInt").is_some()
                {
                    let current = self
                        .heap
                        .find_prop_name(id, "__bigintValue")
                        .map(|v| v.format(&self.heap))
                        .unwrap_or_else(|| "0".to_owned());
                    let magnitude = current.trim_start_matches('-');
                    let negated_text = if magnitude == "0" {
                        "0".to_owned()
                    } else {
                        format!("-{magnitude}")
                    };
                    let negated = Value::Str(self.heap.intern(&negated_text));
                    self.regs[base + dst as usize] = self.construct_builtin(259, &[negated]);
                } else {
                    let n = -value.to_f64(&self.heap);
                    self.regs[base + dst as usize] = Value::from_f64(n);
                }
            }
            Op::Pos { dst, src } => {
                let n = self.regs[base + src as usize].to_f64(&self.heap);
                self.regs[base + dst as usize] = Value::from_f64(n);
            }
            Op::Not { dst, src } => {
                let b = !self.regs[base + src as usize].to_bool(&self.heap);
                self.regs[base + dst as usize] = Value::Bool(b);
            }
            Op::BitNot { dst, src } => {
                let n = !self.regs[base + src as usize].to_i32(&self.heap);
                self.regs[base + dst as usize] = Value::Int(n);
            }
            Op::TypeOf { dst, src } => {
                let s = self.typeof_value(self.regs[base + src as usize]);
                let id = self.heap.intern(s);
                self.regs[base + dst as usize] = Value::Str(id);
            }
            Op::Jump(target) => self.frames.last_mut().expect("frame").pc = target,
            Op::JumpIfFalseImm {
                lhs,
                val,
                cmp,
                target,
            } => {
                let a = self.regs[base + lhs as usize].to_f64(&self.heap);
                let b = val as f64;
                let truth = match cmp {
                    ImmCmp::Lt => a < b,
                    ImmCmp::Le => a <= b,
                    ImmCmp::Gt => a > b,
                    ImmCmp::Ge => a >= b,
                };
                if !truth {
                    self.frames.last_mut().expect("frame").pc = target;
                }
            }
            Op::JumpIfFalse { cond, target } => {
                if !self.regs[base + cond as usize].to_bool(&self.heap) {
                    self.frames.last_mut().expect("frame").pc = target;
                }
            }
            Op::JumpIfTrue { cond, target } => {
                if self.regs[base + cond as usize].to_bool(&self.heap) {
                    self.frames.last_mut().expect("frame").pc = target;
                }
            }
            Op::JumpIfNullish { cond, target } => {
                if matches!(
                    self.regs[base + cond as usize],
                    Value::Null | Value::Undefined
                ) {
                    self.frames.last_mut().expect("frame").pc = target;
                }
            }
            Op::NewObject(dst) => {
                self.ensure_heap_budget()?;
                let id = self.heap.alloc_object(None);
                self.regs[base + dst as usize] = Value::Obj(id);
            }
            Op::SetAccessor {
                obj,
                key,
                src,
                is_get,
            } => {
                let Value::Func(func) = self.regs[base + src as usize] else {
                    return Err(super::VmError::Type("invalid accessor".to_owned()));
                };
                if let Value::Obj(id) = self.regs[base + obj as usize] {
                    let accessor_id = match self.heap.get_prop(id, key) {
                        Some((Value::Accessor(accessor_id), _)) => accessor_id,
                        _ => self.heap.alloc_accessor(super::value::Accessor {
                            get: None,
                            set: None,
                        }),
                    };
                    if let Some(accessor) = self.heap.accessor_mut(accessor_id) {
                        if is_get {
                            accessor.get = Some(Value::Func(func));
                        } else {
                            accessor.set = Some(Value::Func(func));
                        }
                    }
                    self.heap.set_prop(id, key, Value::Accessor(accessor_id));
                }
            }
            Op::SetComputedProp { obj, key, val } => {
                let key_value = self.regs[base + key as usize];
                let value = self.regs[base + val as usize];
                if let Value::Obj(id) = self.regs[base + obj as usize] {
                    let key_id = self.heap.index_key(key_value);
                    self.heap.set_prop(id, key_id, value);
                }
            }
            Op::SpreadObject { dst, src } => {
                if let Value::Obj(target) = self.regs[base + dst as usize]
                    && let Value::Obj(source) = self.regs[base + src as usize]
                {
                    // ECMA-262 §12.2.1: CopyDataProperties invokes getters
                    // while enumerating own properties.
                    let properties: Vec<(StrId, u32, Value)> = self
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
            Op::GetIterator { .. } | Op::IteratorNext { .. } | Op::IteratorClose { .. } => {
                self.exec_iter_op(base, op)?;
            }
            Op::LoadFrameArguments { dst } => {
                self.regs[base + dst as usize] =
                    frame.arguments.map_or(Value::Undefined, Value::Obj);
            }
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
            Op::GetProp { dst, obj, key, ic } => self.exec_get_prop(frame, dst, obj, key, ic),
            Op::SetProp { obj, key, val, ic } => self.exec_set_prop(frame, obj, key, val, ic),
            Op::GetIndex { dst, obj, idx } => self.exec_get_index(base, dst, obj, idx),
            Op::SetIndex { obj, idx, val } => {
                if let Value::Obj(id) = self.regs[base + obj as usize] {
                    let i = self.regs[base + idx as usize];
                    let v = self.regs[base + val as usize];
                    self.heap.set_index(id, i, v);
                }
            }
            Op::Call {
                dst,
                callee,
                this_reg,
                arg_start,
                arg_count,
            } => self.exec_call(base, dst, callee, this_reg, arg_start, arg_count)?,
            Op::Return(reg) => self.exec_return(base, reg),
            Op::CreateAsyncPromise { dst } => {
                self.ensure_heap_budget()?;
                let promise = self.new_pending_promise();
                self.regs[base + dst as usize] = Value::Obj(promise);
            }
            Op::ResolvePromise { promise, value } => {
                let promise = self.regs[base + promise as usize];
                let value = self.regs[base + value as usize];
                if let Value::Obj(id) = promise {
                    self.resolve_promise_with(id, value);
                }
            }
            Op::RejectPromise { promise, value } => {
                let promise = self.regs[base + promise as usize];
                let value = self.regs[base + value as usize];
                if let Value::Obj(id) = promise {
                    self.settle_promise(id, value, true);
                }
            }
            Op::Await { src, dst, promise } => self.exec_await(src, dst, promise)?,
            Op::Throw(reg) => {
                return Err(VmError::Thrown(self.regs[base + reg as usize]));
            }
            Op::PushTry {
                catch_pc,
                catch_reg,
            } => {
                self.try_stack.push(TryHandler {
                    frame_depth: self.frames.len(),
                    catch_pc,
                    catch_reg,
                });
            }
            Op::PopTry => {
                self.try_stack.pop();
            }
            Op::PushEnv => self.exec_push_env(frame)?,
            Op::PopEnv => self.exec_pop_env(),
            Op::DefLex { name, src } => self.exec_def_lex(frame, name, src),
            Op::MakeClosure { dst, func } => self.exec_make_closure(frame, dst, func),
            Op::Construct {
                dst,
                callee,
                arg_start,
                arg_count,
            } => self.exec_construct(base, dst, callee, arg_start, arg_count)?,
            Op::InstanceOf { dst, lhs, rhs } => self.exec_instanceof(base, dst, lhs, rhs),
            Op::HasProp { dst, key, obj } => self.exec_has_prop(base, dst, key, obj),
            Op::DeleteProp { dst, obj, key } => self.exec_delete_prop(base, dst, obj, key),
            Op::DeleteIndex { dst, obj, idx } => self.exec_delete_index(base, dst, obj, idx),
            Op::Keys { dst, obj } => self.exec_keys(base, dst, obj)?,
            Op::SetClassSuper { ctor, super_ctor } => {
                self.exec_set_class_super(base, ctor, super_ctor)?;
            }
            Op::SuperCall {
                dst,
                arg_start,
                arg_count,
            } => self.exec_super_call(frame, dst, arg_start, arg_count)?,
            Op::SuperGet { dst, key } => self.exec_super_get(frame, dst, key),
        }
        Ok(())
    }

    fn exec_get_index(&mut self, base: usize, dst: u16, obj: u16, idx: u16) {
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
                if let Some(ch) = self.heap.get_str(sid).chars().nth(i) {
                    let mut buf = [0_u8; 4];
                    let s = ch.encode_utf8(&mut buf);
                    Value::Str(self.heap.intern(s))
                } else {
                    Value::Undefined
                }
            }
            _ => Value::Undefined,
        };
        self.regs[base + dst as usize] = val;
    }

    fn exec_return(&mut self, base: usize, reg: u16) {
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

    fn exec_get_prop(&mut self, frame: CallFrame, dst: u16, obj: u16, key: StrId, ic_idx: u16) {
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
                    && let Some(id) = super::exec_array::array_method(self.heap.get_str(key))
                {
                    Value::NativeFunc(id)
                } else if self.heap.object(obj_id).is_some_and(|o| o.bytes.is_some())
                    && let Some(id) =
                        super::exec_typed_array::typed_array_method(self.heap.get_str(key))
                {
                    Value::NativeFunc(id)
                } else if self.heap.get_str(key) == "buffer"
                    && let Some(bytes) = self.heap.object(obj_id).and_then(|o| o.bytes.clone())
                {
                    // TypedArray.prototype.buffer: this VM keeps independent
                    // byte copies, so expose a fresh ArrayBuffer snapshot.
                    let buffer = self
                        .heap
                        .alloc_bytes(bytes, super::typed_data::KIND_ARRAY_BUFFER);
                    Value::Obj(buffer)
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
            Value::Str(sid) => match self.heap.get_str(key) {
                "length" => Value::Int(self.heap.get_str(sid).chars().count() as i32),
                "charAt" => Value::NativeFunc(20),
                "slice" => Value::NativeFunc(21),
                "indexOf" => Value::NativeFunc(22),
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
                "padEnd" => Value::NativeFunc(115),
                "valueOf" => Value::NativeFunc(643),
                _ => Value::Undefined,
            },
            Value::Int(_) | Value::Num(_) => match self.heap.get_str(key) {
                "toString" => Value::NativeFunc(639),
                "toFixed" => Value::NativeFunc(640),
                "toPrecision" => Value::NativeFunc(641),
                "toExponential" => Value::NativeFunc(642),
                "valueOf" => Value::NativeFunc(643),
                _ => Value::Undefined,
            },
            Value::Bool(_) => match self.heap.get_str(key) {
                "toString" => Value::NativeFunc(639),
                "valueOf" => Value::NativeFunc(643),
                _ => Value::Undefined,
            },
            Value::Func(fid) => self.exec_get_func_prop(fid, key),
            _ => Value::Undefined,
        };
        self.regs[base + dst as usize] = val;
    }

    fn exec_set_prop(&mut self, frame: CallFrame, obj: u16, key: StrId, val: u16, ic_idx: u16) {
        let base = frame.base;
        let v = self.regs[base + val as usize];
        if let Value::Func(fid) = self.regs[base + obj as usize] {
            self.exec_set_func_prop(fid, key, v);
            return;
        }
        if let Value::Obj(obj_id) = self.regs[base + obj as usize] {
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
    fn num_imm(&mut self, base: usize, dst: u16, lhs: u16, rhs: i32, f: fn(f64, f64) -> f64) {
        let a = self.regs[base + lhs as usize].to_f64(&self.heap);
        self.regs[base + dst as usize] = Value::from_f64(f(a, rhs as f64));
    }

    /// Comparison against a compile-time integer operand.
    fn cmp_imm(&mut self, base: usize, dst: u16, lhs: u16, rhs: i32, f: fn(f64, f64) -> bool) {
        let a = self.regs[base + lhs as usize].to_f64(&self.heap);
        self.regs[base + dst as usize] = Value::Bool(f(a, rhs as f64));
    }

    fn exec_call(
        &mut self,
        base: usize,
        dst: u16,
        callee_reg: u16,
        this_reg: u16,
        arg_start: u16,
        arg_count: u8,
    ) -> Result<(), VmError> {
        let callee = self.regs[base + callee_reg as usize];
        let this_val = self.regs[base + this_reg as usize];
        let args_begin = base + arg_start as usize;
        let argc = arg_count as usize;

        match callee {
            Value::NativeFunc(id @ (200..=206 | 210..=218)) => {
                self.exec_native_func_method(id, base, dst, this_val, args_begin, argc)
            }
            Value::NativeFunc(420) => {
                let args = self.regs[args_begin..args_begin + argc].to_vec();
                let mut host = self.host.take();
                let allowed = host
                    .as_mut()
                    .is_none_or(|h| h.call(420, Value::Undefined, &[], self).to_bool(&self.heap));
                self.host = host;
                if !allowed {
                    // CSP §4.2: a blocked eval()/Function throws an EvalError
                    // (name/message readable by the catching script), not a
                    // bare TypeError string.
                    super::dom_interfaces::throw_named(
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
                    let s = src.format(&self.heap);
                    self.eval_dynamic(&s)?
                } else {
                    Value::Undefined
                };
                self.regs[base + dst as usize] = val;
                self.drain_pending_callbacks();
                Ok(())
            }
            Value::NativeFunc(262) => self.exec_reflect_construct(base, dst, arg_start, arg_count),
            // `Promise.reject` is dispatched here because the central native
            // table is owned by exec_builtins.rs.
            Value::NativeFunc(super::exec_promise::PROMISE_REJECT) => {
                self.call_promise_reject(base, dst, args_begin, argc);
                Ok(())
            }
            Value::NativeFunc(id @ 524..=527) => {
                self.exec_extra_native(id, base, dst, this_val, args_begin, argc);
                Ok(())
            }
            Value::NativeFunc(id) => {
                let caller_depth = self.frames.len();
                let res = self.call_native(id, this_val, args_begin, argc);
                // A re-entrant native may have routed an exception to an outer
                // handler, unwinding the frame that issued this call. Its
                // destination register is gone, so the result is discarded.
                if self.frames.len() < caller_depth
                    || self.frames.last().map(|frame| frame.base) != Some(base)
                {
                    return Ok(());
                }
                self.regs[base + dst as usize] = res;
                self.drain_pending_callbacks();
                Ok(())
            }
            Value::Func(func_id) => {
                let call_args = self.regs[args_begin..args_begin + argc].to_vec();
                self.push_func_frame(base, dst, func_id, this_val, &call_args)
            }
            Value::Obj(callee_obj) => {
                // WebAssembly exported functions are callable objects
                // carrying their instance and function index.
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
                    let call_args: Vec<super::wasm_interp::WasmValue> = self.regs
                        [args_begin..args_begin + argc]
                        .iter()
                        .map(|v| super::wasm_interp::WasmValue::from_js(*v, &self.heap))
                        .collect();
                    let result = self.call_wasm_exported(instance_id, func_idx as u32, call_args);
                    let value = result?;
                    self.set_reg(base + dst as usize, value);
                    self.drain_pending_callbacks();
                    return Ok(());
                }
                let owned = self.regs[args_begin..args_begin + argc].to_vec();
                if let Some(marker) = self.marked_constructor(callee) {
                    let result = if marker == 245 {
                        // Date() is callable and returns a string; `new Date()` constructs.
                        self.call_native(46, Value::Undefined, args_begin, argc)
                    } else {
                        self.construct_builtin(marker, &owned)
                    };
                    self.set_reg(base + dst as usize, result);
                    self.drain_pending_callbacks();
                    return Ok(());
                }
                Err(VmError::Type("object is not a function".to_owned()))
            }
            other => Err(VmError::Type(format!(
                "{} is not a function",
                other.typeof_str()
            ))),
        }
    }
}
