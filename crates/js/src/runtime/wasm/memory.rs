//! Linear memory storage and host environment trait (Core 1.0 §4.2.8).

use super::ops::{Limits, ValType, WASM_PAGE_BYTES, WasmError, WasmValue};

/// Host-provided callback interface invoked when Wasm calls an imported JS function.
pub(crate) trait WasmHostEnv {
    fn call_import(
        &mut self,
        module: &str,
        name: &str,
        args: &[WasmValue],
        results: &[ValType],
    ) -> Result<Vec<WasmValue>, WasmError>;

    fn memory_mut(&mut self, memory_id: u32) -> Result<&mut WasmMemory, WasmError>;
}

/// Resizable linear byte memory (W3C WebAssembly Core 1.0 §4.2.8).
#[derive(Clone, Debug)]
pub struct WasmMemory {
    data: Vec<u8>,
    maximum: Option<u32>,
    cap_pages: u32,
}

impl WasmMemory {
    pub fn new(limits: Limits, cap_pages: u32) -> Result<Self, WasmError> {
        let bound = limits.maximum.map_or(cap_pages, |m| m.min(cap_pages));
        if limits.initial > bound {
            return Err(WasmError::Runtime("initial memory exceeds limit".into()));
        }
        Ok(Self {
            data: vec![0u8; (limits.initial as usize) * WASM_PAGE_BYTES],
            maximum: limits.maximum,
            cap_pages: bound,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    pub fn page_count(&self) -> u32 {
        (self.data.len() / WASM_PAGE_BYTES) as u32
    }

    pub fn write_at(&mut self, offset: usize, src: &[u8]) -> Result<(), WasmError> {
        let end = offset
            .checked_add(src.len())
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| WasmError::Runtime("out of bounds memory write".into()))?;
        self.data[offset..end].copy_from_slice(src);
        Ok(())
    }

    /// Replaces the full buffer when its length matches `self.data.len()` (JS view sync).
    pub fn replace_bytes(&mut self, bytes: &[u8]) -> Result<(), WasmError> {
        if bytes.len() != self.data.len() {
            return Err(WasmError::Runtime("memory sync size mismatch".into()));
        }
        self.data.copy_from_slice(bytes);
        Ok(())
    }

    /// Grows memory by `delta` 64 KiB pages, returning previous page count or `-1` on limit.
    pub fn grow(&mut self, delta: u32) -> i32 {
        let current = self.page_count();
        let Some(target) = current.checked_add(delta) else {
            return -1;
        };
        let hard_max = self
            .maximum
            .map_or(self.cap_pages, |m| m.min(self.cap_pages));
        if target > hard_max {
            return -1;
        }
        self.data.resize((target as usize) * WASM_PAGE_BYTES, 0);
        current as i32
    }
}
