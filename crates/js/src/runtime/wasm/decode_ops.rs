//! Instruction expression decoder for W3C WebAssembly Core 1.0 MVP (§5.4).

use super::cursor::Cursor;
use super::ops::{MemArg, Op, WasmError};

const MAX_EXPRESSION_OPS: usize = 250_000;
const MAX_BR_TABLE_TARGETS: usize = 65_536;

fn read_mem_arg(cursor: &mut Cursor<'_>) -> Result<MemArg, WasmError> {
    let _align = cursor.read_u32_leb()?;
    let offset = cursor.read_u32_leb()?;
    Ok(MemArg { _align, offset })
}

/// Decodes a Wasm expression terminated by its matching top-level `end` (`0x0b`).
pub(crate) fn decode_expr(cursor: &mut Cursor<'_>) -> Result<Vec<Op>, WasmError> {
    let mut ops = Vec::new();
    let mut depth: usize = 0;
    loop {
        if ops.len() >= MAX_EXPRESSION_OPS {
            return Err(WasmError::Compile(
                "function exceeds instruction limit".into(),
            ));
        }
        let op = decode_one_op(cursor)?;
        match &op {
            Op::Block(_) | Op::Loop(_) | Op::If(_) => depth += 1,
            Op::End => {
                ops.push(op);
                if depth == 0 {
                    return Ok(ops);
                }
                depth -= 1;
                continue;
            }
            _ => {}
        }
        ops.push(op);
    }
}

fn decode_one_op(cursor: &mut Cursor<'_>) -> Result<Op, WasmError> {
    let byte = cursor.read_u8()?;
    match byte {
        0x00 => Ok(Op::Unreachable),
        0x01 => Ok(Op::Nop),
        0x02 => Ok(Op::Block(cursor.read_block_type()?)),
        0x03 => Ok(Op::Loop(cursor.read_block_type()?)),
        0x04 => Ok(Op::If(cursor.read_block_type()?)),
        0x05 => Ok(Op::Else),
        0x0b => Ok(Op::End),
        0x0c => Ok(Op::Br(cursor.read_u32_leb()?)),
        0x0d => Ok(Op::BrIf(cursor.read_u32_leb()?)),
        0x0e => {
            let count = cursor.read_u32_leb()? as usize;
            if count > MAX_BR_TABLE_TARGETS {
                return Err(WasmError::Compile("br_table exceeds target cap".into()));
            }
            let mut targets = Vec::with_capacity(count);
            for _ in 0..count {
                targets.push(cursor.read_u32_leb()?);
            }
            let default = cursor.read_u32_leb()?;
            Ok(Op::BrTable(targets, default))
        }
        0x0f => Ok(Op::Return),
        0x10 => Ok(Op::Call(cursor.read_u32_leb()?)),
        0x11 => {
            let type_idx = cursor.read_u32_leb()?;
            if cursor.read_u8()? != 0x00 {
                return Err(WasmError::Compile(
                    "invalid call_indirect table index".into(),
                ));
            }
            Ok(Op::CallIndirect(type_idx))
        }
        0x1a => Ok(Op::Drop),
        0x1b => Ok(Op::Select),
        0x20 => Ok(Op::LocalGet(cursor.read_u32_leb()?)),
        0x21 => Ok(Op::LocalSet(cursor.read_u32_leb()?)),
        0x22 => Ok(Op::LocalTee(cursor.read_u32_leb()?)),
        0x23 => Ok(Op::GlobalGet(cursor.read_u32_leb()?)),
        0x24 => Ok(Op::GlobalSet(cursor.read_u32_leb()?)),
        0x28..=0x3e => decode_memory_op(byte, cursor),
        0x3f => {
            if cursor.read_u8()? != 0x00 {
                return Err(WasmError::Compile("invalid memory.size byte".into()));
            }
            Ok(Op::MemorySize)
        }
        0x40 => {
            if cursor.read_u8()? != 0x00 {
                return Err(WasmError::Compile("invalid memory.grow byte".into()));
            }
            Ok(Op::MemoryGrow)
        }
        0x41 => Ok(Op::I32Const(cursor.read_i32_leb()?)),
        0x42 => Ok(Op::I64Const(cursor.read_i64_leb()?)),
        0x43 => Ok(Op::F32Const(cursor.read_f32()?)),
        0x44 => Ok(Op::F64Const(cursor.read_f64()?)),
        0x45..=0xbf => Ok(Op::Numeric(byte)),
        other => Err(WasmError::Compile(format!("invalid opcode 0x{other:02x}"))),
    }
}

fn decode_memory_op(byte: u8, cursor: &mut Cursor<'_>) -> Result<Op, WasmError> {
    let arg = read_mem_arg(cursor)?;
    match byte {
        0x28 => Ok(Op::I32Load(arg)),
        0x29 => Ok(Op::I64Load(arg)),
        0x2a => Ok(Op::F32Load(arg)),
        0x2b => Ok(Op::F64Load(arg)),
        0x2c => Ok(Op::I32Load8S(arg)),
        0x2d => Ok(Op::I32Load8U(arg)),
        0x2e => Ok(Op::I32Load16S(arg)),
        0x2f => Ok(Op::I32Load16U(arg)),
        0x30 => Ok(Op::I64Load8S(arg)),
        0x31 => Ok(Op::I64Load8U(arg)),
        0x32 => Ok(Op::I64Load16S(arg)),
        0x33 => Ok(Op::I64Load16U(arg)),
        0x34 => Ok(Op::I64Load32S(arg)),
        0x35 => Ok(Op::I64Load32U(arg)),
        0x36 => Ok(Op::I32Store(arg)),
        0x37 => Ok(Op::I64Store(arg)),
        0x38 => Ok(Op::F32Store(arg)),
        0x39 => Ok(Op::F64Store(arg)),
        0x3a => Ok(Op::I32Store8(arg)),
        0x3b => Ok(Op::I32Store16(arg)),
        0x3c => Ok(Op::I64Store8(arg)),
        0x3d => Ok(Op::I64Store16(arg)),
        0x3e => Ok(Op::I64Store32(arg)),
        _ => Err(WasmError::Compile(format!("invalid mem op 0x{byte:02x}"))),
    }
}
