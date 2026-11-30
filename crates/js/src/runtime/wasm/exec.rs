//! Bounded stack-machine interpreter for W3C WebAssembly Core 1.0 (§4.4).

use super::exec_mem::exec_memory_op;
use super::memory::{WasmHostEnv, WasmMemory};
use super::model::{WasmCallState, WasmInstance};
use super::numeric::eval_numeric;
use super::ops::{Op, ValType, WasmError, WasmValue};

#[derive(Clone, Copy)]
enum LabelKind {
    Func,
    Block,
    Loop,
}

#[derive(Clone, Copy)]
struct Label {
    kind: LabelKind,
    br_arity: usize,
    res_arity: usize,
    stack_height: usize,
    start_ip: usize,
    end_ip: usize,
}

enum BranchOutcome {
    Return(Vec<WasmValue>),
    Jump(usize),
}

struct RegistryHost<'a, F> {
    memories: &'a mut [WasmMemory],
    callback: &'a mut F,
}

impl<F> WasmHostEnv for RegistryHost<'_, F>
where
    F: FnMut(&str, &str, &[WasmValue], &[ValType]) -> Result<Vec<WasmValue>, WasmError>,
{
    fn call_import(
        &mut self,
        module: &str,
        name: &str,
        args: &[WasmValue],
        results: &[ValType],
    ) -> Result<Vec<WasmValue>, WasmError> {
        (self.callback)(module, name, args, results)
    }

    fn memory_mut(&mut self, memory_id: u32) -> Result<&mut WasmMemory, WasmError> {
        self.memories
            .get_mut(memory_id as usize)
            .ok_or_else(|| WasmError::Runtime("invalid wasm memory handle".into()))
    }
}

/// Runs a function on a detached [`WasmCallState`] under bounded call depth and steps.
pub(crate) fn run_call_state<F>(
    state: &mut WasmCallState,
    func_idx: u32,
    args: &[WasmValue],
    callback: &mut F,
) -> Result<Vec<WasmValue>, WasmError>
where
    F: FnMut(&str, &str, &[WasmValue], &[ValType]) -> Result<Vec<WasmValue>, WasmError>,
{
    let (instance, memories) = state.parts_mut();
    let mut env = RegistryHost { memories, callback };
    let mut steps = 0usize;
    call_func(instance, func_idx, args, &mut steps, 0, &mut env)
}

fn call_func(
    instance: &mut WasmInstance,
    func_idx: u32,
    args: &[WasmValue],
    steps: &mut usize,
    depth: usize,
    env: &mut dyn WasmHostEnv,
) -> Result<Vec<WasmValue>, WasmError> {
    let limits = instance.limits();
    if depth >= limits.max_call_depth {
        return Err(WasmError::Runtime("wasm call stack exhausted".into()));
    }
    if let Some((mod_name, field_name, sig)) = instance.imported_func(func_idx) {
        return env.call_import(&mod_name, &field_name, args, &sig.results);
    }

    let module = instance.module_arc();
    let local_idx = instance.local_body_idx(func_idx)?;
    let sig = module.func_type(func_idx)?;
    let body = module.local_body(local_idx)?;
    if args.len() != sig.params.len() {
        return Err(WasmError::Runtime("argument count mismatch".into()));
    }
    let mut locals = Vec::with_capacity(args.len() + body.locals.len());
    locals.extend_from_slice(args);
    locals.extend(body.locals.iter().map(|ty| ty.zero()));

    let mut values: Vec<WasmValue> = Vec::new();
    let mut labels = vec![Label {
        kind: LabelKind::Func,
        br_arity: sig.results.len(),
        res_arity: sig.results.len(),
        stack_height: 0,
        start_ip: 0,
        end_ip: body.ops.len().saturating_sub(1),
    }];
    let mut ip = 0usize;

    while let Some(op) = body.ops.get(ip) {
        *steps += 1;
        if *steps > limits.max_steps {
            return Err(WasmError::Runtime("wasm step limit exceeded".into()));
        }
        if values.len() > limits.max_stack_depth {
            return Err(WasmError::Runtime("wasm operand stack overflow".into()));
        }
        match op {
            Op::Unreachable => return Err(WasmError::Runtime("unreachable executed".into())),
            Op::Nop => ip += 1,
            Op::Block(bt) => {
                labels.push(Label {
                    kind: LabelKind::Block,
                    br_arity: bt.arity(),
                    res_arity: bt.arity(),
                    stack_height: values.len(),
                    start_ip: ip,
                    end_ip: body.targets[ip].end_ip,
                });
                ip += 1;
            }
            Op::Loop(bt) => {
                labels.push(Label {
                    kind: LabelKind::Loop,
                    br_arity: 0,
                    res_arity: bt.arity(),
                    stack_height: values.len(),
                    start_ip: ip,
                    end_ip: body.targets[ip].end_ip,
                });
                ip += 1;
            }
            Op::If(bt) => {
                let cond = pop_i32(&mut values)?;
                let target = body.targets[ip];
                if cond != 0 {
                    labels.push(Label {
                        kind: LabelKind::Block,
                        br_arity: bt.arity(),
                        res_arity: bt.arity(),
                        stack_height: values.len(),
                        start_ip: ip,
                        end_ip: target.end_ip,
                    });
                    ip += 1;
                } else if let Some(else_ip) = target.else_ip {
                    labels.push(Label {
                        kind: LabelKind::Block,
                        br_arity: bt.arity(),
                        res_arity: bt.arity(),
                        stack_height: values.len(),
                        start_ip: else_ip,
                        end_ip: target.end_ip,
                    });
                    ip = else_ip + 1;
                } else {
                    ip = target.end_ip + 1;
                }
            }
            Op::Else => {
                let lbl = pop_label(&mut labels)?;
                unwind_stack(&mut values, lbl.stack_height, lbl.res_arity)?;
                ip = body.targets[ip].end_ip + 1;
            }
            Op::End => {
                let lbl = pop_label(&mut labels)?;
                let keep = unwind_take(&mut values, lbl.stack_height, lbl.res_arity)?;
                if matches!(lbl.kind, LabelKind::Func) {
                    return Ok(keep);
                }
                values.extend(keep);
                ip += 1;
            }
            Op::Br(d) => match branch(*d, &mut values, &mut labels)? {
                BranchOutcome::Return(ret) => return Ok(ret),
                BranchOutcome::Jump(next) => ip = next,
            },
            Op::BrIf(d) => {
                if pop_i32(&mut values)? != 0 {
                    match branch(*d, &mut values, &mut labels)? {
                        BranchOutcome::Return(ret) => return Ok(ret),
                        BranchOutcome::Jump(next) => ip = next,
                    }
                } else {
                    ip += 1;
                }
            }
            Op::BrTable(targets, default) => {
                let idx = pop_i32(&mut values)? as u32;
                let d = targets.get(idx as usize).copied().unwrap_or(*default);
                match branch(d, &mut values, &mut labels)? {
                    BranchOutcome::Return(ret) => return Ok(ret),
                    BranchOutcome::Jump(next) => ip = next,
                }
            }
            Op::Return => {
                let d = (labels.len().saturating_sub(1)) as u32;
                match branch(d, &mut values, &mut labels)? {
                    BranchOutcome::Return(ret) => return Ok(ret),
                    BranchOutcome::Jump(next) => ip = next,
                }
            }
            Op::Call(callee) => {
                invoke_callee(instance, *callee, &mut values, steps, depth, env)?;
                ip += 1;
            }
            Op::CallIndirect(expected_ty) => {
                let elem = pop_i32(&mut values)? as u32;
                let callee = instance.table_entry(elem)?;
                instance.verify_func_type(callee, *expected_ty)?;
                invoke_callee(instance, callee, &mut values, steps, depth, env)?;
                ip += 1;
            }
            Op::Drop => {
                if values.pop().is_none() {
                    return Err(WasmError::Runtime("wasm stack underflow".into()));
                }
                ip += 1;
            }
            Op::Select => {
                let c = pop_i32(&mut values)?;
                let b = pop_val(&mut values)?;
                let a = pop_val(&mut values)?;
                values.push(if c != 0 { a } else { b });
                ip += 1;
            }
            Op::LocalGet(idx) => {
                let v = locals
                    .get(*idx as usize)
                    .copied()
                    .ok_or_else(|| WasmError::Runtime("local out of bounds".into()))?;
                values.push(v);
                ip += 1;
            }
            Op::LocalSet(idx) => {
                let v = pop_val(&mut values)?;
                let slot = locals
                    .get_mut(*idx as usize)
                    .ok_or_else(|| WasmError::Runtime("local out of bounds".into()))?;
                *slot = v;
                ip += 1;
            }
            Op::LocalTee(idx) => {
                let v = *values
                    .last()
                    .ok_or_else(|| WasmError::Runtime("wasm stack underflow".into()))?;
                let slot = locals
                    .get_mut(*idx as usize)
                    .ok_or_else(|| WasmError::Runtime("local out of bounds".into()))?;
                *slot = v;
                ip += 1;
            }
            Op::GlobalGet(idx) => {
                values.push(instance.get_global(*idx)?);
                ip += 1;
            }
            Op::GlobalSet(idx) => {
                let v = pop_val(&mut values)?;
                instance.set_global(*idx, v)?;
                ip += 1;
            }
            Op::I32Const(v) => {
                values.push(WasmValue::I32(*v));
                ip += 1;
            }
            Op::I64Const(v) => {
                values.push(WasmValue::I64(*v));
                ip += 1;
            }
            Op::F32Const(v) => {
                values.push(WasmValue::F32(*v));
                ip += 1;
            }
            Op::F64Const(v) => {
                values.push(WasmValue::F64(*v));
                ip += 1;
            }
            Op::Numeric(byte) => {
                eval_numeric(*byte, &mut values)?;
                ip += 1;
            }
            mem_op => {
                let mem = env.memory_mut(instance.primary_memory_id()?)?;
                exec_memory_op(mem, mem_op, &mut values)?;
                ip += 1;
            }
        }
    }
    Err(WasmError::Runtime("function terminated without end".into()))
}

fn invoke_callee(
    instance: &mut WasmInstance,
    callee: u32,
    values: &mut Vec<WasmValue>,
    steps: &mut usize,
    depth: usize,
    env: &mut dyn WasmHostEnv,
) -> Result<(), WasmError> {
    let arity = instance.func_param_count(callee)?;
    let start = values
        .len()
        .checked_sub(arity)
        .ok_or_else(|| WasmError::Runtime("call operand stack underflow".into()))?;
    let args = values.split_off(start);
    let results = call_func(instance, callee, &args, steps, depth + 1, env)?;
    values.extend(results);
    Ok(())
}

fn pop_val(stack: &mut Vec<WasmValue>) -> Result<WasmValue, WasmError> {
    stack
        .pop()
        .ok_or_else(|| WasmError::Runtime("wasm operand stack underflow".into()))
}

fn pop_i32(stack: &mut Vec<WasmValue>) -> Result<i32, WasmError> {
    match pop_val(stack)? {
        WasmValue::I32(v) => Ok(v),
        _ => Err(WasmError::Runtime("expected i32 operand".into())),
    }
}

fn pop_label(labels: &mut Vec<Label>) -> Result<Label, WasmError> {
    labels
        .pop()
        .ok_or_else(|| WasmError::Runtime("label stack underflow".into()))
}

fn unwind_take(
    values: &mut Vec<WasmValue>,
    stack_height: usize,
    arity: usize,
) -> Result<Vec<WasmValue>, WasmError> {
    let keep_start = values
        .len()
        .checked_sub(arity)
        .ok_or_else(|| WasmError::Runtime("block result underflow".into()))?;
    if keep_start < stack_height {
        return Err(WasmError::Runtime("corrupt operand stack height".into()));
    }
    let kept = values.split_off(keep_start);
    values.truncate(stack_height);
    Ok(kept)
}

fn unwind_stack(
    values: &mut Vec<WasmValue>,
    stack_height: usize,
    arity: usize,
) -> Result<(), WasmError> {
    let kept = unwind_take(values, stack_height, arity)?;
    values.extend(kept);
    Ok(())
}

fn branch(
    depth: u32,
    values: &mut Vec<WasmValue>,
    labels: &mut Vec<Label>,
) -> Result<BranchOutcome, WasmError> {
    let idx = labels
        .len()
        .checked_sub(1 + depth as usize)
        .ok_or_else(|| WasmError::Runtime("branch depth out of bounds".into()))?;
    let lbl = labels[idx];
    let kept = unwind_take(values, lbl.stack_height, lbl.br_arity)?;
    if matches!(lbl.kind, LabelKind::Func) {
        return Ok(BranchOutcome::Return(kept));
    }
    labels.truncate(idx);
    values.extend(kept);
    let next = match lbl.kind {
        LabelKind::Loop => lbl.start_ip,
        LabelKind::Block | LabelKind::Func => lbl.end_ip + 1,
    };
    Ok(BranchOutcome::Jump(next))
}
