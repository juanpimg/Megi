//! WebAssembly binary decoding (sections, constant expressions, opcode
//! stream with resolved jump targets).

use super::wasm_types::*;

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn byte(&mut self) -> Result<u8, String> {
        let b = *self
            .bytes
            .get(self.pos)
            .ok_or("unexpected end of wasm module")?;
        self.pos += 1;
        Ok(b)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|e| *e <= self.bytes.len())
            .ok_or("wasm section overruns module")?;
        let out = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(out)
    }
    fn uleb(&mut self) -> Result<u64, String> {
        let mut result: u64 = 0;
        let mut shift = 0;
        loop {
            let b = self.byte()?;
            if shift >= 64 {
                return Err("LEB128 overflow".to_owned());
            }
            result |= u64::from(b & 0x7F) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                return Ok(result);
            }
        }
    }
    fn sleb(&mut self) -> Result<i64, String> {
        let mut result: i64 = 0;
        let mut shift = 0;
        loop {
            let b = self.byte()?;
            if shift >= 64 {
                return Err("LEB128 overflow".to_owned());
            }
            result |= i64::from(b & 0x7F) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                if shift < 64 && (b & 0x40) != 0 {
                    result |= -1_i64 << shift;
                }
                return Ok(result);
            }
        }
    }
    fn name(&mut self) -> Result<String, String> {
        let len = self.uleb()? as usize;
        let raw = self.take(len)?;
        String::from_utf8(raw.to_vec()).map_err(|_| "invalid UTF-8 in wasm name".to_owned())
    }
    fn valtypes(&mut self) -> Result<Vec<ValType>, String> {
        let count = self.uleb()? as usize;
        let mut out = Vec::with_capacity(count.min(1_000_000));
        for _ in 0..count {
            out.push(ValType::from_byte(self.byte()?)?);
        }
        Ok(out)
    }
    fn limits(&mut self) -> Result<(u32, u32), String> {
        let flags = self.byte()?;
        let min = self.uleb()? as u32;
        let max = if flags & 1 != 0 {
            self.uleb()? as u32
        } else {
            0
        };
        Ok((min, max))
    }
    fn block_type(&mut self) -> Result<Vec<ValType>, String> {
        let code = self.sleb()?;
        if code == -64 {
            Ok(Vec::new())
        } else if code < 0 {
            Ok(vec![ValType::from_byte(code as u8)?])
        } else {
            Err(format!("unsupported block type index {code}"))
        }
    }
}

fn read_const_expr(cur: &mut Cursor<'_>) -> Result<Vec<u8>, String> {
    let start = cur.pos;
    loop {
        match cur.byte()? {
            0x0B => break,
            0x41 => {
                cur.sleb()?;
            }
            0x42 => {
                cur.sleb()?;
            }
            0x43 => {
                cur.take(4)?;
            }
            0x44 => {
                cur.take(8)?;
            }
            0x23 => {
                cur.uleb()?;
            }
            other => {
                return Err(format!(
                    "unsupported constant expression opcode 0x{other:02x}"
                ));
            }
        }
    }
    Ok(cur.bytes[start..cur.pos].to_vec())
}

pub(super) fn eval_const_expr(expr: &[u8], globals: &[WasmValue]) -> Result<WasmValue, String> {
    let mut cur = Cursor {
        bytes: expr,
        pos: 0,
    };
    let value = match cur.byte()? {
        0x41 => WasmValue::I32(cur.sleb()? as i32),
        0x42 => WasmValue::I64(cur.sleb()?),
        0x43 => {
            let b = cur.take(4)?;
            WasmValue::F32(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }
        0x44 => {
            let b = cur.take(8)?;
            WasmValue::F64(f64::from_le_bytes([
                b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
            ]))
        }
        0x23 => {
            let idx = cur.uleb()? as usize;
            *globals
                .get(idx)
                .ok_or("global.get out of range in const expr")?
        }
        other => return Err(format!("unsupported const expr opcode 0x{other:02x}")),
    };
    Ok(value)
}

/// Decodes a wasm binary module (MVP sections). Errors are plain messages
/// the JS glue wraps as CompileError.
pub(super) fn decode_module(bytes: &[u8]) -> Result<Module, String> {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" || bytes[4] != 1 {
        return Err("invalid wasm magic or version".to_owned());
    }
    let mut cur = Cursor { bytes, pos: 8 };
    let mut module = Module {
        types: Vec::new(),
        imports: Vec::new(),
        func_types: Vec::new(),
        mem_min: 0,
        imported_memories: 0,
        globals: Vec::new(),
        imported_globals: Vec::new(),
        exports: Vec::new(),
        start: None,
        code: Vec::new(),
        datas: Vec::new(),
    };
    while cur.pos < bytes.len() {
        let id = cur.byte()?;
        let size = cur.uleb()? as usize;
        let section_end = cur
            .pos
            .checked_add(size)
            .filter(|e| *e <= bytes.len())
            .ok_or("wasm section overruns module")?;
        match id {
            0 => {
                cur.pos = section_end;
            }
            1 => {
                let count = cur.uleb()?;
                for _ in 0..count {
                    if cur.byte()? != 0x60 {
                        return Err("only function types are supported".to_owned());
                    }
                    let params = cur.valtypes()?;
                    let results = cur.valtypes()?;
                    module.types.push(FuncType { params, results });
                }
            }
            2 => {
                let count = cur.uleb()?;
                for _ in 0..count {
                    let mod_name = cur.name()?;
                    let nm = cur.name()?;
                    let kind = match cur.byte()? {
                        0x00 => ImportKind::Func(cur.uleb()? as u32),
                        0x01 => {
                            let _ = cur.byte()?;
                            let _ = cur.limits()?;
                            module.imported_memories += 1;
                            ImportKind::Memory
                        }
                        0x02 => {
                            let _ = cur.byte()?;
                            let _ = cur.limits()?;
                            ImportKind::Table
                        }
                        0x03 => {
                            let ty = ValType::from_byte(cur.byte()?)?;
                            let mutable = cur.byte()? != 0;
                            module.imported_globals.push((ty, mutable));
                            ImportKind::Global(ty, mutable)
                        }
                        other => return Err(format!("unsupported import kind {other}")),
                    };
                    module.imports.push(ImportDesc {
                        module: mod_name,
                        name: nm,
                        kind,
                    });
                }
            }
            3 => {
                let count = cur.uleb()?;
                for _ in 0..count {
                    module.func_types.push(cur.uleb()? as u32);
                }
            }
            4 => {
                let count = cur.uleb()?;
                for _ in 0..count {
                    let _ = cur.byte()?;
                    let _ = cur.limits()?;
                }
            }
            5 => {
                let count = cur.uleb()?;
                for _ in 0..count {
                    let (min, _) = cur.limits()?;
                    module.mem_min = min;
                }
            }
            6 => {
                let count = cur.uleb()?;
                for _ in 0..count {
                    let ty = ValType::from_byte(cur.byte()?)?;
                    let mutable = cur.byte()? != 0;
                    let expr = read_const_expr(&mut cur)?;
                    module.globals.push(GlobalInit { ty, mutable, expr });
                }
            }
            7 => {
                let count = cur.uleb()?;
                for _ in 0..count {
                    let name = cur.name()?;
                    let kind = match cur.byte()? {
                        0x00 => ExportKind::Func(cur.uleb()? as u32),
                        0x01 => ExportKind::Table(cur.uleb()? as u32),
                        0x02 => ExportKind::Memory(cur.uleb()? as u32),
                        0x03 => ExportKind::Global(cur.uleb()? as u32),
                        other => return Err(format!("unsupported export kind {other}")),
                    };
                    module.exports.push((name, kind));
                }
            }
            8 => {
                module.start = Some(cur.uleb()? as u32);
            }
            9 => {
                cur.pos = section_end;
            }
            10 => {
                let count = cur.uleb()?;
                for _ in 0..count {
                    let body_size = cur.uleb()? as usize;
                    let body_end = cur
                        .pos
                        .checked_add(body_size)
                        .ok_or("code body overruns module")?;
                    let locals = {
                        let runs = cur.uleb()?;
                        let mut locals = Vec::new();
                        for _ in 0..runs {
                            let n = cur.uleb()? as usize;
                            let ty = ValType::from_byte(cur.byte()?)?;
                            locals.resize(locals.len() + n, ty);
                        }
                        locals
                    };
                    let ops = decode_ops(&mut cur)?;
                    if cur.pos != body_end {
                        return Err("code body size mismatch".to_owned());
                    }
                    module.code.push(FuncBody { locals, ops });
                }
            }
            11 => {
                let count = cur.uleb()?;
                for _ in 0..count {
                    let flag = cur.uleb()?;
                    let (mem_index, offset_expr) = if flag == 0 {
                        (0, read_const_expr(&mut cur)?)
                    } else if flag == 1 {
                        return Err("passive data segments are not supported".to_owned());
                    } else if flag == 2 {
                        let mi = cur.uleb()? as u32;
                        (mi, read_const_expr(&mut cur)?)
                    } else {
                        return Err(format!("unsupported data segment kind {flag}"));
                    };
                    let len = cur.uleb()? as usize;
                    let data = cur.take(len)?.to_vec();
                    module.datas.push(DataSegment {
                        mem_index,
                        offset_expr,
                        bytes: data,
                    });
                }
            }
            other => return Err(format!("unsupported wasm section {other}")),
        }
        if cur.pos > section_end {
            return Err("wasm section parse overran its size".to_owned());
        }
        cur.pos = section_end;
    }
    Ok(module)
}

fn decode_ops(cur: &mut Cursor<'_>) -> Result<Vec<Op>, String> {
    let mut ops: Vec<Op> = Vec::new();
    // Matching stack for block/loop/if: (op index, kind, else index)
    let mut blocks: Vec<(usize, u8, Option<usize>)> = Vec::new();
    loop {
        let opcode = cur.byte()?;
        match opcode {
            0x00 => ops.push(Op::Unreachable),
            0x01 => ops.push(Op::Nop),
            0x02..=0x04 => {
                let _ = cur.block_type()?;
                let idx = ops.len();
                blocks.push((idx, opcode, None));
                ops.push(match opcode {
                    0x02 => Op::Block { end: usize::MAX },
                    0x03 => Op::Loop { end: usize::MAX },
                    _ => Op::If {
                        else_pc: None,
                        end: usize::MAX,
                    },
                });
            }
            0x05 => {
                let Some((if_idx, 0x04, _)) = blocks.last().copied() else {
                    return Err("else without if".to_owned());
                };
                let else_idx = ops.len();
                if let Op::If { else_pc, .. } = &mut ops[if_idx] {
                    *else_pc = Some(else_idx);
                }
                if let Some(top) = blocks.last_mut() {
                    top.2 = Some(else_idx);
                }
                ops.push(Op::Else { end: usize::MAX });
            }
            0x0B => {
                let end_idx = ops.len();
                ops.push(Op::End);
                match blocks.pop() {
                    Some((idx, opcode, else_idx)) => {
                        match &mut ops[idx] {
                            Op::Block { end } | Op::Loop { end } => *end = end_idx,
                            Op::If { end, .. } => *end = end_idx,
                            _ => {}
                        }
                        if let Some(ei) = else_idx
                            && let Op::Else { end } = &mut ops[ei]
                        {
                            *end = end_idx;
                        }
                        let _ = opcode;
                    }
                    None => {
                        // Function-final end.
                        if cur.pos >= cur.bytes.len() {
                            return Ok(ops);
                        }
                    }
                }
            }
            0x0C => ops.push(Op::Br(cur.uleb()? as u32)),
            0x0D => ops.push(Op::BrIf(cur.uleb()? as u32)),
            0x0E => {
                let _count = cur.uleb()?;
                return Err("br_table is not supported".to_owned());
            }
            0x0F => ops.push(Op::Return),
            0x10 => ops.push(Op::Call(cur.uleb()? as u32)),
            0x11 => return Err("call_indirect is not supported".to_owned()),
            0x1A => ops.push(Op::Drop),
            0x1B => ops.push(Op::Select),
            0x20 => ops.push(Op::LocalGet(cur.uleb()? as u32)),
            0x21 => ops.push(Op::LocalSet(cur.uleb()? as u32)),
            0x22 => ops.push(Op::LocalTee(cur.uleb()? as u32)),
            0x23 => ops.push(Op::GlobalGet(cur.uleb()? as u32)),
            0x24 => ops.push(Op::GlobalSet(cur.uleb()? as u32)),
            0x28..=0x3E => {
                let kind = mem_kind(opcode);
                let _align = cur.uleb()?;
                let offset = cur.uleb()? as u32;
                if opcode >= 0x36 {
                    ops.push(Op::Store { kind, offset });
                } else {
                    ops.push(Op::Load { kind, offset });
                }
            }
            0x3F => {
                let _ = cur.byte()?;
                ops.push(Op::MemorySize);
            }
            0x40 => {
                let _ = cur.byte()?;
                ops.push(Op::MemoryGrow);
            }
            0x41 => ops.push(Op::I32Const(cur.sleb()? as i32)),
            0x42 => ops.push(Op::I64Const(cur.sleb()?)),
            0x43 => {
                let b = cur.take(4)?;
                ops.push(Op::F32Const(f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
            }
            0x44 => {
                let b = cur.take(8)?;
                ops.push(Op::F64Const(f64::from_le_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ])));
            }
            0x45..=0xBF => ops.push(Op::Numeric(u16::from(opcode))),
            0xFC => {
                let sub = cur.uleb()? as u16;
                if !(0..=7).contains(&sub) {
                    return Err(format!("unsupported wasm prefix op {sub}"));
                }
                ops.push(Op::Numeric(0x100 + sub));
            }
            other => return Err(format!("unsupported wasm opcode 0x{other:02x}")),
        }
    }
}

fn mem_kind(opcode: u8) -> MemKind {
    match opcode {
        0x28 => MemKind::I32Load,
        0x29 => MemKind::I64Load,
        0x2A => MemKind::F32Load,
        0x2B => MemKind::F64Load,
        0x2C => MemKind::I32Load8S,
        0x2D => MemKind::I32Load8U,
        0x2E => MemKind::I32Load16S,
        0x2F => MemKind::I32Load16U,
        0x30 => MemKind::I64Load8S,
        0x31 => MemKind::I64Load8U,
        0x32 => MemKind::I64Load16S,
        0x33 => MemKind::I64Load16U,
        0x34 => MemKind::I64Load32S,
        0x35 => MemKind::I64Load32U,
        0x36 => MemKind::I32Store,
        0x37 => MemKind::I64Store,
        0x38 => MemKind::F32Store,
        0x39 => MemKind::F64Store,
        0x3A => MemKind::I32Store8,
        0x3B => MemKind::I32Store16,
        0x3C => MemKind::I64Store8,
        0x3D => MemKind::I64Store16,
        0x3E => MemKind::I64Store32,
        _ => MemKind::I32Load,
    }
}
