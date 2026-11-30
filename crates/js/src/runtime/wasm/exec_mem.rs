//! Memory-operation helpers for the WebAssembly Core 1.0 interpreter (§4.4.7).

use super::memory::WasmMemory;
use super::ops::{MemArg, Op, WasmError, WasmValue};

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

fn pop_i64(stack: &mut Vec<WasmValue>) -> Result<i64, WasmError> {
    match pop_val(stack)? {
        WasmValue::I64(v) => Ok(v),
        _ => Err(WasmError::Runtime("expected i64 operand".into())),
    }
}

fn pop_f32(stack: &mut Vec<WasmValue>) -> Result<f32, WasmError> {
    match pop_val(stack)? {
        WasmValue::F32(v) => Ok(v),
        _ => Err(WasmError::Runtime("expected f32 operand".into())),
    }
}

fn pop_f64(stack: &mut Vec<WasmValue>) -> Result<f64, WasmError> {
    match pop_val(stack)? {
        WasmValue::F64(v) => Ok(v),
        _ => Err(WasmError::Runtime("expected f64 operand".into())),
    }
}

fn mem_slice(mem: &WasmMemory, base: i32, arg: MemArg, len: usize) -> Result<usize, WasmError> {
    let ea = u64::from(base as u32)
        .checked_add(u64::from(arg.offset))
        .ok_or_else(|| WasmError::Runtime("memory address overflow".into()))?;
    let end = ea
        .checked_add(len as u64)
        .ok_or_else(|| WasmError::Runtime("memory access overflow".into()))?;
    if end > mem.bytes().len() as u64 {
        return Err(WasmError::Runtime("out of bounds memory access".into()));
    }
    Ok(ea as usize)
}

/// Executes a single memory load/store/size/grow instruction against linear memory.
pub(crate) fn exec_memory_op(
    mem: &mut WasmMemory,
    op: &Op,
    values: &mut Vec<WasmValue>,
) -> Result<(), WasmError> {
    match op {
        Op::MemorySize => values.push(WasmValue::I32(mem.page_count() as i32)),
        Op::MemoryGrow => {
            let delta = pop_i32(values)? as u32;
            values.push(WasmValue::I32(mem.grow(delta)));
        }
        Op::I32Load(a) => load_val(values, mem, *a, 4, |b| {
            WasmValue::I32(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        })?,
        Op::I64Load(a) => load_val(values, mem, *a, 8, |b| {
            WasmValue::I64(i64::from_le_bytes([
                b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
            ]))
        })?,
        Op::F32Load(a) => load_val(values, mem, *a, 4, |b| {
            WasmValue::F32(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        })?,
        Op::F64Load(a) => load_val(values, mem, *a, 8, |b| {
            WasmValue::F64(f64::from_le_bytes([
                b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
            ]))
        })?,
        Op::I32Load8S(a) => load_val(values, mem, *a, 1, |b| {
            WasmValue::I32(i32::from(b[0] as i8))
        })?,
        Op::I32Load8U(a) => load_val(values, mem, *a, 1, |b| WasmValue::I32(i32::from(b[0])))?,
        Op::I32Load16S(a) => load_val(values, mem, *a, 2, |b| {
            WasmValue::I32(i32::from(i16::from_le_bytes([b[0], b[1]])))
        })?,
        Op::I32Load16U(a) => load_val(values, mem, *a, 2, |b| {
            WasmValue::I32(i32::from(u16::from_le_bytes([b[0], b[1]])))
        })?,
        Op::I64Load8S(a) => load_val(values, mem, *a, 1, |b| {
            WasmValue::I64(i64::from(b[0] as i8))
        })?,
        Op::I64Load8U(a) => load_val(values, mem, *a, 1, |b| WasmValue::I64(i64::from(b[0])))?,
        Op::I64Load16S(a) => load_val(values, mem, *a, 2, |b| {
            WasmValue::I64(i64::from(i16::from_le_bytes([b[0], b[1]])))
        })?,
        Op::I64Load16U(a) => load_val(values, mem, *a, 2, |b| {
            WasmValue::I64(i64::from(u16::from_le_bytes([b[0], b[1]])))
        })?,
        Op::I64Load32S(a) => load_val(values, mem, *a, 4, |b| {
            WasmValue::I64(i64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]])))
        })?,
        Op::I64Load32U(a) => load_val(values, mem, *a, 4, |b| {
            WasmValue::I64(i64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])))
        })?,
        Op::I32Store(a) => {
            let bytes = pop_i32(values)?.to_le_bytes();
            store_val(values, mem, *a, &bytes)?;
        }
        Op::I64Store(a) => {
            let bytes = pop_i64(values)?.to_le_bytes();
            store_val(values, mem, *a, &bytes)?;
        }
        Op::F32Store(a) => {
            let bytes = pop_f32(values)?.to_le_bytes();
            store_val(values, mem, *a, &bytes)?;
        }
        Op::F64Store(a) => {
            let bytes = pop_f64(values)?.to_le_bytes();
            store_val(values, mem, *a, &bytes)?;
        }
        Op::I32Store8(a) => {
            let byte = [pop_i32(values)? as u8];
            store_val(values, mem, *a, &byte)?;
        }
        Op::I32Store16(a) => {
            let bytes = (pop_i32(values)? as u16).to_le_bytes();
            store_val(values, mem, *a, &bytes)?;
        }
        Op::I64Store8(a) => {
            let byte = [pop_i64(values)? as u8];
            store_val(values, mem, *a, &byte)?;
        }
        Op::I64Store16(a) => {
            let bytes = (pop_i64(values)? as u16).to_le_bytes();
            store_val(values, mem, *a, &bytes)?;
        }
        Op::I64Store32(a) => {
            let bytes = (pop_i64(values)? as u32).to_le_bytes();
            store_val(values, mem, *a, &bytes)?;
        }
        _ => return Err(WasmError::Runtime("unsupported instruction".into())),
    }
    Ok(())
}

fn load_val(
    values: &mut Vec<WasmValue>,
    mem: &WasmMemory,
    arg: MemArg,
    width: usize,
    decode: fn(&[u8]) -> WasmValue,
) -> Result<(), WasmError> {
    let base = pop_i32(values)?;
    let addr = mem_slice(mem, base, arg, width)?;
    values.push(decode(&mem.bytes()[addr..addr + width]));
    Ok(())
}

fn store_val(
    values: &mut Vec<WasmValue>,
    mem: &mut WasmMemory,
    arg: MemArg,
    src: &[u8],
) -> Result<(), WasmError> {
    let base = pop_i32(values)?;
    let addr = mem_slice(mem, base, arg, src.len())?;
    mem.write_at(addr, src)
}
