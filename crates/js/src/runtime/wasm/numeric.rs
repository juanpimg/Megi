//! Pure W3C WebAssembly Core 1.0 MVP numeric ALU operations (§4.3).

use super::ops::{WasmError, WasmValue};

fn pop_i32(stack: &mut Vec<WasmValue>) -> Result<i32, WasmError> {
    match stack.pop() {
        Some(WasmValue::I32(v)) => Ok(v),
        _ => Err(WasmError::Runtime("expected i32 operand".into())),
    }
}

fn pop_i64(stack: &mut Vec<WasmValue>) -> Result<i64, WasmError> {
    match stack.pop() {
        Some(WasmValue::I64(v)) => Ok(v),
        _ => Err(WasmError::Runtime("expected i64 operand".into())),
    }
}

fn pop_f32(stack: &mut Vec<WasmValue>) -> Result<f32, WasmError> {
    match stack.pop() {
        Some(WasmValue::F32(v)) => Ok(v),
        _ => Err(WasmError::Runtime("expected f32 operand".into())),
    }
}

fn pop_f64(stack: &mut Vec<WasmValue>) -> Result<f64, WasmError> {
    match stack.pop() {
        Some(WasmValue::F64(v)) => Ok(v),
        _ => Err(WasmError::Runtime("expected f64 operand".into())),
    }
}

/// Evaluates one Wasm numeric/comparison/conversion opcode (`0x45..=0xbf`).
pub(crate) fn eval_numeric(opcode: u8, stack: &mut Vec<WasmValue>) -> Result<(), WasmError> {
    match opcode {
        0x45..=0x4f => eval_i32_cmp(opcode, stack),
        0x50..=0x5a => eval_i64_cmp(opcode, stack),
        0x5b..=0x60 => eval_f32_cmp(opcode, stack),
        0x61..=0x66 => eval_f64_cmp(opcode, stack),
        0x67..=0x78 => eval_i32_arith(opcode, stack),
        0x79..=0x8a => eval_i64_arith(opcode, stack),
        0x8b..=0x98 => eval_f32_arith(opcode, stack),
        0x99..=0xa6 => eval_f64_arith(opcode, stack),
        0xa7..=0xbf => eval_conv(opcode, stack),
        other => Err(WasmError::Runtime(format!("unknown numeric 0x{other:02x}"))),
    }
}

fn eval_i32_cmp(op: u8, s: &mut Vec<WasmValue>) -> Result<(), WasmError> {
    if op == 0x45 {
        let a = pop_i32(s)?;
        s.push(WasmValue::I32(i32::from(a == 0)));
        return Ok(());
    }
    let b = pop_i32(s)?;
    let a = pop_i32(s)?;
    let res = match op {
        0x46 => a == b,
        0x47 => a != b,
        0x48 => a < b,
        0x49 => (a as u32) < (b as u32),
        0x4a => a > b,
        0x4b => (a as u32) > (b as u32),
        0x4c => a <= b,
        0x4d => (a as u32) <= (b as u32),
        0x4e => a >= b,
        0x4f => (a as u32) >= (b as u32),
        _ => unreachable!(),
    };
    s.push(WasmValue::I32(i32::from(res)));
    Ok(())
}

fn eval_i64_cmp(op: u8, s: &mut Vec<WasmValue>) -> Result<(), WasmError> {
    if op == 0x50 {
        let a = pop_i64(s)?;
        s.push(WasmValue::I32(i32::from(a == 0)));
        return Ok(());
    }
    let b = pop_i64(s)?;
    let a = pop_i64(s)?;
    let res = match op {
        0x51 => a == b,
        0x52 => a != b,
        0x53 => a < b,
        0x54 => (a as u64) < (b as u64),
        0x55 => a > b,
        0x56 => (a as u64) > (b as u64),
        0x57 => a <= b,
        0x58 => (a as u64) <= (b as u64),
        0x59 => a >= b,
        0x5a => (a as u64) >= (b as u64),
        _ => unreachable!(),
    };
    s.push(WasmValue::I32(i32::from(res)));
    Ok(())
}

fn eval_f32_cmp(op: u8, s: &mut Vec<WasmValue>) -> Result<(), WasmError> {
    let b = pop_f32(s)?;
    let a = pop_f32(s)?;
    let res = match op {
        0x5b => a == b,
        0x5c => a != b,
        0x5d => a < b,
        0x5e => a > b,
        0x5f => a <= b,
        0x60 => a >= b,
        _ => unreachable!(),
    };
    s.push(WasmValue::I32(i32::from(res)));
    Ok(())
}

fn eval_f64_cmp(op: u8, s: &mut Vec<WasmValue>) -> Result<(), WasmError> {
    let b = pop_f64(s)?;
    let a = pop_f64(s)?;
    let res = match op {
        0x61 => a == b,
        0x62 => a != b,
        0x63 => a < b,
        0x64 => a > b,
        0x65 => a <= b,
        0x66 => a >= b,
        _ => unreachable!(),
    };
    s.push(WasmValue::I32(i32::from(res)));
    Ok(())
}

fn eval_i32_arith(op: u8, s: &mut Vec<WasmValue>) -> Result<(), WasmError> {
    if matches!(op, 0x67..=0x69) {
        let a = pop_i32(s)?;
        let out = match op {
            0x67 => a.leading_zeros() as i32,
            0x68 => a.trailing_zeros() as i32,
            _ => a.count_ones() as i32,
        };
        s.push(WasmValue::I32(out));
        return Ok(());
    }
    let b = pop_i32(s)?;
    let a = pop_i32(s)?;
    let out = match op {
        0x6a => a.wrapping_add(b),
        0x6b => a.wrapping_sub(b),
        0x6c => a.wrapping_mul(b),
        0x6d => {
            if b == 0 {
                return Err(WasmError::Runtime("integer divide by zero".into()));
            }
            a.checked_div(b)
                .ok_or_else(|| WasmError::Runtime("integer overflow".into()))?
        }
        0x6e => {
            ((a as u32)
                .checked_div(b as u32)
                .ok_or_else(|| WasmError::Runtime("integer divide by zero".into()))?)
                as i32
        }
        0x6f => {
            if b == 0 {
                return Err(WasmError::Runtime("integer divide by zero".into()));
            }
            a.wrapping_rem(b)
        }
        0x70 => {
            ((a as u32)
                .checked_rem(b as u32)
                .ok_or_else(|| WasmError::Runtime("integer divide by zero".into()))?)
                as i32
        }
        0x71 => a & b,
        0x72 => a | b,
        0x73 => a ^ b,
        0x74 => a.wrapping_shl(b as u32),
        0x75 => a.wrapping_shr(b as u32),
        0x76 => (a as u32).wrapping_shr(b as u32) as i32,
        0x77 => a.rotate_left((b as u32) & 31),
        0x78 => a.rotate_right((b as u32) & 31),
        _ => unreachable!(),
    };
    s.push(WasmValue::I32(out));
    Ok(())
}

fn eval_i64_arith(op: u8, s: &mut Vec<WasmValue>) -> Result<(), WasmError> {
    if matches!(op, 0x79..=0x7b) {
        let a = pop_i64(s)?;
        let out = match op {
            0x79 => i64::from(a.leading_zeros()),
            0x7a => i64::from(a.trailing_zeros()),
            _ => i64::from(a.count_ones()),
        };
        s.push(WasmValue::I64(out));
        return Ok(());
    }
    let b = pop_i64(s)?;
    let a = pop_i64(s)?;
    let out = match op {
        0x7c => a.wrapping_add(b),
        0x7d => a.wrapping_sub(b),
        0x7e => a.wrapping_mul(b),
        0x7f => {
            if b == 0 {
                return Err(WasmError::Runtime("integer divide by zero".into()));
            }
            a.checked_div(b)
                .ok_or_else(|| WasmError::Runtime("integer overflow".into()))?
        }
        0x80 => {
            ((a as u64)
                .checked_div(b as u64)
                .ok_or_else(|| WasmError::Runtime("integer divide by zero".into()))?)
                as i64
        }
        0x81 => {
            if b == 0 {
                return Err(WasmError::Runtime("integer divide by zero".into()));
            }
            a.wrapping_rem(b)
        }
        0x82 => {
            ((a as u64)
                .checked_rem(b as u64)
                .ok_or_else(|| WasmError::Runtime("integer divide by zero".into()))?)
                as i64
        }
        0x83 => a & b,
        0x84 => a | b,
        0x85 => a ^ b,
        0x86 => a.wrapping_shl(b as u32),
        0x87 => a.wrapping_shr(b as u32),
        0x88 => (a as u64).wrapping_shr(b as u32) as i64,
        0x89 => a.rotate_left((b as u32) & 63),
        0x8a => a.rotate_right((b as u32) & 63),
        _ => unreachable!(),
    };
    s.push(WasmValue::I64(out));
    Ok(())
}

fn eval_f32_arith(op: u8, s: &mut Vec<WasmValue>) -> Result<(), WasmError> {
    if op <= 0x91 {
        let a = pop_f32(s)?;
        let out = match op {
            0x8b => a.abs(),
            0x8c => -a,
            0x8d => a.ceil(),
            0x8e => a.floor(),
            0x8f => a.trunc(),
            0x90 => a.round_ties_even(),
            _ => a.sqrt(),
        };
        s.push(WasmValue::F32(out));
        return Ok(());
    }
    let b = pop_f32(s)?;
    let a = pop_f32(s)?;
    let out = match op {
        0x92 => a + b,
        0x93 => a - b,
        0x94 => a * b,
        0x95 => a / b,
        0x96 if a.is_nan() || b.is_nan() => f32::NAN,
        0x96 if a == 0.0 && b == 0.0 => {
            if a.is_sign_negative() {
                a
            } else {
                b
            }
        }
        0x96 => a.min(b),
        0x97 if a.is_nan() || b.is_nan() => f32::NAN,
        0x97 if a == 0.0 && b == 0.0 => {
            if a.is_sign_positive() {
                a
            } else {
                b
            }
        }
        0x97 => a.max(b),
        _ => a.copysign(b),
    };
    s.push(WasmValue::F32(out));
    Ok(())
}

fn eval_f64_arith(op: u8, s: &mut Vec<WasmValue>) -> Result<(), WasmError> {
    if op <= 0x9f {
        let a = pop_f64(s)?;
        let out = match op {
            0x99 => a.abs(),
            0x9a => -a,
            0x9b => a.ceil(),
            0x9c => a.floor(),
            0x9d => a.trunc(),
            0x9e => a.round_ties_even(),
            _ => a.sqrt(),
        };
        s.push(WasmValue::F64(out));
        return Ok(());
    }
    let b = pop_f64(s)?;
    let a = pop_f64(s)?;
    let out = match op {
        0xa0 => a + b,
        0xa1 => a - b,
        0xa2 => a * b,
        0xa3 => a / b,
        0xa4 if a.is_nan() || b.is_nan() => f64::NAN,
        0xa4 if a == 0.0 && b == 0.0 => {
            if a.is_sign_negative() {
                a
            } else {
                b
            }
        }
        0xa4 => a.min(b),
        0xa5 if a.is_nan() || b.is_nan() => f64::NAN,
        0xa5 if a == 0.0 && b == 0.0 => {
            if a.is_sign_positive() {
                a
            } else {
                b
            }
        }
        0xa5 => a.max(b),
        _ => a.copysign(b),
    };
    s.push(WasmValue::F64(out));
    Ok(())
}

fn trunc_check(v: f64, min: f64, max_excl: f64) -> Result<f64, WasmError> {
    if v.is_nan() {
        return Err(WasmError::Runtime("invalid conversion to integer".into()));
    }
    let t = v.trunc();
    if t < min || t >= max_excl {
        return Err(WasmError::Runtime("integer overflow".into()));
    }
    Ok(t)
}

fn eval_conv(op: u8, s: &mut Vec<WasmValue>) -> Result<(), WasmError> {
    const I32_MIN: f64 = -2147483648.0;
    const I32_MAX: f64 = 2147483648.0;
    const U32_MAX: f64 = 4294967296.0;
    const I64_MIN: f64 = -9223372036854775808.0;
    const I64_MAX: f64 = 9223372036854775808.0;
    const U64_MAX: f64 = 18446744073709551616.0;
    let val = match op {
        0xa7 => WasmValue::I32(pop_i64(s)? as i32),
        0xa8 => WasmValue::I32(trunc_check(f64::from(pop_f32(s)?), I32_MIN, I32_MAX)? as i32),
        0xa9 => WasmValue::I32(trunc_check(f64::from(pop_f32(s)?), 0.0, U32_MAX)? as u32 as i32),
        0xaa => WasmValue::I32(trunc_check(pop_f64(s)?, I32_MIN, I32_MAX)? as i32),
        0xab => WasmValue::I32(trunc_check(pop_f64(s)?, 0.0, U32_MAX)? as u32 as i32),
        0xac => WasmValue::I64(i64::from(pop_i32(s)?)),
        0xad => WasmValue::I64(i64::from(pop_i32(s)? as u32)),
        0xae => WasmValue::I64(trunc_check(f64::from(pop_f32(s)?), I64_MIN, I64_MAX)? as i64),
        0xaf => WasmValue::I64(trunc_check(f64::from(pop_f32(s)?), 0.0, U64_MAX)? as u64 as i64),
        0xb0 => WasmValue::I64(trunc_check(pop_f64(s)?, I64_MIN, I64_MAX)? as i64),
        0xb1 => WasmValue::I64(trunc_check(pop_f64(s)?, 0.0, U64_MAX)? as u64 as i64),
        0xb2 => WasmValue::F32(pop_i32(s)? as f32),
        0xb3 => WasmValue::F32((pop_i32(s)? as u32) as f32),
        0xb4 => WasmValue::F32(pop_i64(s)? as f32),
        0xb5 => WasmValue::F32((pop_i64(s)? as u64) as f32),
        0xb6 => WasmValue::F32(pop_f64(s)? as f32),
        0xb7 => WasmValue::F64(f64::from(pop_i32(s)?)),
        0xb8 => WasmValue::F64(f64::from(pop_i32(s)? as u32)),
        0xb9 => WasmValue::F64(pop_i64(s)? as f64),
        0xba => WasmValue::F64((pop_i64(s)? as u64) as f64),
        0xbb => WasmValue::F64(f64::from(pop_f32(s)?)),
        0xbc => WasmValue::I32(pop_f32(s)?.to_bits() as i32),
        0xbd => WasmValue::I64(pop_f64(s)?.to_bits() as i64),
        0xbe => WasmValue::F32(f32::from_bits(pop_i32(s)? as u32)),
        0xbf => WasmValue::F64(f64::from_bits(pop_i64(s)? as u64)),
        _ => unreachable!(),
    };
    s.push(val);
    Ok(())
}
