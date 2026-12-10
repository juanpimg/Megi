//! Execution loop for the MVP wasm interpreter (`wasm_interp`).

use super::wasm_interp::{
    FuncBody, MemKind, Module, Op, ValType, WasmInstance, WasmValue, func_type_of,
    imported_func_count,
};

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

fn pop(stack: &mut Vec<WasmValue>) -> Result<WasmValue, String> {
    stack.pop().ok_or_else(|| "wasm stack underflow".to_owned())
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

trait WasmValueExt {
    fn as_i32_pub(&self) -> i32;
    fn as_i64_pub(&self) -> i64;
    fn as_f32_pub(&self) -> f32;
    fn as_f64_pub(&self) -> f64;
}

impl WasmValueExt for WasmValue {
    fn as_i32_pub(&self) -> i32 {
        (*self).as_i32()
    }
    fn as_i64_pub(&self) -> i64 {
        (*self).as_i64()
    }
    fn as_f32_pub(&self) -> f32 {
        (*self).as_f32()
    }
    fn as_f64_pub(&self) -> f64 {
        (*self).as_f64()
    }
}

fn exec_numeric(stack: &mut Vec<WasmValue>, code: u16) -> Result<(), String> {
    macro_rules! bin_i32 {
        ($op:expr) => {{
            let b = pop(stack)?.as_i32_pub();
            let a = pop(stack)?.as_i32_pub();
            stack.push(WasmValue::I32($op(a, b)));
        }};
    }
    macro_rules! bin_i64 {
        ($op:expr) => {{
            let b = pop(stack)?.as_i64_pub();
            let a = pop(stack)?.as_i64_pub();
            stack.push(WasmValue::I64($op(a, b)));
        }};
    }
    macro_rules! un_i32 {
        ($op:expr) => {{
            let a = pop(stack)?.as_i32_pub();
            stack.push(WasmValue::I32($op(a)));
        }};
    }
    macro_rules! un_i64 {
        ($op:expr) => {{
            let a = pop(stack)?.as_i64_pub();
            stack.push(WasmValue::I64($op(a)));
        }};
    }
    macro_rules! cmp_i32 {
        ($op:expr) => {{
            let b = pop(stack)?.as_i32_pub();
            let a = pop(stack)?.as_i32_pub();
            stack.push(WasmValue::I32(i32::from($op(a, b))));
        }};
    }
    macro_rules! cmp_i64 {
        ($op:expr) => {{
            let b = pop(stack)?.as_i64_pub();
            let a = pop(stack)?.as_i64_pub();
            stack.push(WasmValue::I32(i32::from($op(a, b))));
        }};
    }
    macro_rules! bin_f64 {
        ($op:expr) => {{
            let b = pop(stack)?.as_f64_pub();
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::F64($op(a, b)));
        }};
    }
    macro_rules! bin_f32 {
        ($op:expr) => {{
            let b = pop(stack)?.as_f32_pub();
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::F32($op(a, b)));
        }};
    }
    macro_rules! cmp_f64 {
        ($op:expr) => {{
            let b = pop(stack)?.as_f64_pub();
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::I32(i32::from($op(a, b))));
        }};
    }
    macro_rules! cmp_f32 {
        ($op:expr) => {{
            let b = pop(stack)?.as_f32_pub();
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::I32(i32::from($op(a, b))));
        }};
    }
    match code {
        0x45 => {
            let a = pop(stack)?.as_i32_pub();
            stack.push(WasmValue::I32(i32::from(a == 0)));
        }
        0x46 => cmp_i32!(|a: i32, b: i32| a == b),
        0x47 => cmp_i32!(|a: i32, b: i32| a != b),
        0x48 => cmp_i32!(|a: i32, b: i32| a < b),
        0x49 => cmp_i32!(|a: i32, b: i32| (a as u32) < (b as u32)),
        0x4A => cmp_i32!(|a: i32, b: i32| a > b),
        0x4B => cmp_i32!(|a: i32, b: i32| (a as u32) > (b as u32)),
        0x4C => cmp_i32!(|a: i32, b: i32| a <= b),
        0x4D => cmp_i32!(|a: i32, b: i32| (a as u32) <= (b as u32)),
        0x4E => cmp_i32!(|a: i32, b: i32| a >= b),
        0x4F => cmp_i32!(|a: i32, b: i32| (a as u32) >= (b as u32)),
        0x50 => {
            let a = pop(stack)?.as_i64_pub();
            stack.push(WasmValue::I32(i32::from(a == 0)));
        }
        0x51 => cmp_i64!(|a: i64, b: i64| a == b),
        0x52 => cmp_i64!(|a: i64, b: i64| a != b),
        0x53 => cmp_i64!(|a: i64, b: i64| a < b),
        0x54 => cmp_i64!(|a: i64, b: i64| (a as u64) < (b as u64)),
        0x55 => cmp_i64!(|a: i64, b: i64| a > b),
        0x56 => cmp_i64!(|a: i64, b: i64| (a as u64) > (b as u64)),
        0x57 => cmp_i64!(|a: i64, b: i64| a <= b),
        0x58 => cmp_i64!(|a: i64, b: i64| (a as u64) <= (b as u64)),
        0x59 => cmp_i64!(|a: i64, b: i64| a >= b),
        0x5A => cmp_i64!(|a: i64, b: i64| (a as u64) >= (b as u64)),
        0x5B => cmp_f32!(|a: f32, b: f32| a == b),
        0x5C => cmp_f32!(|a: f32, b: f32| a != b),
        0x5D => cmp_f32!(|a: f32, b: f32| a < b),
        0x5E => cmp_f32!(|a: f32, b: f32| a > b),
        0x5F => cmp_f32!(|a: f32, b: f32| a <= b),
        0x60 => cmp_f32!(|a: f32, b: f32| a >= b),
        0x61 => cmp_f64!(|a: f64, b: f64| a == b),
        0x62 => cmp_f64!(|a: f64, b: f64| a != b),
        0x63 => cmp_f64!(|a: f64, b: f64| a < b),
        0x64 => cmp_f64!(|a: f64, b: f64| a > b),
        0x65 => cmp_f64!(|a: f64, b: f64| a <= b),
        0x66 => cmp_f64!(|a: f64, b: f64| a >= b),
        0x67 => un_i32!(|a: i32| a.leading_zeros() as i32),
        0x68 => un_i32!(|a: i32| a.trailing_zeros() as i32),
        0x69 => un_i32!(|a: i32| a.count_ones() as i32),
        0x6A => bin_i32!(|a: i32, b: i32| a.wrapping_add(b)),
        0x6B => bin_i32!(|a: i32, b: i32| a.wrapping_sub(b)),
        0x6C => bin_i32!(|a: i32, b: i32| a.wrapping_mul(b)),
        0x6D => {
            let b = pop(stack)?.as_i32_pub();
            let a = pop(stack)?.as_i32_pub();
            if b == 0 {
                return Err("integer divide by zero".to_owned());
            }
            stack.push(WasmValue::I32(a.wrapping_div(b)));
        }
        0x6E => {
            let b = pop(stack)?.as_i32_pub();
            let a = pop(stack)?.as_i32_pub();
            if b == 0 {
                return Err("integer divide by zero".to_owned());
            }
            stack.push(WasmValue::I32(((a as u32) / (b as u32)) as i32));
        }
        0x6F => {
            let b = pop(stack)?.as_i32_pub();
            let a = pop(stack)?.as_i32_pub();
            if b == 0 {
                return Err("integer divide by zero".to_owned());
            }
            stack.push(WasmValue::I32(a.wrapping_rem(b)));
        }
        0x70 => {
            let b = pop(stack)?.as_i32_pub();
            let a = pop(stack)?.as_i32_pub();
            if b == 0 {
                return Err("integer divide by zero".to_owned());
            }
            stack.push(WasmValue::I32(((a as u32) % (b as u32)) as i32));
        }
        0x71 => bin_i32!(|a: i32, b: i32| a & b),
        0x72 => bin_i32!(|a: i32, b: i32| a | b),
        0x73 => bin_i32!(|a: i32, b: i32| a ^ b),
        0x74 => bin_i32!(|a: i32, b: i32| a.wrapping_shl((b & 31) as u32)),
        0x75 => bin_i32!(|a: i32, b: i32| a.wrapping_shr((b & 31) as u32)),
        0x76 => bin_i32!(|a: i32, b: i32| ((a as u32).wrapping_shr((b & 31) as u32)) as i32),
        0x77 => bin_i32!(|a: i32, b: i32| a.rotate_left((b & 31) as u32)),
        0x78 => bin_i32!(|a: i32, b: i32| a.rotate_right((b & 31) as u32)),
        0x79 => un_i64!(|a: i64| a.leading_zeros() as i64),
        0x7A => un_i64!(|a: i64| a.trailing_zeros() as i64),
        0x7B => un_i64!(|a: i64| a.count_ones() as i64),
        0x7C => bin_i64!(|a: i64, b: i64| a.wrapping_add(b)),
        0x7D => bin_i64!(|a: i64, b: i64| a.wrapping_sub(b)),
        0x7E => bin_i64!(|a: i64, b: i64| a.wrapping_mul(b)),
        0x7F => {
            let b = pop(stack)?.as_i64_pub();
            let a = pop(stack)?.as_i64_pub();
            if b == 0 {
                return Err("integer divide by zero".to_owned());
            }
            stack.push(WasmValue::I64(a.wrapping_div(b)));
        }
        0x80 => {
            let b = pop(stack)?.as_i64_pub();
            let a = pop(stack)?.as_i64_pub();
            if b == 0 {
                return Err("integer divide by zero".to_owned());
            }
            stack.push(WasmValue::I64(((a as u64) / (b as u64)) as i64));
        }
        0x81 => {
            let b = pop(stack)?.as_i64_pub();
            let a = pop(stack)?.as_i64_pub();
            if b == 0 {
                return Err("integer divide by zero".to_owned());
            }
            stack.push(WasmValue::I64(a.wrapping_rem(b)));
        }
        0x82 => {
            let b = pop(stack)?.as_i64_pub();
            let a = pop(stack)?.as_i64_pub();
            if b == 0 {
                return Err("integer divide by zero".to_owned());
            }
            stack.push(WasmValue::I64(((a as u64) % (b as u64)) as i64));
        }
        0x83 => bin_i64!(|a: i64, b: i64| a & b),
        0x84 => bin_i64!(|a: i64, b: i64| a | b),
        0x85 => bin_i64!(|a: i64, b: i64| a ^ b),
        0x86 => bin_i64!(|a: i64, b: i64| a.wrapping_shl((b & 63) as u32)),
        0x87 => bin_i64!(|a: i64, b: i64| a.wrapping_shr((b & 63) as u32)),
        0x88 => bin_i64!(|a: i64, b: i64| ((a as u64).wrapping_shr((b & 63) as u32)) as i64),
        0x89 => bin_i64!(|a: i64, b: i64| a.rotate_left((b & 63) as u32)),
        0x8A => bin_i64!(|a: i64, b: i64| a.rotate_right((b & 63) as u32)),
        0x8B => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::F32(a.abs()));
        }
        0x8C => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::F32(-a));
        }
        0x8D => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::F32(a.ceil()));
        }
        0x8E => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::F32(a.floor()));
        }
        0x8F => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::F32(a.trunc()));
        }
        0x90 => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::F32(a.round_ties_even()));
        }
        0x91 => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::F32(a.sqrt()));
        }
        0x92 => bin_f32!(|a: f32, b: f32| a + b),
        0x93 => bin_f32!(|a: f32, b: f32| a - b),
        0x94 => bin_f32!(|a: f32, b: f32| a * b),
        0x95 => bin_f32!(|a: f32, b: f32| a / b),
        0x96 => bin_f32!(|a: f32, b: f32| a.min(b)),
        0x97 => bin_f32!(|a: f32, b: f32| a.max(b)),
        0x98 => bin_f32!(|a: f32, b: f32| a.copysign(b)),
        0x99 => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::F64(a.abs()));
        }
        0x9A => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::F64(-a));
        }
        0x9B => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::F64(a.ceil()));
        }
        0x9C => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::F64(a.floor()));
        }
        0x9D => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::F64(a.trunc()));
        }
        0x9E => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::F64(a.round_ties_even()));
        }
        0x9F => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::F64(a.sqrt()));
        }
        0xA0 => bin_f64!(|a: f64, b: f64| a + b),
        0xA1 => bin_f64!(|a: f64, b: f64| a - b),
        0xA2 => bin_f64!(|a: f64, b: f64| a * b),
        0xA3 => bin_f64!(|a: f64, b: f64| a / b),
        0xA4 => bin_f64!(|a: f64, b: f64| a.min(b)),
        0xA5 => bin_f64!(|a: f64, b: f64| a.max(b)),
        0xA6 => bin_f64!(|a: f64, b: f64| a.copysign(b)),
        0xA7 => {
            let a = pop(stack)?.as_i64_pub();
            stack.push(WasmValue::I32(a as i32));
        }
        0xA8 => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::I32(a as i32));
        }
        0xA9 => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::I32(a as u32 as i32));
        }
        0xAA => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::I32(a as i32));
        }
        0xAB => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::I32(a as u32 as i32));
        }
        0xAC => {
            let a = pop(stack)?.as_i32_pub();
            stack.push(WasmValue::I64(i64::from(a)));
        }
        0xAD => {
            let a = pop(stack)?.as_i32_pub();
            stack.push(WasmValue::I64(i64::from(a as u32)));
        }
        0xAE => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::I64(a as i64));
        }
        0xAF => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::I64(a as u64 as i64));
        }
        0xB0 => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::I64(a as i64));
        }
        0xB1 => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::I64(a as u64 as i64));
        }
        0xB2 => {
            let a = pop(stack)?.as_i32_pub();
            stack.push(WasmValue::F32(a as f32));
        }
        0xB3 => {
            let a = pop(stack)?.as_i32_pub();
            stack.push(WasmValue::F32(a as u32 as f32));
        }
        0xB4 => {
            let a = pop(stack)?.as_i64_pub();
            stack.push(WasmValue::F32(a as f32));
        }
        0xB5 => {
            let a = pop(stack)?.as_i64_pub();
            stack.push(WasmValue::F32(a as u64 as f32));
        }
        0xB6 => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::F32(a as f32));
        }
        0xB7 => {
            let a = pop(stack)?.as_i32_pub();
            stack.push(WasmValue::F64(f64::from(a)));
        }
        0xB8 => {
            let a = pop(stack)?.as_i32_pub();
            stack.push(WasmValue::F64(f64::from(a as u32)));
        }
        0xB9 => {
            let a = pop(stack)?.as_i64_pub();
            stack.push(WasmValue::F64(a as f64));
        }
        0xBA => {
            let a = pop(stack)?.as_i64_pub();
            stack.push(WasmValue::F64(a as u64 as f64));
        }
        0xBB => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::F64(f64::from(a)));
        }
        0xBC => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::I32(a.to_bits() as i32));
        }
        0xBD => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::I64(a.to_bits() as i64));
        }
        0xBE => {
            let a = pop(stack)?.as_i32_pub();
            stack.push(WasmValue::F32(f32::from_bits(a as u32)));
        }
        0xBF => {
            let a = pop(stack)?.as_i64_pub();
            stack.push(WasmValue::F64(f64::from_bits(a as u64)));
        }
        // trunc_sat (0xFC 0..7): saturating float->int truncations.
        0x100..=0x107 => {
            let a = pop(stack)?;
            let f = a.as_f64_pub();
            stack.push(match code {
                0x100 => WasmValue::I32(clamp_i32(f)),
                0x101 => WasmValue::I32(clamp_u32(f) as i32),
                0x102 => WasmValue::I64(clamp_i64(f)),
                0x103 => WasmValue::I64(clamp_u64(f) as i64),
                0x104 => WasmValue::I32(clamp_i32(f)),
                0x105 => WasmValue::I32(clamp_u32(f) as i32),
                0x106 => WasmValue::I64(clamp_i64(f)),
                _ => WasmValue::I64(clamp_u64(f) as i64),
            });
        }
        _ => return Err(format!("unsupported wasm numeric opcode 0x{code:02x}")),
    }
    Ok(())
}

fn clamp_i32(f: f64) -> i32 {
    if f.is_nan() {
        0
    } else {
        f.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    }
}
fn clamp_u32(f: f64) -> u32 {
    if f.is_nan() || f <= 0.0 {
        0
    } else if f >= f64::from(u32::MAX) {
        u32::MAX
    } else {
        f as u32
    }
}
fn clamp_i64(f: f64) -> i64 {
    if f.is_nan() {
        0
    } else {
        f.clamp(i64::MIN as f64, i64::MAX as f64) as i64
    }
}
fn clamp_u64(f: f64) -> u64 {
    if f.is_nan() || f <= 0.0 {
        0
    } else if f >= u64::MAX as f64 {
        u64::MAX
    } else {
        f as u64
    }
}
