//! W3C WebAssembly Core 1.0 MVP AST types, values, limits, errors, and ops.
//!
//! Spec: W3C WebAssembly Core 1.0 §2 (Structure) & §5 (Binary Format).

/// Page size defined by W3C WebAssembly Core 1.0 §2.5.3 (64 KiB).
pub const WASM_PAGE_BYTES: usize = 65_536;

/// Typed errors aligned with `WebAssembly.{CompileError,LinkError,RuntimeError}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WasmError {
    Compile(String),
    Link(String),
    Runtime(String),
}

impl std::fmt::Display for WasmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Compile(msg) => write!(f, "CompileError: {msg}"),
            Self::Link(msg) => write!(f, "LinkError: {msg}"),
            Self::Runtime(msg) => write!(f, "RuntimeError: {msg}"),
        }
    }
}

/// Scalar value carried across Wasm frames and the JS boundary.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WasmValue {
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
}

/// Export metadata item exposed during JS instantiation (`name, kind, memory_id, global_val`).
pub type ExportSummary = (String, ExternKind, Option<u32>, Option<WasmValue>);

/// Resource limits preventing runaway computation or OOM inside Wasm modules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WasmLimits {
    pub max_module_bytes: usize,
    pub max_steps: usize,
    pub max_call_depth: usize,
    pub max_stack_depth: usize,
    pub max_memory_pages: u32,
}

impl Default for WasmLimits {
    fn default() -> Self {
        Self {
            max_module_bytes: 8 * 1024 * 1024,
            max_steps: 2_000_000,
            max_call_depth: 256,
            max_stack_depth: 4_096,
            max_memory_pages: 256,
        }
    }
}

/// Primitive WebAssembly value types (Core 1.0 §2.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValType {
    I32,
    I64,
    F32,
    F64,
}

impl ValType {
    pub(crate) fn from_byte(byte: u8) -> Result<Self, WasmError> {
        match byte {
            0x7f => Ok(Self::I32),
            0x7e => Ok(Self::I64),
            0x7d => Ok(Self::F32),
            0x7c => Ok(Self::F64),
            other => Err(WasmError::Compile(format!(
                "invalid value type byte 0x{other:02x}"
            ))),
        }
    }

    pub(crate) const fn zero(self) -> WasmValue {
        match self {
            Self::I32 => WasmValue::I32(0),
            Self::I64 => WasmValue::I64(0),
            Self::F32 => WasmValue::F32(0.0),
            Self::F64 => WasmValue::F64(0.0),
        }
    }
}

/// Function signature `params -> results` (Core 1.0 §2.3.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuncType {
    pub params: Vec<ValType>,
    pub results: Vec<ValType>,
}

/// Block result signature in structured control instructions (Core 1.0 §5.4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockType {
    Empty,
    Value(ValType),
}

impl BlockType {
    pub(crate) const fn arity(self) -> usize {
        match self {
            Self::Empty => 0,
            Self::Value(_) => 1,
        }
    }
}

/// Memory load/store alignment + static byte offset (Core 1.0 §5.4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemArg {
    pub _align: u32,
    pub offset: u32,
}

/// Limits attached to linear memories and tables (Core 1.0 §2.3.4–§2.3.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub initial: u32,
    pub maximum: Option<u32>,
}

/// Global variable descriptor (`val_type`, `mutable`) (Core 1.0 §2.3.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlobalType {
    pub val_type: ValType,
    pub mutable: bool,
}

/// Module-defined global entry and constant initializer expression.
#[derive(Clone, Debug)]
pub struct GlobalDef {
    pub ty: GlobalType,
    pub init: Vec<Op>,
}

/// Export kind tag as used in binary section 7 & JS `Module.exports`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternKind {
    Function,
    Table,
    Memory,
    Global,
}

impl ExternKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Table => "table",
            Self::Memory => "memory",
            Self::Global => "global",
        }
    }
}

/// Export entry in section 7 (Core 1.0 §5.5.10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportDesc {
    pub name: String,
    pub kind: ExternKind,
    pub index: u32,
}

/// Import kind and typed payload in section 2 (Core 1.0 §5.5.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportKind {
    Function(u32),
    Table(Limits),
    Memory(Limits),
    Global(GlobalType),
}

impl ImportKind {
    pub const fn extern_kind(&self) -> ExternKind {
        match self {
            Self::Function(_) => ExternKind::Function,
            Self::Table(_) => ExternKind::Table,
            Self::Memory(_) => ExternKind::Memory,
            Self::Global(_) => ExternKind::Global,
        }
    }
}

/// Import entry in section 2.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportDesc {
    pub module: String,
    pub name: String,
    pub kind: ImportKind,
}

/// Table active element segment in section 9 (Core 1.0 §5.5.12).
#[derive(Clone, Debug)]
pub struct ElemSegment {
    pub table_index: u32,
    pub offset_expr: Vec<Op>,
    pub func_indices: Vec<u32>,
}

/// Active data segment in section 11 (Core 1.0 §5.5.14).
#[derive(Clone, Debug)]
pub struct DataSegment {
    pub mem_index: u32,
    pub offset_expr: Vec<Op>,
    pub bytes: Vec<u8>,
}

/// Decoded sections bundle produced by the binary decoder.
#[derive(Clone, Debug)]
pub(crate) struct DecodedModule {
    pub types: Vec<FuncType>,
    pub imports: Vec<ImportDesc>,
    pub func_type_indices: Vec<u32>,
    pub tables: Vec<Limits>,
    pub memories: Vec<Limits>,
    pub globals: Vec<GlobalDef>,
    pub exports: Vec<ExportDesc>,
    pub start: Option<u32>,
    pub elements: Vec<ElemSegment>,
    pub codes: Vec<FuncBody>,
    pub data: Vec<DataSegment>,
}

/// Precomputed jump offsets for `Block`/`Loop`/`If`/`Else`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JumpTarget {
    pub else_ip: Option<usize>,
    pub end_ip: usize,
}

/// Compiled local function body (locals + decoded ops + jump targets).
#[derive(Clone, Debug)]
pub struct FuncBody {
    pub locals: Vec<ValType>,
    pub ops: Vec<Op>,
    pub targets: Vec<JumpTarget>,
}

impl FuncBody {
    /// Resolves matching `Block`/`Loop`/`If`/`Else`/`End` pairs in linear time (Core 1.0 §3.3.1).
    pub(crate) fn compile(locals: Vec<ValType>, ops: Vec<Op>) -> Result<Self, WasmError> {
        let mut targets = vec![JumpTarget::default(); ops.len()];
        let mut stack: Vec<(u8, usize, Option<usize>)> = Vec::new();
        for (idx, op) in ops.iter().enumerate() {
            match op {
                Op::Block(_) => stack.push((0, idx, None)),
                Op::Loop(_) => stack.push((1, idx, None)),
                Op::If(_) => stack.push((2, idx, None)),
                Op::Else => {
                    let Some((kind, _, else_slot)) = stack.last_mut() else {
                        return Err(WasmError::Compile("unexpected else outside if".into()));
                    };
                    if *kind != 2 || else_slot.is_some() {
                        return Err(WasmError::Compile("invalid else instruction".into()));
                    }
                    *else_slot = Some(idx);
                }
                Op::End => {
                    if let Some((_, start_ip, else_ip)) = stack.pop() {
                        targets[start_ip] = JumpTarget {
                            else_ip,
                            end_ip: idx,
                        };
                        if let Some(e_ip) = else_ip {
                            targets[e_ip] = JumpTarget {
                                else_ip: None,
                                end_ip: idx,
                            };
                        }
                    } else if idx + 1 != ops.len() {
                        return Err(WasmError::Compile("unexpected end before exit".into()));
                    }
                }
                _ => {}
            }
        }
        if !stack.is_empty() || ops.last() != Some(&Op::End) {
            return Err(WasmError::Compile("unclosed control block".into()));
        }
        Ok(Self {
            locals,
            ops,
            targets,
        })
    }
}

/// Evaluates a constant initializer expression (§3.3.7).
pub(crate) fn eval_const_expr(
    ops: &[Op],
    imported_globals: &[WasmValue],
) -> Result<WasmValue, WasmError> {
    let mut val = None;
    for op in ops {
        match op {
            Op::I32Const(v) => val = Some(WasmValue::I32(*v)),
            Op::I64Const(v) => val = Some(WasmValue::I64(*v)),
            Op::F32Const(v) => val = Some(WasmValue::F32(*v)),
            Op::F64Const(v) => val = Some(WasmValue::F64(*v)),
            Op::GlobalGet(idx) => {
                let g = imported_globals
                    .get(*idx as usize)
                    .copied()
                    .ok_or_else(|| WasmError::Compile("const expr global out of bounds".into()))?;
                val = Some(g);
            }
            Op::End => break,
            _ => return Err(WasmError::Compile("non-constant op in const expr".into())),
        }
    }
    val.ok_or_else(|| WasmError::Compile("empty constant expression".into()))
}

/// Decoded WebAssembly Core 1.0 MVP instruction set (§5.4).
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Unreachable,
    Nop,
    Block(BlockType),
    Loop(BlockType),
    If(BlockType),
    Else,
    End,
    Br(u32),
    BrIf(u32),
    BrTable(Vec<u32>, u32),
    Return,
    Call(u32),
    CallIndirect(u32),
    Drop,
    Select,
    LocalGet(u32),
    LocalSet(u32),
    LocalTee(u32),
    GlobalGet(u32),
    GlobalSet(u32),
    I32Load(MemArg),
    I64Load(MemArg),
    F32Load(MemArg),
    F64Load(MemArg),
    I32Load8S(MemArg),
    I32Load8U(MemArg),
    I32Load16S(MemArg),
    I32Load16U(MemArg),
    I64Load8S(MemArg),
    I64Load8U(MemArg),
    I64Load16S(MemArg),
    I64Load16U(MemArg),
    I64Load32S(MemArg),
    I64Load32U(MemArg),
    I32Store(MemArg),
    I64Store(MemArg),
    F32Store(MemArg),
    F64Store(MemArg),
    I32Store8(MemArg),
    I32Store16(MemArg),
    I64Store8(MemArg),
    I64Store16(MemArg),
    I64Store32(MemArg),
    MemorySize,
    MemoryGrow,
    I32Const(i32),
    I64Const(i64),
    F32Const(f32),
    F64Const(f64),
    Numeric(u8),
}
