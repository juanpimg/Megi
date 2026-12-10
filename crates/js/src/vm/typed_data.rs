//! Pure-byte TypedArray & ArrayBuffer element codecs (zero dependencies).

/// `JsObject::bytes_kind` tags.
pub(super) const KIND_ARRAY_BUFFER: u8 = 0;
pub(super) const KIND_UINT8: u8 = 1;
pub(super) const KIND_UINT8_CLAMPED: u8 = 2;
pub(super) const KIND_INT32: u8 = 3;
pub(super) const KIND_FLOAT64: u8 = 4;
pub(super) const KIND_UINT16: u8 = 5;
pub(super) const KIND_INT16: u8 = 6;
pub(super) const KIND_UINT32: u8 = 7;
pub(super) const KIND_INT8: u8 = 8;

/// Numeric value read from a `TypedArray` slot.
#[derive(Clone, Copy, Debug)]
pub(super) enum TypedElem {
    Int(i32),
    Float(f64),
}

impl TypedElem {
    #[must_use]
    pub(super) fn as_f64(self) -> f64 {
        match self {
            Self::Int(n) => f64::from(n),
            Self::Float(f) => f,
        }
    }
}

/// Element width in bytes for a `bytes_kind` tag.
#[must_use]
pub(super) const fn elem_size(kind: u8) -> usize {
    match kind {
        KIND_INT32 | KIND_UINT32 => 4,
        KIND_FLOAT64 => 8,
        KIND_UINT16 | KIND_INT16 => 2,
        _ => 1,
    }
}

/// Returns `byteLength` or `length` for a binary buffer backing store.
#[must_use]
pub(super) fn typed_prop(bytes: &[u8], kind: u8, name: &str) -> Option<i32> {
    if name == "byteLength" {
        return Some(bytes.len() as i32);
    }
    if name == "length" && kind != KIND_ARRAY_BUFFER {
        return Some((bytes.len() / elem_size(kind)) as i32);
    }
    if name == "byteOffset" && kind != KIND_ARRAY_BUFFER {
        // This VM stores each typed array as an independent byte copy, so
        // every view starts at offset 0 of its own backing store.
        return Some(0);
    }
    None
}

/// Reads an indexed numeric element from a `TypedArray` byte store.
#[must_use]
pub(super) fn typed_get(bytes: &[u8], kind: u8, idx: usize) -> Option<TypedElem> {
    let stride = elem_size(kind);
    let offset = idx.saturating_mul(stride);
    let slice = bytes.get(offset..offset + stride)?;
    match kind {
        KIND_UINT8 | KIND_UINT8_CLAMPED => Some(TypedElem::Int(i32::from(slice[0]))),
        KIND_INT8 => Some(TypedElem::Int(i32::from(i8::from_le_bytes([slice[0]])))),
        KIND_UINT16 => {
            let arr: [u8; 2] = slice.try_into().unwrap_or([0; 2]);
            Some(TypedElem::Int(i32::from(u16::from_le_bytes(arr))))
        }
        KIND_INT16 => {
            let arr: [u8; 2] = slice.try_into().unwrap_or([0; 2]);
            Some(TypedElem::Int(i32::from(i16::from_le_bytes(arr))))
        }
        KIND_UINT32 => {
            // Above i32::MAX the value needs the Float carrier: Int(i32)
            // would sign-extend values >= 2^31 to negatives.
            let arr: [u8; 4] = slice.try_into().unwrap_or([0; 4]);
            Some(TypedElem::Float(f64::from(u32::from_le_bytes(arr))))
        }
        KIND_INT32 => {
            let arr: [u8; 4] = slice.try_into().unwrap_or([0; 4]);
            Some(TypedElem::Int(i32::from_le_bytes(arr)))
        }
        KIND_FLOAT64 => {
            let arr: [u8; 8] = slice.try_into().unwrap_or([0; 8]);
            Some(TypedElem::Float(f64::from_le_bytes(arr)))
        }
        _ => None,
    }
}

/// Writes an indexed numeric element into a `TypedArray` byte store.
pub(super) fn typed_set(bytes: &mut [u8], kind: u8, idx: usize, num: f64) {
    let stride = elem_size(kind);
    let offset = idx.saturating_mul(stride);
    let Some(slice) = bytes.get_mut(offset..offset + stride) else {
        return;
    };
    match kind {
        KIND_UINT8 => slice[0] = (num as i64) as u8,
        KIND_UINT8_CLAMPED => {
            // ECMA-262 §22.2.1: round half to even, then clamp.
            slice[0] = if num.is_nan() {
                0
            } else {
                num.round_ties_even().clamp(0.0, 255.0) as u8
            };
        }
        KIND_INT32 => {
            let v = if num.is_finite() {
                num as i64 as i32
            } else {
                0
            };
            slice.copy_from_slice(&v.to_le_bytes());
        }
        KIND_FLOAT64 => slice.copy_from_slice(&num.to_le_bytes()),
        KIND_INT8 => slice[0] = (num as i64) as i8 as u8,
        KIND_UINT16 => {
            let v = if num.is_finite() {
                num as i64 as u16
            } else {
                0
            };
            slice.copy_from_slice(&v.to_le_bytes());
        }
        KIND_INT16 => {
            let v = if num.is_finite() {
                num as i64 as i16
            } else {
                0
            };
            slice.copy_from_slice(&v.to_le_bytes());
        }
        KIND_UINT32 => {
            let v = if num.is_finite() {
                num as i64 as u32
            } else {
                0
            };
            slice.copy_from_slice(&v.to_le_bytes());
        }
        _ => {}
    }
}
