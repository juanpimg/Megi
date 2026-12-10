//! WebAssembly value/type/opcode model shared by the interpreter modules.

use super::value::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ValType {
    I32,
    I64,
    F32,
    F64,
}

impl ValType {
    pub(super) fn from_byte(b: u8) -> Result<Self, String> {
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

/// Trapping float->int truncations (Core §4.5.2): NaN and out-of-range
/// results trap instead of saturating like Rust `as` casts do.
pub(super) fn trunc_i32(f: f64) -> Result<i32, String> {
    let t = f.trunc();
    if f.is_nan() {
        Err("invalid conversion to integer".to_owned())
    } else if t < f64::from(i32::MIN) || t > f64::from(i32::MAX) {
        Err("integer overflow".to_owned())
    } else {
        Ok(t as i32)
    }
}

pub(super) fn trunc_u32(f: f64) -> Result<u32, String> {
    let t = f.trunc();
    if f.is_nan() {
        Err("invalid conversion to integer".to_owned())
    } else if t < 0.0 || t > f64::from(u32::MAX) {
        Err("integer overflow".to_owned())
    } else {
        Ok(t as u32)
    }
}

pub(super) fn trunc_i64(f: f64) -> Result<i64, String> {
    let t = f.trunc();
    if f.is_nan() {
        Err("invalid conversion to integer".to_owned())
    } else if t < -9_223_372_036_854_775_808.0 || t >= 9_223_372_036_854_775_808.0 {
        Err("integer overflow".to_owned())
    } else {
        Ok(t as i64)
    }
}

pub(super) fn trunc_u64(f: f64) -> Result<u64, String> {
    let t = f.trunc();
    if f.is_nan() {
        Err("invalid conversion to integer".to_owned())
    } else if t < 0.0 || t >= 18_446_744_073_709_551_616.0 {
        Err("integer overflow".to_owned())
    } else {
        Ok(t as u64)
    }
}

pub(super) fn clamp_i32(f: f64) -> i32 {
    if f.is_nan() {
        0
    } else {
        f.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    }
}
pub(super) fn clamp_u32(f: f64) -> u32 {
    if f.is_nan() || f <= 0.0 {
        0
    } else if f >= f64::from(u32::MAX) {
        u32::MAX
    } else {
        f as u32
    }
}
pub(super) fn clamp_i64(f: f64) -> i64 {
    if f.is_nan() {
        0
    } else {
        f.clamp(i64::MIN as f64, i64::MAX as f64) as i64
    }
}
pub(super) fn clamp_u64(f: f64) -> u64 {
    if f.is_nan() || f <= 0.0 {
        0
    } else if f >= u64::MAX as f64 {
        u64::MAX
    } else {
        f as u64
    }
}

#[cfg(test)]
mod tests {
    use super::super::wasm_numeric::exec_numeric;
    use super::WasmValue;

    fn run(code: u16, values: &[WasmValue]) -> Result<Vec<WasmValue>, String> {
        let mut stack = values.to_vec();
        exec_numeric(&mut stack, code)?;
        Ok(stack)
    }

    #[test]
    fn trunc_sat_result_types_match_the_opcode_table() {
        // 0xFC 2 = i32.trunc_sat_f64_s, 4 = i64.trunc_sat_f32_s (Core §4.5.2).
        assert_eq!(
            run(0x102, &[WasmValue::F64(3.7)]).expect("trunc_sat f64_s"),
            vec![WasmValue::I32(3)]
        );
        assert_eq!(
            run(0x104, &[WasmValue::F32(3.7)]).expect("trunc_sat f32_s i64"),
            vec![WasmValue::I64(3)]
        );
        assert_eq!(
            run(0x103, &[WasmValue::F64(3.7)]).expect("trunc_sat f64_u"),
            vec![WasmValue::I32(3)]
        );
        assert_eq!(
            run(0x105, &[WasmValue::F32(3.7)]).expect("trunc_sat f32_u i64"),
            vec![WasmValue::I64(3)]
        );
    }

    #[test]
    fn trunc_traps_on_nan_and_overflow() {
        assert!(run(0xAA, &[WasmValue::F64(f64::NAN)]).is_err());
        assert!(run(0xAA, &[WasmValue::F64(3.0e9)]).is_err());
        assert!(run(0xAB, &[WasmValue::F64(-1.0)]).is_err());
        assert_eq!(
            run(0xAA, &[WasmValue::F64(-3.7)]).expect("in-range trunc"),
            vec![WasmValue::I32(-3)]
        );
    }

    #[test]
    fn div_s_traps_on_min_over_minus_one() {
        assert!(run(0x6D, &[WasmValue::I32(i32::MIN), WasmValue::I32(-1)]).is_err());
        assert!(run(0x7F, &[WasmValue::I64(i64::MIN), WasmValue::I64(-1)]).is_err());
        assert_eq!(
            run(0x6D, &[WasmValue::I32(7), WasmValue::I32(2)]).expect("div"),
            vec![WasmValue::I32(3)]
        );
    }

    #[test]
    fn float_min_max_propagate_nan() {
        let out = run(0x96, &[WasmValue::F32(f32::NAN), WasmValue::F32(1.0)]).expect("min");
        assert!(matches!(out[0], WasmValue::F32(f) if f.is_nan()));
        let out = run(0xA5, &[WasmValue::F64(1.0), WasmValue::F64(f64::NAN)]).expect("max");
        assert!(matches!(out[0], WasmValue::F64(f) if f.is_nan()));
    }
}
