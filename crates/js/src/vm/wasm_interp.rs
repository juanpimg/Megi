//! Minimal WebAssembly MVP interpreter for the native VM (Core 1.0).
//!
//! Supports the type/import/function/table/memory/global/export/start/code/
//! data sections and the numeric/control/memory instruction subset real
//! compiler output needs. Unsupported features surface as typed errors at
//! decode/instantiate time instead of panicking.

use std::sync::Arc;

use super::value::Value;

use super::wasm_decode::eval_const_expr;
pub(super) use super::wasm_types::*;

pub(super) use super::wasm_decode::decode_module;

/// A live instance: module plus mutable memory/global/import state.
pub(super) struct WasmInstance {
    pub module: Arc<Module>,
    pub memories: Vec<Vec<u8>>,
    pub globals: Vec<WasmValue>,
    /// JS-imported functions in import order (only Func imports are stored).
    pub import_funcs: Vec<Value>,
}

/// Instantiates a decoded module with JS-imported functions/globals resolved
/// from `imports` values (module name -> object value lookup done by caller
/// through `import_funcs`/`import_globals` in import order).
pub(super) fn instantiate(
    module: Module,
    import_funcs: Vec<Value>,
    import_globals: Vec<WasmValue>,
) -> Result<WasmInstance, String> {
    let mut memories: Vec<Vec<u8>> = Vec::new();
    for _ in 0..module.imported_memories {
        memories.push(Vec::new());
    }
    if module.mem_min > 0
        || module.imported_memories == 0 && module.datas.iter().any(|d| d.mem_index == 0)
    {
        memories.push(vec![0_u8; module.mem_min as usize * 65_536]);
    }
    let mut globals = import_globals;
    for init in &module.globals {
        let value = eval_const_expr(&init.expr, &globals)?;
        globals.push(value.coerce(init.ty));
    }
    let mut datas = module.datas.clone();
    for seg in &mut datas {
        let offset = eval_const_expr(&seg.offset_expr, &globals)?.as_i32() as usize;
        let mem = memories
            .get_mut(seg.mem_index as usize)
            .ok_or("data segment memory index out of range")?;
        let end = offset
            .checked_add(seg.bytes.len())
            .ok_or("data segment overflows memory")?;
        if end > mem.len() {
            return Err("data segment overflows memory".to_owned());
        }
        mem[offset..end].copy_from_slice(&seg.bytes);
    }
    let _ = &datas;
    Ok(WasmInstance {
        module: Arc::new(module),
        memories,
        globals,
        import_funcs,
    })
}

pub(super) fn func_type_of(module: &Module, func_idx: u32) -> Result<FuncType, String> {
    let mut remaining = func_idx;
    for import in &module.imports {
        if let ImportKind::Func(type_idx) = import.kind {
            if remaining == 0 {
                return module
                    .types
                    .get(type_idx as usize)
                    .cloned()
                    .ok_or_else(|| "import type index out of range".to_owned());
            }
            remaining -= 1;
        }
    }
    let type_idx = module
        .func_types
        .get(remaining as usize)
        .ok_or("function index out of range")?;
    module
        .types
        .get(*type_idx as usize)
        .cloned()
        .ok_or_else(|| "function type index out of range".to_owned())
}

pub(super) fn imported_func_count(module: &Module) -> usize {
    module
        .imports
        .iter()
        .filter(|i| matches!(i.kind, ImportKind::Func(_)))
        .count()
}
