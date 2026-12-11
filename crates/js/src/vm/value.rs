//! Copy-only JS value representation and indexed arena handles (zero Rc/unsafe).

use super::heap::Heap;

/// Interned string handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StrId(pub u32);

/// Heap object arena handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ObjId(pub u32);

/// Hidden-class shape arena handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShapeId(pub u32);

/// JS function descriptor handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FuncId(pub u32);

/// Compiled bytecode chunk handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChunkId(pub u32);

/// Property getter/setter pair handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AccessorId(pub u32);

/// Stored getter/setter callable pair for `Object.defineProperty` and DOM accessors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accessor {
    pub get: Option<Value>,
    pub set: Option<Value>,
}

/// Compact, `Copy` JavaScript runtime value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Int(i32),
    Num(f64),
    Str(StrId),
    Obj(ObjId),
    Func(FuncId),
    NativeFunc(u16),
    Accessor(AccessorId),
}

impl Value {
    /// Creates a `Value::Int` when exact `i32`, otherwise `Value::Num`.
    #[must_use]
    pub fn from_f64(n: f64) -> Self {
        if n.is_finite() && n.fract() == 0.0 && n >= f64::from(i32::MIN) && n <= f64::from(i32::MAX)
        {
            if n == 0.0 && n.is_sign_negative() {
                return Self::Num(n);
            }
            return Self::Int(n as i32);
        }
        Self::Num(n)
    }

    /// Converts value using ECMAScript ToBoolean semantics.
    #[must_use]
    pub fn to_bool(self, heap: &Heap) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Bool(b) => b,
            Self::Int(n) => n != 0,
            Self::Num(n) => n != 0.0 && !n.is_nan(),
            Self::Str(id) => !heap.get_str(id).is_empty(),
            Self::Obj(_) | Self::Func(_) | Self::NativeFunc(_) | Self::Accessor(_) => true,
        }
    }

    /// Converts value using ECMAScript-style ToNumber.
    #[must_use]
    pub fn to_f64(self, heap: &Heap) -> f64 {
        match self {
            Self::Undefined => f64::NAN,
            Self::Null | Self::Bool(false) => 0.0,
            Self::Bool(true) => 1.0,
            Self::Int(n) => f64::from(n),
            Self::Num(n) => n,
            Self::Str(id) => {
                let owned = heap.get_str(id);
                let s = owned.trim();
                if s.is_empty() {
                    0.0
                } else {
                    s.parse::<f64>().unwrap_or(f64::NAN)
                }
            }
            Self::Obj(_) | Self::Func(_) | Self::NativeFunc(_) | Self::Accessor(_) => f64::NAN,
        }
    }

    /// Converts numeric value via `ToInt32` for bitwise operators.
    #[must_use]
    pub fn to_i32(self, heap: &Heap) -> i32 {
        match self {
            Self::Int(n) => n,
            _ => {
                let n = self.to_f64(heap);
                if !n.is_finite() || n == 0.0 {
                    0
                } else {
                    (n.trunc() as i64) as i32
                }
            }
        }
    }

    /// Strict equality (`===`) over values.
    #[must_use]
    pub fn strict_eq(self, other: Self) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) | (Self::Null, Self::Null) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Int(a), Self::Num(b)) => f64::from(a) == b,
            (Self::Num(a), Self::Int(b)) => a == f64::from(b),
            (Self::Num(a), Self::Num(b)) => a == b,
            (Self::Str(a), Self::Str(b)) => a == b,
            (Self::Obj(a), Self::Obj(b)) => a == b,
            (Self::Func(a), Self::Func(b)) => a == b,
            (Self::NativeFunc(a), Self::NativeFunc(b)) => a == b,
            (Self::Accessor(a), Self::Accessor(b)) => a == b,
            _ => false,
        }
    }

    /// Result of `typeof` operator.
    #[must_use]
    pub const fn typeof_str(self) -> &'static str {
        match self {
            Self::Undefined | Self::Accessor(_) => "undefined",
            Self::Null | Self::Obj(_) => "object",
            Self::Bool(_) => "boolean",
            Self::Int(_) | Self::Num(_) => "number",
            Self::Str(_) => "string",
            Self::Func(_) | Self::NativeFunc(_) => "function",
        }
    }

    /// Human-readable string conversion (`ToString`).
    #[must_use]
    pub fn format(self, heap: &Heap) -> String {
        match self {
            Self::Undefined => "undefined".to_owned(),
            Self::Null => "null".to_owned(),
            Self::Bool(b) => b.to_string(),
            Self::Int(n) => n.to_string(),
            Self::Num(n) => {
                if n.is_nan() {
                    "NaN".to_owned()
                } else if n == f64::INFINITY {
                    "Infinity".to_owned()
                } else if n == f64::NEG_INFINITY {
                    "-Infinity".to_owned()
                } else {
                    format!("{n}")
                }
            }
            Self::Str(id) => heap.get_str(id),
            Self::Obj(id) => {
                if let Some(elems) = heap.array_elements(id) {
                    let parts: Vec<String> = elems.iter().map(|v| v.format(heap)).collect();
                    parts.join(",")
                } else if heap.find_prop_name(id, "__megiBigInt").is_some()
                    || heap.find_prop_name(id, "__bigintWrapper").is_some()
                {
                    heap.find_prop_name(id, "__bigintValue")
                        .map_or_else(|| "0".to_owned(), |value| value.format(heap))
                } else {
                    "[object Object]".to_owned()
                }
            }
            Self::Func(_) | Self::NativeFunc(_) => "function () { [native] }".to_owned(),
            Self::Accessor(_) => "undefined".to_owned(),
        }
    }

    /// `format` in WTF-16 units: string leaves keep lone surrogates.
    /// Used by JS-semantics conversions (`String()`, `+` concatenation
    /// fallback, `Array.prototype.join`).
    #[must_use]
    pub fn format_units(self, heap: &Heap) -> Vec<u16> {
        match self {
            Self::Str(id) => heap.get_units(id).to_vec(),
            Self::Obj(id) => {
                if let Some(elems) = heap.array_elements(id) {
                    let mut units = Vec::new();
                    for (i, value) in elems.iter().enumerate() {
                        if i > 0 {
                            units.push(44);
                        }
                        units.extend(value.format_units(heap));
                    }
                    units
                } else if heap.find_prop_name(id, "__megiBigInt").is_some()
                    || heap.find_prop_name(id, "__bigintWrapper").is_some()
                {
                    heap.find_prop_name(id, "__bigintValue").map_or_else(
                        || "0".encode_utf16().collect(),
                        |value| value.format_units(heap),
                    )
                } else {
                    "[object Object]".encode_utf16().collect()
                }
            }
            _ => self.format(heap).encode_utf16().collect(),
        }
    }
}
