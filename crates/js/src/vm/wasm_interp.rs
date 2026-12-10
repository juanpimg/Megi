//! Minimal WebAssembly MVP interpreter for the native VM (Core 1.0).
//!
//! Supports the type/import/function/table/memory/global/export/start/code/
//! data sections and the numeric/control/memory instruction subset real
//! compiler output needs. Unsupported features surface as typed errors at
//! decode/instantiate time instead of panicking.

use std::sync::Arc;

use super::value::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ValType {
    I32,
    I64,
    F32,
    F64,
}

impl ValType {
    fn from_byte(b: u8) -> Result<Self, String> {
        Ok(match b {
            0x7F => Self::I32,
            0x7E => Self::I64,
            0x7D => Self::F32,
            0x7C => Self::F64,
            _ => return Err(format!("unsupported wasm value type 0x{b:02x}")),
        })
    }
    pub(super) fn default_value(self) -> WasmValue {
        match self {
            Self::I32 => WasmValue::I32(0),
            Self::I64 => WasmValue::I64(0),
            Self::F32 => WasmValue::F32(0.0),
            Self::F64 => WasmValue::F64(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum WasmValue {
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
}

impl WasmValue {
    pub(super) fn from_js(value: Value, heap: &super::heap::Heap) -> Self {
        match value {
            Value::Int(i) => Self::I32(i),
            Value::Num(n) => {
                // Integral floats without a declared type arrive as f64; the
                // caller converts to the declared param type when needed.
                Self::F64(n)
            }
            other => Self::I64(other.to_f64(heap) as i64),
        }
    }
    pub(super) fn coerce(self, ty: ValType) -> Self {
        match (self, ty) {
            (WasmValue::I32(v), ValType::I32) => WasmValue::I32(v),
            (WasmValue::I64(v), ValType::I64) => WasmValue::I64(v),
            (WasmValue::F32(v), ValType::F32) => WasmValue::F32(v),
            (WasmValue::F64(v), ValType::F64) => WasmValue::F64(v),
            (WasmValue::I32(v), ValType::I64) => WasmValue::I64(i64::from(v)),
            (WasmValue::I32(v), ValType::F32) => WasmValue::F32(v as f32),
            (WasmValue::I32(v), ValType::F64) => WasmValue::F64(f64::from(v)),
            (WasmValue::I64(v), ValType::I32) => WasmValue::I32(v as i32),
            (WasmValue::I64(v), ValType::F32) => WasmValue::F32(v as f32),
            (WasmValue::I64(v), ValType::F64) => WasmValue::F64(v as f64),
            (WasmValue::F32(v), ValType::F64) => WasmValue::F64(f64::from(v)),
            (WasmValue::F64(v), ValType::F32) => WasmValue::F32(v as f32),
            (WasmValue::F32(v), ValType::I32) => WasmValue::I32(v as i32),
            (WasmValue::F64(v), ValType::I32) => WasmValue::I32(v as i32),
            (WasmValue::F32(v), ValType::I64) => WasmValue::I64(v as i64),
            (WasmValue::F64(v), ValType::I64) => WasmValue::I64(v as i64),
        }
    }
    pub(super) fn to_js(self) -> Value {
        match self {
            Self::I32(v) => Value::Int(v),
            Self::I64(v) => Value::from_f64(v as f64),
            Self::F32(v) => Value::from_f64(f64::from(v)),
            Self::F64(v) => Value::from_f64(v),
        }
    }
    pub(super) fn as_i32(self) -> i32 {
        match self {
            Self::I32(v) => v,
            Self::I64(v) => v as i32,
            Self::F32(v) => v as i32,
            Self::F64(v) => v as i32,
        }
    }
    pub(super) fn as_i64(self) -> i64 {
        match self {
            Self::I32(v) => i64::from(v),
            Self::I64(v) => v,
            Self::F32(v) => v as i64,
            Self::F64(v) => v as i64,
        }
    }
    pub(super) fn as_f64(self) -> f64 {
        match self {
            Self::I32(v) => f64::from(v),
            Self::I64(v) => v as f64,
            Self::F32(v) => f64::from(v),
            Self::F64(v) => v,
        }
    }
    pub(super) fn as_f32(self) -> f32 {
        match self {
            Self::I32(v) => v as f32,
            Self::I64(v) => v as f32,
            Self::F32(v) => v,
            Self::F64(v) => v as f32,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct FuncType {
    pub params: Vec<ValType>,
    pub results: Vec<ValType>,
}

#[derive(Clone, Debug)]
pub(super) enum ImportKind {
    Func(u32),
    Memory,
    #[expect(
        dead_code,
        reason = "mutability recorded for future global.set validation"
    )]
    Global(ValType, bool),
    Table,
}

#[derive(Clone, Debug)]
pub(super) struct ImportDesc {
    pub module: String,
    pub name: String,
    pub kind: ImportKind,
}

#[derive(Clone, Debug)]
pub(super) enum ExportKind {
    Func(u32),
    Memory(u32),
    Global(u32),
    Table(u32),
}

#[derive(Clone, Debug)]
pub(super) struct GlobalInit {
    pub ty: ValType,
    #[expect(
        dead_code,
        reason = "mutability recorded for future global.set validation"
    )]
    pub mutable: bool,
    pub expr: Vec<u8>,
}

#[derive(Clone, Debug)]
pub(super) struct DataSegment {
    pub mem_index: u32,
    pub offset_expr: Vec<u8>,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub(super) struct Module {
    pub types: Vec<FuncType>,
    pub imports: Vec<ImportDesc>,
    pub func_types: Vec<u32>,
    pub mem_min: u32,
    pub imported_memories: u32,
    pub globals: Vec<GlobalInit>,
    pub imported_globals: Vec<(ValType, bool)>,
    pub exports: Vec<(String, ExportKind)>,
    pub start: Option<u32>,
    pub code: Vec<FuncBody>,
    pub datas: Vec<DataSegment>,
}

#[derive(Clone, Debug)]
pub(super) struct FuncBody {
    pub locals: Vec<ValType>,
    pub ops: Vec<Op>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum MemKind {
    I32Load,
    I64Load,
    F32Load,
    F64Load,
    I32Load8S,
    I32Load8U,
    I32Load16S,
    I32Load16U,
    I64Load8S,
    I64Load8U,
    I64Load16S,
    I64Load16U,
    I64Load32S,
    I64Load32U,
    I32Store,
    I64Store,
    F32Store,
    F64Store,
    I32Store8,
    I32Store16,
    I64Store8,
    I64Store16,
    I64Store32,
}

#[derive(Clone, Debug)]
pub(super) enum Op {
    Unreachable,
    Nop,
    Block { end: usize },
    Loop { end: usize },
    If { else_pc: Option<usize>, end: usize },
    Else { end: usize },
    End,
    Br(u32),
    BrIf(u32),
    Return,
    Call(u32),
    Drop,
    Select,
    LocalGet(u32),
    LocalSet(u32),
    LocalTee(u32),
    GlobalGet(u32),
    GlobalSet(u32),
    Load { kind: MemKind, offset: u32 },
    Store { kind: MemKind, offset: u32 },
    MemorySize,
    MemoryGrow,
    I32Const(i32),
    I64Const(i64),
    F32Const(f32),
    F64Const(f64),
    Numeric(u16),
}

/// A live instance: module plus mutable memory/global/import state.
pub(super) struct WasmInstance {
    pub module: Arc<Module>,
    pub memories: Vec<Vec<u8>>,
    pub globals: Vec<WasmValue>,
    /// JS-imported functions in import order (only Func imports are stored).
    pub import_funcs: Vec<Value>,
}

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

fn eval_const_expr(expr: &[u8], globals: &[WasmValue]) -> Result<WasmValue, String> {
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

/// Instantiates a decoded module with JS-imported functions/globals resolved
/// from `imports` values (module name -> object value lookup done by caller
/// through `import_funcs`/`import_globals` in import order).
pub(super) fn instantiate(
    module: Module,
    import_funcs: Vec<Value>,
    import_globals: Vec<WasmValue>,
) -> Result<WasmInstance, String> {
    let mut memories: Vec<Vec<u8>> = Vec::new();
    for _ in 0..module.imported_memories {
        memories.push(Vec::new());
    }
    if module.mem_min > 0
        || module.imported_memories == 0 && module.datas.iter().any(|d| d.mem_index == 0)
    {
        memories.push(vec![0_u8; module.mem_min as usize * 65_536]);
    }
    let mut globals = import_globals;
    for init in &module.globals {
        let value = eval_const_expr(&init.expr, &globals)?;
        globals.push(value.coerce(init.ty));
    }
    let mut datas = module.datas.clone();
    for seg in &mut datas {
        let offset = eval_const_expr(&seg.offset_expr, &globals)?.as_i32() as usize;
        let mem = memories
            .get_mut(seg.mem_index as usize)
            .ok_or("data segment memory index out of range")?;
        let end = offset
            .checked_add(seg.bytes.len())
            .ok_or("data segment overflows memory")?;
        if end > mem.len() {
            return Err("data segment overflows memory".to_owned());
        }
        mem[offset..end].copy_from_slice(&seg.bytes);
    }
    let _ = &datas;
    Ok(WasmInstance {
        module: Arc::new(module),
        memories,
        globals,
        import_funcs,
    })
}

pub(super) fn func_type_of(module: &Module, func_idx: u32) -> Result<FuncType, String> {
    let mut remaining = func_idx;
    for import in &module.imports {
        if let ImportKind::Func(type_idx) = import.kind {
            if remaining == 0 {
                return module
                    .types
                    .get(type_idx as usize)
                    .cloned()
                    .ok_or_else(|| "import type index out of range".to_owned());
            }
            remaining -= 1;
        }
    }
    let type_idx = module
        .func_types
        .get(remaining as usize)
        .ok_or("function index out of range")?;
    module
        .types
        .get(*type_idx as usize)
        .cloned()
        .ok_or_else(|| "function type index out of range".to_owned())
}

pub(super) fn imported_func_count(module: &Module) -> usize {
    module
        .imports
        .iter()
        .filter(|i| matches!(i.kind, ImportKind::Func(_)))
        .count()
}
