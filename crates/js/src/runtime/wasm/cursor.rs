//! Low-level bounded cursor for W3C WebAssembly Core 1.0 binary decoding (§5.2).

use super::ops::{BlockType, GlobalType, Limits, ValType, WasmError};

const MAX_LEB_BYTES_U32: usize = 5;
const MAX_LEB_BYTES_U64: usize = 10;

/// Safe, bounds-checked byte cursor over a Wasm binary slice.
pub(crate) struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    pub(crate) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    pub(crate) const fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    pub(crate) const fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    pub(crate) fn read_u8(&mut self) -> Result<u8, WasmError> {
        let Some(&b) = self.bytes.get(self.pos) else {
            return Err(WasmError::Compile("unexpected end of wasm binary".into()));
        };
        self.pos += 1;
        Ok(b)
    }

    pub(crate) fn read_slice(&mut self, len: usize) -> Result<&'a [u8], WasmError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| WasmError::Compile("wasm section length overflow".into()))?;
        let Some(slice) = self.bytes.get(self.pos..end) else {
            return Err(WasmError::Compile("unexpected end of wasm section".into()));
        };
        self.pos = end;
        Ok(slice)
    }

    pub(crate) fn read_u32_leb(&mut self) -> Result<u32, WasmError> {
        let mut out: u32 = 0;
        for step in 0..MAX_LEB_BYTES_U32 {
            let byte = self.read_u8()?;
            let low = u32::from(byte & 0x7f);
            if step == 4 && (byte & 0xf0) != 0 {
                return Err(WasmError::Compile("u32 LEB128 overflow".into()));
            }
            out |= low << (step * 7);
            if (byte & 0x80) == 0 {
                return Ok(out);
            }
        }
        Err(WasmError::Compile("u32 LEB128 exceeded 5 bytes".into()))
    }

    pub(crate) fn read_i32_leb(&mut self) -> Result<i32, WasmError> {
        let mut out: i32 = 0;
        for step in 0..MAX_LEB_BYTES_U32 {
            let byte = self.read_u8()?;
            let shift = step * 7;
            if step == 4 {
                let sign_ok = (byte & 0x80) == 0
                    && ((byte & 0x40) == 0 && (byte & 0x78) == 0
                        || (byte & 0x40) != 0 && (byte & 0x78) == 0x78);
                if !sign_ok {
                    return Err(WasmError::Compile("i32 LEB128 overflow".into()));
                }
            }
            out |= i32::from(byte & 0x7f) << shift;
            if (byte & 0x80) == 0 {
                if shift + 7 < 32 && (byte & 0x40) != 0 {
                    out |= !0i32 << (shift + 7);
                }
                return Ok(out);
            }
        }
        Err(WasmError::Compile("i32 LEB128 exceeded 5 bytes".into()))
    }

    pub(crate) fn read_i64_leb(&mut self) -> Result<i64, WasmError> {
        let mut out: i64 = 0;
        for step in 0..MAX_LEB_BYTES_U64 {
            let byte = self.read_u8()?;
            let shift = step * 7;
            if step == 9 {
                let ok = (byte & 0x80) == 0 && (byte == 0x00 || byte == 0x7f);
                if !ok {
                    return Err(WasmError::Compile("i64 LEB128 overflow".into()));
                }
            }
            out |= i64::from(byte & 0x7f) << shift;
            if (byte & 0x80) == 0 {
                if shift + 7 < 64 && (byte & 0x40) != 0 {
                    out |= !0i64 << (shift + 7);
                }
                return Ok(out);
            }
        }
        Err(WasmError::Compile("i64 LEB128 exceeded 10 bytes".into()))
    }

    pub(crate) fn read_f32(&mut self) -> Result<f32, WasmError> {
        let s = self.read_slice(4)?;
        Ok(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    pub(crate) fn read_f64(&mut self) -> Result<f64, WasmError> {
        let s = self.read_slice(8)?;
        Ok(f64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }

    pub(crate) fn read_name(&mut self) -> Result<String, WasmError> {
        let len = self.read_u32_leb()? as usize;
        let bytes = self.read_slice(len)?;
        std::str::from_utf8(bytes)
            .map(str::to_string)
            .map_err(|_| WasmError::Compile("invalid UTF-8 name in wasm module".into()))
    }

    pub(crate) fn read_val_type(&mut self) -> Result<ValType, WasmError> {
        ValType::from_byte(self.read_u8()?)
    }

    pub(crate) fn read_block_type(&mut self) -> Result<BlockType, WasmError> {
        let byte = self.read_u8()?;
        if byte == 0x40 {
            Ok(BlockType::Empty)
        } else {
            Ok(BlockType::Value(ValType::from_byte(byte)?))
        }
    }

    pub(crate) fn read_limits(&mut self, max_bound: u32) -> Result<Limits, WasmError> {
        let flags = self.read_u8()?;
        let initial = self.read_u32_leb()?;
        let maximum = match flags {
            0x00 => None,
            0x01 => Some(self.read_u32_leb()?),
            other => {
                return Err(WasmError::Compile(format!(
                    "invalid limits flag byte 0x{other:02x}"
                )));
            }
        };
        if let Some(max) = maximum
            && initial > max
        {
            return Err(WasmError::Compile("limits min exceeds max".into()));
        }
        if initial > max_bound {
            return Err(WasmError::Compile("limits exceed runtime max".into()));
        }
        Ok(Limits { initial, maximum })
    }

    pub(crate) fn read_global_type(&mut self) -> Result<GlobalType, WasmError> {
        let val_type = self.read_val_type()?;
        let mutable = match self.read_u8()? {
            0x00 => false,
            0x01 => true,
            other => {
                return Err(WasmError::Compile(format!(
                    "invalid global mutability 0x{other:02x}"
                )));
            }
        };
        Ok(GlobalType { val_type, mutable })
    }
}
