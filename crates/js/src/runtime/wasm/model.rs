//! Compiled module representation, instantiation logic, and detached call state.
//!
//! Spec: W3C WebAssembly Core 1.0 §4.5 (Allocation & Instantiation).

use std::collections::HashMap;
use std::sync::Arc;

use super::memory::WasmMemory;
use super::ops::{
    DecodedModule, ExportDesc, ExportSummary, ExternKind, FuncBody, FuncType, ImportDesc,
    ImportKind, Limits, ValType, WasmError, WasmLimits, WasmValue, eval_const_expr,
};

/// Host-resolved import values passed into module instantiation.
#[derive(Default)]
pub struct ResolvedImports {
    pub memories: Vec<(String, String, u32)>,
    pub globals: Vec<(String, String, WasmValue, bool)>,
    pub functions_present: Vec<(String, String)>,
}

/// Decoded, structurally validated Wasm binary module (immutable, `Send + Sync`).
#[derive(Clone, Debug)]
pub struct WasmModule {
    types: Vec<FuncType>,
    imports: Vec<ImportDesc>,
    func_type_indices: Vec<u32>,
    tables: Vec<Limits>,
    memories: Vec<Limits>,
    globals: Vec<super::ops::GlobalDef>,
    exports: Vec<ExportDesc>,
    start: Option<u32>,
    elements: Vec<super::ops::ElemSegment>,
    codes: Vec<FuncBody>,
    data: Vec<super::ops::DataSegment>,
}

impl WasmModule {
    pub(crate) fn from_decoded(d: DecodedModule) -> Self {
        Self {
            types: d.types,
            imports: d.imports,
            func_type_indices: d.func_type_indices,
            tables: d.tables,
            memories: d.memories,
            globals: d.globals,
            exports: d.exports,
            start: d.start,
            elements: d.elements,
            codes: d.codes,
            data: d.data,
        }
    }

    /// Returns cloned export and import descriptors without leaking internal fields.
    pub(crate) fn clone_descriptors(&self) -> (Vec<ExportDesc>, Vec<ImportDesc>) {
        (self.exports.clone(), self.imports.clone())
    }

    pub(crate) fn type_by_idx(&self, ty: u32) -> Option<&FuncType> {
        self.types.get(ty as usize)
    }

    pub(crate) fn local_body(&self, local_idx: usize) -> Result<&FuncBody, WasmError> {
        self.codes
            .get(local_idx)
            .ok_or_else(|| WasmError::Runtime("local code index out of bounds".into()))
    }

    pub(crate) fn func_type(&self, func_idx: u32) -> Result<&FuncType, WasmError> {
        let mut seen = 0u32;
        for imp in &self.imports {
            if let ImportKind::Function(ty) = imp.kind {
                if seen == func_idx {
                    return self
                        .types
                        .get(ty as usize)
                        .ok_or_else(|| WasmError::Runtime("invalid type index".into()));
                }
                seen += 1;
            }
        }
        let local = (func_idx - seen) as usize;
        let ty = *self
            .func_type_indices
            .get(local)
            .ok_or_else(|| WasmError::Runtime("function index out of bounds".into()))?;
        self.types
            .get(ty as usize)
            .ok_or_else(|| WasmError::Runtime("type index out of bounds".into()))
    }

    /// Links imports, allocates memory/table, applies segments, and returns `(instance, start_fn)`.
    pub(crate) fn build_instance(
        self: &Arc<Self>,
        imports: &ResolvedImports,
        memories: &mut Vec<WasmMemory>,
        limits: WasmLimits,
    ) -> Result<(WasmInstance, Option<u32>), WasmError> {
        let mut imported_funcs = Vec::new();
        let mut memory_id = None;
        let mut globals = Vec::new();
        let mut imp_vals = Vec::new();
        let mut table = Vec::new();

        for imp in &self.imports {
            match &imp.kind {
                ImportKind::Function(ty) => {
                    let ok = imports
                        .functions_present
                        .iter()
                        .any(|(m, n)| m == &imp.module && n == &imp.name);
                    if !ok {
                        return Err(WasmError::Link(format!(
                            "missing function import '{}.{}'",
                            imp.module, imp.name
                        )));
                    }
                    imported_funcs.push((imp.module.clone(), imp.name.clone(), *ty));
                }
                ImportKind::Memory(req) => {
                    let (_, _, id) = imports
                        .memories
                        .iter()
                        .find(|(m, n, _)| m == &imp.module && n == &imp.name)
                        .ok_or_else(|| {
                            WasmError::Link(format!(
                                "missing memory import '{}.{}'",
                                imp.module, imp.name
                            ))
                        })?;
                    let mem = memories
                        .get(*id as usize)
                        .ok_or_else(|| WasmError::Link("invalid imported memory".into()))?;
                    if mem.page_count() < req.initial {
                        return Err(WasmError::Link("imported memory too small".into()));
                    }
                    memory_id = Some(*id);
                }
                ImportKind::Global(gty) => {
                    let (_, _, val, mut_flag) = imports
                        .globals
                        .iter()
                        .find(|(m, n, _, _)| m == &imp.module && n == &imp.name)
                        .ok_or_else(|| {
                            WasmError::Link(format!(
                                "missing global import '{}.{}'",
                                imp.module, imp.name
                            ))
                        })?;
                    if *mut_flag != gty.mutable {
                        return Err(WasmError::Link("global mutability mismatch".into()));
                    }
                    globals.push((*val, *mut_flag));
                    imp_vals.push(*val);
                }
                ImportKind::Table(lim) => table = vec![None; lim.initial as usize],
            }
        }
        if memory_id.is_none()
            && let Some(lim) = self.memories.first()
        {
            let mem = WasmMemory::new(*lim, limits.max_memory_pages)?;
            let id = memories.len() as u32;
            memories.push(mem);
            memory_id = Some(id);
        }
        if table.is_empty()
            && let Some(lim) = self.tables.first()
        {
            table = vec![None; lim.initial as usize];
        }
        for g in &self.globals {
            let val = eval_const_expr(&g.init, &imp_vals)?;
            globals.push((val, g.ty.mutable));
        }
        self.apply_segments(&imp_vals, memory_id, &mut table, memories)?;

        let export_map = self
            .exports
            .iter()
            .map(|e| (e.name.clone(), (e.kind, e.index)))
            .collect();
        let instance = WasmInstance {
            module: Arc::clone(self),
            limits,
            imported_funcs,
            memory_id,
            table,
            globals,
            export_map,
        };
        Ok((instance, self.start))
    }

    fn apply_segments(
        &self,
        imp_vals: &[WasmValue],
        memory_id: Option<u32>,
        table: &mut [Option<u32>],
        memories: &mut [WasmMemory],
    ) -> Result<(), WasmError> {
        for elem in &self.elements {
            if elem.table_index != 0 {
                return Err(WasmError::Link("element references missing table".into()));
            }
            let WasmValue::I32(off) = eval_const_expr(&elem.offset_expr, imp_vals)? else {
                return Err(WasmError::Link("element offset must be i32".into()));
            };
            let start = off as u32 as usize;
            let end = start
                .checked_add(elem.func_indices.len())
                .ok_or_else(|| WasmError::Link("element overflow".into()))?;
            if end > table.len() {
                return Err(WasmError::Link("element segment out of bounds".into()));
            }
            for (i, &fidx) in elem.func_indices.iter().enumerate() {
                table[start + i] = Some(fidx);
            }
        }
        for seg in &self.data {
            if seg.mem_index != 0 {
                return Err(WasmError::Link("data references missing memory".into()));
            }
            let Some(mid) = memory_id else {
                return Err(WasmError::Link("data segment with no memory".into()));
            };
            let WasmValue::I32(off) = eval_const_expr(&seg.offset_expr, imp_vals)? else {
                return Err(WasmError::Link("data offset must be i32".into()));
            };
            memories
                .get_mut(mid as usize)
                .ok_or_else(|| WasmError::Link("missing target memory".into()))?
                .write_at(off as u32 as usize, &seg.bytes)
                .map_err(|_| WasmError::Link("data segment does not fit in memory".into()))?;
        }
        Ok(())
    }
}

/// Live instantiated Wasm module state (`globals`, indirect `table`, memory handle).
#[derive(Clone, Debug)]
pub struct WasmInstance {
    module: Arc<WasmModule>,
    limits: WasmLimits,
    imported_funcs: Vec<(String, String, u32)>,
    memory_id: Option<u32>,
    table: Vec<Option<u32>>,
    globals: Vec<(WasmValue, bool)>,
    export_map: HashMap<String, (ExternKind, u32)>,
}

impl WasmInstance {
    pub(crate) fn limits(&self) -> WasmLimits {
        self.limits
    }

    pub(crate) fn module_arc(&self) -> Arc<WasmModule> {
        Arc::clone(&self.module)
    }

    pub(crate) fn local_body_idx(&self, idx: u32) -> Result<usize, WasmError> {
        (idx as usize)
            .checked_sub(self.imported_funcs.len())
            .ok_or_else(|| WasmError::Runtime("not a local function".into()))
    }

    pub(crate) fn imported_func(&self, idx: u32) -> Option<(String, String, &FuncType)> {
        let (m, n, ty) = self.imported_funcs.get(idx as usize)?;
        Some((m.clone(), n.clone(), self.module.type_by_idx(*ty)?))
    }

    pub(crate) fn func_param_count(&self, idx: u32) -> Result<usize, WasmError> {
        Ok(self.module.func_type(idx)?.params.len())
    }

    pub(crate) fn verify_func_type(
        &self,
        func_idx: u32,
        expected_ty: u32,
    ) -> Result<(), WasmError> {
        let actual = self.module.func_type(func_idx)?;
        let expected = self
            .module
            .type_by_idx(expected_ty)
            .ok_or_else(|| WasmError::Runtime("invalid call_indirect type".into()))?;
        if actual != expected {
            return Err(WasmError::Runtime("indirect call type mismatch".into()));
        }
        Ok(())
    }

    pub(crate) fn table_entry(&self, elem_idx: u32) -> Result<u32, WasmError> {
        self.table
            .get(elem_idx as usize)
            .copied()
            .flatten()
            .ok_or_else(|| WasmError::Runtime("uninitialized table element".into()))
    }

    pub(crate) fn primary_memory_id(&self) -> Result<u32, WasmError> {
        self.memory_id
            .ok_or_else(|| WasmError::Runtime("module has no linear memory".into()))
    }

    pub(crate) fn get_global(&self, idx: u32) -> Result<WasmValue, WasmError> {
        self.globals
            .get(idx as usize)
            .map(|(v, _)| *v)
            .ok_or_else(|| WasmError::Runtime("global index out of bounds".into()))
    }

    pub(crate) fn set_global(&mut self, idx: u32, val: WasmValue) -> Result<(), WasmError> {
        let entry = self
            .globals
            .get_mut(idx as usize)
            .ok_or_else(|| WasmError::Runtime("global index out of bounds".into()))?;
        if !entry.1 {
            return Err(WasmError::Runtime("cannot mutate immutable global".into()));
        }
        entry.0 = val;
        Ok(())
    }

    pub fn export_func_target(&self, name: &str) -> Result<(u32, Vec<ValType>), WasmError> {
        let (kind, idx) = self
            .export_map
            .get(name)
            .copied()
            .ok_or_else(|| WasmError::Runtime(format!("export '{name}' not found")))?;
        if kind != ExternKind::Function {
            return Err(WasmError::Runtime(format!(
                "export '{name}' is not a function"
            )));
        }
        let ty = self.module.func_type(idx)?;
        Ok((idx, ty.params.clone()))
    }

    pub fn exports_summary(&self) -> Vec<ExportSummary> {
        self.module
            .exports
            .iter()
            .map(|exp| {
                let mem_id = (exp.kind == ExternKind::Memory)
                    .then_some(self.memory_id)
                    .flatten();
                let global_val = (exp.kind == ExternKind::Global)
                    .then(|| self.globals.get(exp.index as usize).map(|(v, _)| *v))
                    .flatten();
                (exp.name.clone(), exp.kind, mem_id, global_val)
            })
            .collect()
    }
}

/// Detached execution bundle so `Host` borrows are never held across JS import calls.
pub struct WasmCallState {
    inst_id: u32,
    instance: WasmInstance,
    memories: Vec<WasmMemory>,
}

impl WasmCallState {
    pub(crate) fn new(inst_id: u32, instance: WasmInstance, memories: Vec<WasmMemory>) -> Self {
        Self {
            inst_id,
            instance,
            memories,
        }
    }

    pub(crate) fn parts_mut(&mut self) -> (&mut WasmInstance, &mut [WasmMemory]) {
        (&mut self.instance, &mut self.memories)
    }

    pub(crate) fn into_parts(self) -> (u32, WasmInstance, Vec<WasmMemory>) {
        (self.inst_id, self.instance, self.memories)
    }
}
