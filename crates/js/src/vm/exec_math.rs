//! ECMA-262 §21.3: Math namespace functions that need no host providers.
//!
//! Kept in a submodule because `exec_builtins.rs` already exceeds the file-size
//! cap (AGENTS.md §4); the dispatch table there only forwards the native id.

use super::heap::Heap;
use super::value::Value;

/// Calls the Math built-in registered under `id`.
pub(super) fn math_builtin(heap: &mut Heap, id: u16, args: &[Value]) -> Value {
    let number = |index: usize| {
        args.get(index)
            .copied()
            .unwrap_or(Value::Undefined)
            .to_f64(heap)
    };
    let unary = |function: fn(f64) -> f64| Value::from_f64(function(number(0)));
    match id {
        125 => unary(f64::exp),
        126 => unary(f64::ln),
        127 => unary(f64::log2),
        128 => unary(f64::log10),
        129 => unary(f64::cbrt),
        130 => unary(f64::sin),
        131 => unary(f64::cos),
        132 => unary(f64::tan),
        133 => unary(f64::asin),
        134 => unary(f64::acos),
        135 => unary(f64::atan),
        136 => Value::from_f64(number(0).atan2(number(1))),
        137 => Value::from_f64(number(0).hypot(number(1))),
        138 => Value::from_f64(number(0) as f32 as f64),
        139 => Value::from_f64(to_int32(number(0)).wrapping_mul(to_int32(number(1))) as f64),
        140 => Value::from_f64(to_uint32(number(0)).leading_zeros() as f64),
        _ => Value::Undefined,
    }
}

/// ECMA-262 §7.1.6 ToInt32 (via ToUint32): truncate toward zero, reduce
/// modulo 2^32, reinterpret as signed. Rust `as` casts saturate instead.
fn to_int32(value: f64) -> i32 {
    to_uint32(value) as i32
}

/// ECMA-262 §7.1.5 ToUint32.
fn to_uint32(value: f64) -> u32 {
    if !value.is_finite() {
        return 0;
    }
    value.trunc().rem_euclid(4_294_967_296.0) as u32
}
