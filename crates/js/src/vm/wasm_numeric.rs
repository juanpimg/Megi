//! WebAssembly numeric instruction execution (i32/i64/f32/f64 ops and
//! saturating truncations). Split from `wasm_exec` for the size cap.

use super::wasm_interp::WasmValue;
use super::wasm_types::{
    clamp_i32, clamp_i64, clamp_u32, clamp_u64, trunc_i32, trunc_i64, trunc_u32, trunc_u64,
};

pub(super) fn pop(stack: &mut Vec<WasmValue>) -> Result<WasmValue, String> {
    stack.pop().ok_or_else(|| "wasm stack underflow".to_owned())
}

pub(super) trait WasmValueExt {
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

pub(super) fn exec_numeric(stack: &mut Vec<WasmValue>, code: u16) -> Result<(), String> {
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
            if a == i32::MIN && b == -1 {
                return Err("integer overflow".to_owned());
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
            if a == i64::MIN && b == -1 {
                return Err("integer overflow".to_owned());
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
        0x96 => bin_f32!(|a: f32, b: f32| if a.is_nan() || b.is_nan() {
            f32::NAN
        } else {
            a.min(b)
        }),
        0x97 => bin_f32!(|a: f32, b: f32| if a.is_nan() || b.is_nan() {
            f32::NAN
        } else {
            a.max(b)
        }),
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
        0xA4 => bin_f64!(|a: f64, b: f64| if a.is_nan() || b.is_nan() {
            f64::NAN
        } else {
            a.min(b)
        }),
        0xA5 => bin_f64!(|a: f64, b: f64| if a.is_nan() || b.is_nan() {
            f64::NAN
        } else {
            a.max(b)
        }),
        0xA6 => bin_f64!(|a: f64, b: f64| a.copysign(b)),
        0xA7 => {
            let a = pop(stack)?.as_i64_pub();
            stack.push(WasmValue::I32(a as i32));
        }
        0xA8 => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::I32(trunc_i32(f64::from(a))?));
        }
        0xA9 => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::I32(trunc_u32(f64::from(a))? as i32));
        }
        0xAA => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::I32(trunc_i32(a)?));
        }
        0xAB => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::I32(trunc_u32(a)? as i32));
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
            stack.push(WasmValue::I64(trunc_i64(f64::from(a))?));
        }
        0xAF => {
            let a = pop(stack)?.as_f32_pub();
            stack.push(WasmValue::I64(trunc_u64(f64::from(a))? as i64));
        }
        0xB0 => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::I64(trunc_i64(a)?));
        }
        0xB1 => {
            let a = pop(stack)?.as_f64_pub();
            stack.push(WasmValue::I64(trunc_u64(a)? as i64));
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
                0x102 => WasmValue::I32(clamp_i32(f)),
                0x103 => WasmValue::I32(clamp_u32(f) as i32),
                0x104 => WasmValue::I64(clamp_i64(f)),
                0x105 => WasmValue::I64(clamp_u64(f) as i64),
                0x106 => WasmValue::I64(clamp_i64(f)),
                _ => WasmValue::I64(clamp_u64(f) as i64),
            });
        }
        _ => return Err(format!("unsupported wasm numeric opcode 0x{code:02x}")),
    }
    Ok(())
}
