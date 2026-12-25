//! Bytecode dispatch, inline-cached property access, and function calls for [`Vm`].

use super::bytecode::{ImmCmp, Op};
use super::exec::{CallFrame, TryHandler, Vm};
use super::token::VmError;
use super::value::Value;

impl Vm {
    pub(super) fn exec_op(&mut self, frame: CallFrame, op: Op) -> Result<(), VmError> {
        let base = frame.base;
        if self.exec_op_spread_object(frame, op)?
            || self.exec_op_optional(frame, op)?
            || self.exec_op_array(frame, op)?
        {
            return Ok(());
        }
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
                let proto_key = self.heap.intern("__MegiObjectProto");
                if let Some((Value::Obj(proto), _)) = self.heap.get_prop(self.global_obj, proto_key)
                {
                    self.heap.set_proto(id, proto);
                }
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
                let target = match self.regs[base + obj as usize] {
                    Value::Obj(id) if !self.heap.is_frozen(id) => Some(id),
                    Value::Func(fid) => Some(super::exec_object::function_props(&mut self.heap, fid)),
                    _ => None,
                };
                if let Some(id) = target {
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
            Op::GetIterator { .. } | Op::IteratorNext { .. } | Op::IteratorClose { .. } => {
                self.exec_iter_op(base, op)?;
            }
            Op::LoadFrameArguments { dst } => {
                self.regs[base + dst as usize] =
                    frame.arguments.map_or(Value::Undefined, Value::Obj);
            }
            Op::LoadRestArguments { dst, start } => {
                let values = frame
                    .arguments
                    .and_then(|arguments| self.heap.array_elements(arguments))
                    .map_or_else(Vec::new, |elements| {
                        elements.get(start as usize..).unwrap_or(&[]).to_vec()
                    });
                let array = self.heap.alloc_array(values);
                self.regs[base + dst as usize] = Value::Obj(array);
            }
            Op::GetProp { dst, obj, key, ic } => self.exec_get_prop(frame, dst, obj, key, ic),
            Op::SetProp { obj, key, val, ic } => self.exec_set_prop(frame, obj, key, val, ic),
            Op::GetIndex { dst, obj, idx } => self.exec_get_index(base, dst, obj, idx),
            Op::SetIndex { obj, idx, val } => {
                if let Value::Obj(id) = self.regs[base + obj as usize] {
                    let i = self.regs[base + idx as usize];
                    let v = self.regs[base + val as usize];
                    // Accessor properties (module export getters) run their
                    // setter instead of being overwritten by the write.
                    let key = self.heap.index_key(i);
                    match self.heap.get_prop(id, key) {
                        Some((Value::Accessor(aid), _)) => {
                            self.invoke_setter(aid, Value::Obj(id), v);
                        }
                        _ if self.style_decl_node(id).is_some()
                            && let Some((_state, document)) = self.dom_state.clone()
                            && let Some(nid) = self.style_decl_node(id) =>
                        {
                            let name = self.heap.get_str(key);
                            let text = v.format(&self.heap);
                            if !super::dom_style::style_dynamic_set(&document, nid, &name, &text) {
                                self.heap.set_index(id, i, v);
                            }
                        }
                        _ => self.heap.set_index(id, i, v),
                    }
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
            Op::PushBlockEnv => self.exec_push_block_env(frame)?,
            Op::PopEnv => self.exec_pop_env(),
            Op::DefLex { name, src } => self.exec_def_lex(frame, name, src),
            Op::MakeClosure { dst, func } => self.exec_make_closure(frame, dst, func),
            Op::MakeNamedClosure { dst, func } => self.exec_make_named_closure(frame, dst, func),
            Op::MakeArrowClosure { dst, func } => self.exec_make_arrow_closure(frame, dst, func),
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
            Op::SuperCallSpread { dst, args } => self.exec_super_call_spread(frame, dst, args)?,
            Op::SuperGet { dst, key } => self.exec_super_get(frame, dst, key),
            _ => unreachable!("extracted opcode group must be dispatched above"),
        }
        Ok(())
    }
}
