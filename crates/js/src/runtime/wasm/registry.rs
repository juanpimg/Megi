//! Realm-owned arena of compiled Wasm modules, live instances, and linear memories.

use std::sync::Arc;

use super::decode::decode_module;
use super::memory::WasmMemory;
use super::model::{ResolvedImports, WasmCallState, WasmInstance, WasmModule};
use super::ops::{ExportDesc, ExportSummary, ImportDesc, Limits, ValType, WasmError, WasmLimits};

/// Encapsulated per-realm arena stored on `Host` for compiled/instantiated Wasm state.
#[derive(Default)]
pub struct WasmRegistry {
    limits: WasmLimits,
    modules: Vec<Arc<WasmModule>>,
    instances: Vec<Option<WasmInstance>>,
    memories: Vec<WasmMemory>,
}

impl WasmRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn validate(&self, bytes: &[u8]) -> bool {
        decode_module(bytes, self.limits).is_ok()
    }

    pub fn compile(&mut self, bytes: &[u8]) -> Result<u32, WasmError> {
        let decoded = decode_module(bytes, self.limits)?;
        let module = Arc::new(WasmModule::from_decoded(decoded));
        let id = self.modules.len() as u32;
        self.modules.push(module);
        Ok(id)
    }

    pub fn module_exports(&self, module_id: u32) -> Result<Vec<ExportDesc>, WasmError> {
        self.modules
            .get(module_id as usize)
            .map(|m| m.clone_descriptors().0)
            .ok_or_else(|| WasmError::Runtime("invalid WebAssembly.Module handle".into()))
    }

    pub fn module_imports(&self, module_id: u32) -> Result<Vec<ImportDesc>, WasmError> {
        self.modules
            .get(module_id as usize)
            .map(|m| m.clone_descriptors().1)
            .ok_or_else(|| WasmError::Runtime("invalid WebAssembly.Module handle".into()))
    }

    pub fn create_memory(&mut self, limits: Limits) -> Result<u32, WasmError> {
        let mem = WasmMemory::new(limits, self.limits.max_memory_pages)?;
        let id = self.memories.len() as u32;
        self.memories.push(mem);
        Ok(id)
    }

    pub fn memory_bytes(&self, memory_id: u32) -> Result<Vec<u8>, WasmError> {
        self.memories
            .get(memory_id as usize)
            .map(|m| m.bytes().to_vec())
            .ok_or_else(|| WasmError::Runtime("invalid WebAssembly.Memory handle".into()))
    }

    pub fn replace_memory_bytes(&mut self, memory_id: u32, bytes: &[u8]) -> Result<(), WasmError> {
        self.memories
            .get_mut(memory_id as usize)
            .ok_or_else(|| WasmError::Runtime("invalid WebAssembly.Memory handle".into()))?
            .replace_bytes(bytes)
    }

    pub fn grow_memory(&mut self, memory_id: u32, delta: u32) -> Result<i32, WasmError> {
        Ok(self
            .memories
            .get_mut(memory_id as usize)
            .ok_or_else(|| WasmError::Runtime("invalid WebAssembly.Memory handle".into()))?
            .grow(delta))
    }

    pub fn instantiate(
        &mut self,
        module_id: u32,
        imports: &ResolvedImports,
    ) -> Result<(u32, Option<u32>), WasmError> {
        let module = Arc::clone(
            self.modules
                .get(module_id as usize)
                .ok_or_else(|| WasmError::Link("invalid WebAssembly.Module handle".into()))?,
        );
        let (instance, start_fn) =
            module.build_instance(imports, &mut self.memories, self.limits)?;
        let inst_id = self.instances.len() as u32;
        self.instances.push(Some(instance));
        Ok((inst_id, start_fn))
    }

    pub fn exports_summary(&self, inst_id: u32) -> Result<Vec<ExportSummary>, WasmError> {
        self.instance_ref(inst_id)
            .map(WasmInstance::exports_summary)
    }

    pub fn export_func_target(
        &self,
        inst_id: u32,
        name: &str,
    ) -> Result<(u32, Vec<ValType>), WasmError> {
        self.instance_ref(inst_id)?.export_func_target(name)
    }

    pub fn take_call_state(&mut self, inst_id: u32) -> Result<WasmCallState, WasmError> {
        let instance = self
            .instances
            .get_mut(inst_id as usize)
            .and_then(Option::take)
            .ok_or_else(|| WasmError::Runtime("wasm instance handle unavailable".into()))?;
        let memories = std::mem::take(&mut self.memories);
        Ok(WasmCallState::new(inst_id, instance, memories))
    }

    pub fn restore_call_state(&mut self, state: WasmCallState) {
        let (inst_id, instance, memories) = state.into_parts();
        self.memories = memories;
        if let Some(slot) = self.instances.get_mut(inst_id as usize) {
            *slot = Some(instance);
        }
    }

    fn instance_ref(&self, instance_id: u32) -> Result<&WasmInstance, WasmError> {
        self.instances
            .get(instance_id as usize)
            .and_then(Option::as_ref)
            .ok_or_else(|| WasmError::Runtime("invalid wasm instance handle".into()))
    }
}
