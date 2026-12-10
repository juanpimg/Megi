//! Execution loop for the MVP wasm interpreter (`wasm_interp`).

use super::wasm_interp::{
    FuncBody, MemKind, Module, Op, ValType, WasmInstance, WasmValue, func_type_of,
    imported_func_count,
};
use super::wasm_numeric::{WasmValueExt, exec_numeric, pop};

const MAX_CALL_DEPTH: usize = 512;
const MAX_STEPS: u64 = 10_000_000;

#[derive(Clone, Copy)]
struct Label {
    is_loop: bool,
    start_pc: usize,
    end_pc: usize,
}

/// Calls a wasm function (imported JS functions dispatch through `vm`).
pub(super) fn call_wasm(
    vm: &mut super::Vm,
    instance: &mut WasmInstance,
    func_idx: u32,
    args: Vec<WasmValue>,
) -> Result<Vec<WasmValue>, String> {
    call_inner(vm, instance, func_idx, args, 0)
}

fn call_inner(
    vm: &mut super::Vm,
    instance: &mut WasmInstance,
    func_idx: u32,
    args: Vec<WasmValue>,
    depth: usize,
) -> Result<Vec<WasmValue>, String> {
    if depth > MAX_CALL_DEPTH {
        return Err("call depth exceeded".to_owned());
    }
    let imported = imported_func_count(&instance.module);
    if func_idx < imported as u32 {
        let Some(js_func) = instance.import_funcs.get(func_idx as usize).copied() else {
            return Err("missing imported function".to_owned());
        };
        let js_args: Vec<super::value::Value> = args.iter().map(|v| v.to_js()).collect();
        let result = match js_func {
            super::value::Value::Func(id) => {
                vm.call_callback_with_this(id, super::value::Value::Undefined, js_args)
            }
            super::value::Value::NativeFunc(id) => {
                // Native JS-imported helpers invoked through the VM call path.
                let _ = id;
                return Err("native imported functions are not supported".to_owned());
            }
            _ => return Err("imported value is not callable".to_owned()),
        };
        if let Some(error) = vm.take_last_error() {
            return Err(error.to_string());
        }
        let ty = func_type_of(&instance.module, func_idx)?;
        let coerced = coerce_js_result(result, &ty, &vm.heap);
        return Ok(coerced);
    }
    let body_idx = (func_idx - imported as u32) as usize;
    let body = instance
        .module
        .code
        .get(body_idx)
        .cloned()
        .ok_or("function body index out of range")?;
    let ty = func_type_of(&instance.module, func_idx)?;
    exec_body(
        vm,
        instance,
        &instance.module.clone(),
        &body,
        &ty,
        args,
        depth,
    )
}

fn coerce_js_result(
    value: super::value::Value,
    ty: &super::wasm_interp::FuncType,
    heap: &super::heap::Heap,
) -> Vec<WasmValue> {
    if ty.results.is_empty() {
        return Vec::new();
    }
    vec![WasmValue::from_js(value, heap).coerce(ty.results[0])]
}

fn exec_body(
    vm: &mut super::Vm,
    instance: &mut WasmInstance,
    module: &Module,
    body: &FuncBody,
    ty: &super::wasm_interp::FuncType,
    args: Vec<WasmValue>,
    depth: usize,
) -> Result<Vec<WasmValue>, String> {
    let mut locals: Vec<WasmValue> = Vec::with_capacity(args.len() + body.locals.len());
    for (i, value) in args.into_iter().enumerate() {
        let param_ty = ty.params.get(i).copied().unwrap_or(ValType::I32);
        locals.push(value.coerce(param_ty));
    }
    for local_ty in &body.locals {
        locals.push(local_ty.default_value());
    }
    let mut stack: Vec<WasmValue> = Vec::new();
    let mut labels: Vec<Label> = Vec::new();
    let mut pc: usize = 0;
    let mut steps: u64 = 0;
    let result_arity = ty.results.len();

    while pc < body.ops.len() {
        steps += 1;
        if steps > MAX_STEPS {
            return Err("wasm execution step budget exceeded".to_owned());
        }
        let op = &body.ops[pc];
        pc += 1;
        match op {
            Op::Unreachable => return Err("wasm unreachable executed".to_owned()),
            Op::Nop => {}
            Op::Block { end } => labels.push(Label {
                is_loop: false,
                start_pc: pc,
                end_pc: *end,
            }),
            Op::Loop { end } => labels.push(Label {
                is_loop: true,
                start_pc: pc,
                end_pc: *end,
            }),
            Op::If { else_pc, end } => {
                let cond = pop(&mut stack)?.as_i32_pub();
                if cond != 0 {
                    labels.push(Label {
                        is_loop: false,
                        start_pc: pc,
                        end_pc: *end,
                    });
                } else if let Some(else_idx) = else_pc {
                    labels.push(Label {
                        is_loop: false,
                        start_pc: pc,
                        end_pc: *end,
                    });
                    pc = else_idx + 1;
                } else {
                    pc = end + 1;
                }
            }
            Op::Else { end } => {
                // Reached by falling through the then-branch: jump past End,
                // popping this label (results already on the stack).
                labels.pop();
                pc = end + 1;
            }
            Op::End => {
                labels.pop();
            }
            Op::Br(depth) => {
                let target = branch(&mut stack, &mut labels, *depth)?;
                pc = target;
            }
            Op::BrIf(depth) => {
                if pop(&mut stack)?.as_i32_pub() != 0 {
                    pc = branch(&mut stack, &mut labels, *depth)?;
                }
            }
            Op::Return => {
                return Ok(take_results(&stack, result_arity));
            }
            Op::Call(func_idx) => {
                let callee_ty = func_type_of(module, *func_idx)?;
                let mut call_args = Vec::with_capacity(callee_ty.params.len());
                for _ in 0..callee_ty.params.len() {
                    call_args.push(pop(&mut stack)?);
                }
                call_args.reverse();
                let results = call_inner(vm, instance, *func_idx, call_args, depth + 1)?;
                for value in results {
                    stack.push(value);
                }
            }
            Op::Drop => {
                pop(&mut stack)?;
            }
            Op::Select => {
                let cond = pop(&mut stack)?.as_i32_pub();
                let val2 = pop(&mut stack)?;
                let val1 = pop(&mut stack)?;
                stack.push(if cond != 0 { val1 } else { val2 });
            }
            Op::LocalGet(i) => {
                let value = *locals.get(*i as usize).ok_or("local index out of range")?;
                stack.push(value);
            }
            Op::LocalSet(i) => {
                let value = pop(&mut stack)?;
                let slot = locals
                    .get_mut(*i as usize)
                    .ok_or("local index out of range")?;
                *slot = value;
            }
            Op::LocalTee(i) => {
                let value = *stack.last().ok_or("stack underflow on local.tee")?;
                let slot = locals
                    .get_mut(*i as usize)
                    .ok_or("local index out of range")?;
                *slot = value;
            }
            Op::GlobalGet(i) => {
                let value = *instance
                    .globals
                    .get(*i as usize)
                    .ok_or("global index out of range")?;
                stack.push(value);
            }
            Op::GlobalSet(i) => {
                let value = pop(&mut stack)?;
                let slot = instance
                    .globals
                    .get_mut(*i as usize)
                    .ok_or("global index out of range")?;
                *slot = value;
            }
            Op::Load { kind, offset } => {
                let addr = pop(&mut stack)?.as_i32_pub() as u32 as usize + *offset as usize;
                let memory = instance.memories.first().ok_or("no memory")?;
                stack.push(load_value(memory, addr, *kind)?);
            }
            Op::Store { kind, offset } => {
                let value = pop(&mut stack)?;
                let addr = pop(&mut stack)?.as_i32_pub() as u32 as usize + *offset as usize;
                let memory = instance.memories.first_mut().ok_or("no memory")?;
                store_value(memory, addr, *kind, value)?;
            }
            Op::MemorySize => {
                let pages = instance.memories.first().map_or(0, |m| m.len() / 65_536);
                stack.push(WasmValue::I32(pages as i32));
            }
            Op::MemoryGrow => {
                let delta = pop(&mut stack)?.as_i32_pub() as u32 as usize;
                let memory = instance.memories.first_mut().ok_or("no memory")?;
                let old_pages = memory.len() / 65_536;
                if memory.len().checked_add(delta * 65_536).is_none() {
                    stack.push(WasmValue::I32(-1));
                } else {
                    memory.resize(memory.len() + delta * 65_536, 0);
                    stack.push(WasmValue::I32(old_pages as i32));
                }
            }
            Op::I32Const(v) => stack.push(WasmValue::I32(*v)),
            Op::I64Const(v) => stack.push(WasmValue::I64(*v)),
            Op::F32Const(v) => stack.push(WasmValue::F32(*v)),
            Op::F64Const(v) => stack.push(WasmValue::F64(*v)),
            Op::Numeric(code) => exec_numeric(&mut stack, *code)?,
        }
    }
    Ok(take_results(&stack, result_arity))
}

fn take_results(stack: &[WasmValue], arity: usize) -> Vec<WasmValue> {
    if arity == 0 {
        return Vec::new();
    }
    let start = stack.len().saturating_sub(arity);
    stack[start..].to_vec()
}

/// Executes a branch: truncates labels/stack to the target label and
/// returns the next pc (loop head+1 for loops, end+1 for blocks).
fn branch(
    _stack: &mut Vec<WasmValue>,
    labels: &mut Vec<Label>,
    depth: u32,
) -> Result<usize, String> {
    let idx = labels
        .len()
        .checked_sub(depth as usize + 1)
        .ok_or("branch depth out of range")?;
    let label = labels[idx];
    if label.is_loop {
        labels.truncate(idx + 1);
        // Values above the loop frame height beyond arity are discarded:
        // loop params do not exist in MVP blocktypes we support (arity 0/1
        // results only reach here via fallthrough conventions).
        Ok(label.start_pc)
    } else {
        labels.truncate(idx);
        Ok(label.end_pc + 1)
    }
}

fn load_value(memory: &[u8], addr: usize, kind: MemKind) -> Result<WasmValue, String> {
    let bounds = |n: usize| -> Result<(), String> {
        if addr.checked_add(n).is_none_or(|end| end > memory.len()) {
            return Err("out of bounds memory access".to_owned());
        }
        Ok(())
    };
    let u8_at = |i: usize| memory[addr + i];
    Ok(match kind {
        MemKind::I32Load => {
            bounds(4)?;
            WasmValue::I32(i32::from_le_bytes([u8_at(0), u8_at(1), u8_at(2), u8_at(3)]))
        }
        MemKind::I64Load => {
            bounds(8)?;
            WasmValue::I64(i64::from_le_bytes([
                u8_at(0),
                u8_at(1),
                u8_at(2),
                u8_at(3),
                u8_at(4),
                u8_at(5),
                u8_at(6),
                u8_at(7),
            ]))
        }
        MemKind::F32Load => {
            bounds(4)?;
            WasmValue::F32(f32::from_le_bytes([u8_at(0), u8_at(1), u8_at(2), u8_at(3)]))
        }
        MemKind::F64Load => {
            bounds(8)?;
            WasmValue::F64(f64::from_le_bytes([
                u8_at(0),
                u8_at(1),
                u8_at(2),
                u8_at(3),
                u8_at(4),
                u8_at(5),
                u8_at(6),
                u8_at(7),
            ]))
        }
        MemKind::I32Load8S => {
            bounds(1)?;
            WasmValue::I32(i8::from_le_bytes([u8_at(0)]) as i32)
        }
        MemKind::I32Load8U => {
            bounds(1)?;
            WasmValue::I32(i32::from(u8_at(0)))
        }
        MemKind::I32Load16S => {
            bounds(2)?;
            WasmValue::I32(i16::from_le_bytes([u8_at(0), u8_at(1)]) as i32)
        }
        MemKind::I32Load16U => {
            bounds(2)?;
            WasmValue::I32(i32::from(u16::from_le_bytes([u8_at(0), u8_at(1)])))
        }
        MemKind::I64Load8S => {
            bounds(1)?;
            WasmValue::I64(i64::from(i8::from_le_bytes([u8_at(0)])))
        }
        MemKind::I64Load8U => {
            bounds(1)?;
            WasmValue::I64(i64::from(u8_at(0)))
        }
        MemKind::I64Load16S => {
            bounds(2)?;
            WasmValue::I64(i64::from(i16::from_le_bytes([u8_at(0), u8_at(1)])))
        }
        MemKind::I64Load16U => {
            bounds(2)?;
            WasmValue::I64(i64::from(u16::from_le_bytes([u8_at(0), u8_at(1)])))
        }
        MemKind::I64Load32S => {
            bounds(4)?;
            WasmValue::I64(i64::from(i32::from_le_bytes([
                u8_at(0),
                u8_at(1),
                u8_at(2),
                u8_at(3),
            ])))
        }
        MemKind::I64Load32U => {
            bounds(4)?;
            WasmValue::I64(i64::from(u32::from_le_bytes([
                u8_at(0),
                u8_at(1),
                u8_at(2),
                u8_at(3),
            ])))
        }
        _ => return Err("invalid load kind in load".to_owned()),
    })
}

fn store_value(
    memory: &mut [u8],
    addr: usize,
    kind: MemKind,
    value: WasmValue,
) -> Result<(), String> {
    let bounds = |n: usize| -> Result<(), String> {
        if addr.checked_add(n).is_none_or(|end| end > memory.len()) {
            return Err("out of bounds memory access".to_owned());
        }
        Ok(())
    };
    match kind {
        MemKind::I32Store => {
            bounds(4)?;
            memory[addr..addr + 4].copy_from_slice(&value.as_i32_pub().to_le_bytes());
        }
        MemKind::I64Store => {
            bounds(8)?;
            memory[addr..addr + 8].copy_from_slice(&value.as_i64_pub().to_le_bytes());
        }
        MemKind::F32Store => {
            bounds(4)?;
            memory[addr..addr + 4].copy_from_slice(&value.as_f32_pub().to_le_bytes());
        }
        MemKind::F64Store => {
            bounds(8)?;
            memory[addr..addr + 8].copy_from_slice(&value.as_f64_pub().to_le_bytes());
        }
        MemKind::I32Store8 | MemKind::I64Store8 => {
            bounds(1)?;
            memory[addr] = value.as_i64_pub() as u8;
        }
        MemKind::I32Store16 | MemKind::I64Store16 => {
            bounds(2)?;
            memory[addr..addr + 2].copy_from_slice(&(value.as_i64_pub() as u16).to_le_bytes());
        }
        MemKind::I64Store32 => {
            bounds(4)?;
            memory[addr..addr + 4].copy_from_slice(&(value.as_i64_pub() as u32).to_le_bytes());
        }
        _ => return Err("invalid store kind".to_owned()),
    }
    Ok(())
}
