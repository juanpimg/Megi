//! Section decoder and structural validator for W3C WebAssembly Core 1.0 (§5.5).

use std::collections::HashSet;

use super::cursor::Cursor;
use super::decode_ops::decode_expr;
use super::ops::{
    DataSegment, DecodedModule, ElemSegment, ExportDesc, ExternKind, FuncBody, FuncType, GlobalDef,
    ImportDesc, ImportKind, Limits, WasmError, WasmLimits,
};

const WASM_MAGIC: [u8; 4] = [0x00, 0x61, 0x73, 0x6d];
const WASM_VERSION: [u8; 4] = [0x01, 0x00, 0x00, 0x00];
const MAX_SECTION_ITEMS: usize = 65_536;
const MAX_TABLE_SIZE: u32 = 65_536;

/// Decodes and validates a complete W3C WebAssembly Core 1.0 binary module.
pub(crate) fn decode_module(bytes: &[u8], limits: WasmLimits) -> Result<DecodedModule, WasmError> {
    if bytes.len() > limits.max_module_bytes {
        return Err(WasmError::Compile("wasm module exceeds byte limit".into()));
    }
    let mut cursor = Cursor::new(bytes);
    if cursor.read_slice(4)? != WASM_MAGIC {
        return Err(WasmError::Compile("invalid wasm magic header".into()));
    }
    if cursor.read_slice(4)? != WASM_VERSION {
        return Err(WasmError::Compile("unsupported wasm binary version".into()));
    }

    let mut parsed = ParsedSections::default();
    let mut last_section_id: u8 = 0;

    while !cursor.is_eof() {
        let id = cursor.read_u8()?;
        let len = cursor.read_u32_leb()? as usize;
        let payload = cursor.read_slice(len)?;
        if id != 0 {
            if id <= last_section_id {
                return Err(WasmError::Compile(format!(
                    "out-of-order or duplicate section {id}"
                )));
            }
            last_section_id = id;
        }
        decode_section(id, payload, &mut parsed, limits)?;
    }

    validate_and_finish(parsed)
}

#[derive(Default)]
struct ParsedSections {
    types: Vec<FuncType>,
    imports: Vec<ImportDesc>,
    func_type_indices: Vec<u32>,
    tables: Vec<Limits>,
    memories: Vec<Limits>,
    globals: Vec<GlobalDef>,
    exports: Vec<ExportDesc>,
    start: Option<u32>,
    elements: Vec<ElemSegment>,
    codes: Vec<FuncBody>,
    data: Vec<DataSegment>,
}

fn read_count(c: &mut Cursor<'_>) -> Result<usize, WasmError> {
    let count = c.read_u32_leb()? as usize;
    if count > MAX_SECTION_ITEMS {
        return Err(WasmError::Compile(
            "section element count exceeds cap".into(),
        ));
    }
    Ok(count)
}

fn decode_section(
    id: u8,
    payload: &[u8],
    out: &mut ParsedSections,
    limits: WasmLimits,
) -> Result<(), WasmError> {
    let mut c = Cursor::new(payload);
    match id {
        0 => {
            let _name = c.read_name()?;
            return Ok(());
        }
        1 => decode_types(&mut c, &mut out.types)?,
        2 => decode_imports(&mut c, &mut out.imports, limits)?,
        3 => {
            for _ in 0..read_count(&mut c)? {
                out.func_type_indices.push(c.read_u32_leb()?);
            }
        }
        4 => decode_tables(&mut c, &mut out.tables)?,
        5 => {
            for _ in 0..read_count(&mut c)? {
                out.memories.push(c.read_limits(limits.max_memory_pages)?);
            }
        }
        6 => decode_globals(&mut c, &mut out.globals)?,
        7 => decode_exports(&mut c, &mut out.exports)?,
        8 => out.start = Some(c.read_u32_leb()?),
        9 => decode_elements(&mut c, &mut out.elements)?,
        10 => decode_codes(&mut c, &mut out.codes)?,
        11 => decode_data(&mut c, &mut out.data)?,
        other => return Err(WasmError::Compile(format!("unknown section id {other}"))),
    }
    if !c.is_eof() {
        return Err(WasmError::Compile(format!(
            "trailing {} bytes in section {id}",
            c.remaining()
        )));
    }
    Ok(())
}

fn decode_types(c: &mut Cursor<'_>, out: &mut Vec<FuncType>) -> Result<(), WasmError> {
    for _ in 0..read_count(c)? {
        if c.read_u8()? != 0x60 {
            return Err(WasmError::Compile("expected 0x60 functype tag".into()));
        }
        let mut params = Vec::with_capacity(read_count(c)?);
        for _ in 0..params.capacity() {
            params.push(c.read_val_type()?);
        }
        let mut results = Vec::with_capacity(read_count(c)?);
        for _ in 0..results.capacity() {
            results.push(c.read_val_type()?);
        }
        out.push(FuncType { params, results });
    }
    Ok(())
}

fn decode_imports(
    c: &mut Cursor<'_>,
    out: &mut Vec<ImportDesc>,
    limits: WasmLimits,
) -> Result<(), WasmError> {
    for _ in 0..read_count(c)? {
        let module = c.read_name()?;
        let name = c.read_name()?;
        let kind = match c.read_u8()? {
            0x00 => ImportKind::Function(c.read_u32_leb()?),
            0x01 => {
                if c.read_u8()? != 0x70 {
                    return Err(WasmError::Compile(
                        "expected funcref on table import".into(),
                    ));
                }
                ImportKind::Table(c.read_limits(MAX_TABLE_SIZE)?)
            }
            0x02 => ImportKind::Memory(c.read_limits(limits.max_memory_pages)?),
            0x03 => ImportKind::Global(c.read_global_type()?),
            tag => {
                return Err(WasmError::Compile(format!(
                    "invalid import kind 0x{tag:02x}"
                )));
            }
        };
        out.push(ImportDesc { module, name, kind });
    }
    Ok(())
}

fn decode_tables(c: &mut Cursor<'_>, out: &mut Vec<Limits>) -> Result<(), WasmError> {
    for _ in 0..read_count(c)? {
        if c.read_u8()? != 0x70 {
            return Err(WasmError::Compile(
                "expected funcref element type 0x70".into(),
            ));
        }
        out.push(c.read_limits(MAX_TABLE_SIZE)?);
    }
    Ok(())
}

fn decode_globals(c: &mut Cursor<'_>, out: &mut Vec<GlobalDef>) -> Result<(), WasmError> {
    for _ in 0..read_count(c)? {
        let ty = c.read_global_type()?;
        let init = decode_expr(c)?;
        out.push(GlobalDef { ty, init });
    }
    Ok(())
}

fn decode_exports(c: &mut Cursor<'_>, out: &mut Vec<ExportDesc>) -> Result<(), WasmError> {
    for _ in 0..read_count(c)? {
        let name = c.read_name()?;
        let kind = match c.read_u8()? {
            0x00 => ExternKind::Function,
            0x01 => ExternKind::Table,
            0x02 => ExternKind::Memory,
            0x03 => ExternKind::Global,
            tag => {
                return Err(WasmError::Compile(format!(
                    "invalid export kind 0x{tag:02x}"
                )));
            }
        };
        let index = c.read_u32_leb()?;
        out.push(ExportDesc { name, kind, index });
    }
    Ok(())
}

fn decode_elements(c: &mut Cursor<'_>, out: &mut Vec<ElemSegment>) -> Result<(), WasmError> {
    for _ in 0..read_count(c)? {
        let table_index = c.read_u32_leb()?;
        let offset_expr = decode_expr(c)?;
        let count = read_count(c)?;
        let mut func_indices = Vec::with_capacity(count);
        for _ in 0..count {
            func_indices.push(c.read_u32_leb()?);
        }
        out.push(ElemSegment {
            table_index,
            offset_expr,
            func_indices,
        });
    }
    Ok(())
}

fn decode_codes(c: &mut Cursor<'_>, out: &mut Vec<FuncBody>) -> Result<(), WasmError> {
    for _ in 0..read_count(c)? {
        let body_len = c.read_u32_leb()? as usize;
        let body_bytes = c.read_slice(body_len)?;
        let mut bc = Cursor::new(body_bytes);
        let mut locals = Vec::new();
        for _ in 0..read_count(&mut bc)? {
            let run = bc.read_u32_leb()? as usize;
            let ty = bc.read_val_type()?;
            if locals.len().saturating_add(run) > MAX_SECTION_ITEMS {
                return Err(WasmError::Compile("function locals exceed limit".into()));
            }
            locals.extend(std::iter::repeat_n(ty, run));
        }
        let ops = decode_expr(&mut bc)?;
        if !bc.is_eof() {
            return Err(WasmError::Compile(
                "trailing bytes after function body".into(),
            ));
        }
        out.push(FuncBody::compile(locals, ops)?);
    }
    Ok(())
}

fn decode_data(c: &mut Cursor<'_>, out: &mut Vec<DataSegment>) -> Result<(), WasmError> {
    for _ in 0..read_count(c)? {
        let mem_index = c.read_u32_leb()?;
        let offset_expr = decode_expr(c)?;
        let len = c.read_u32_leb()? as usize;
        let bytes = c.read_slice(len)?.to_vec();
        out.push(DataSegment {
            mem_index,
            offset_expr,
            bytes,
        });
    }
    Ok(())
}

fn validate_and_finish(p: ParsedSections) -> Result<DecodedModule, WasmError> {
    if p.func_type_indices.len() != p.codes.len() {
        return Err(WasmError::Compile("function/code counts must match".into()));
    }
    let imp_funcs = p
        .imports
        .iter()
        .filter(|i| matches!(i.kind, ImportKind::Function(_)))
        .count();
    let imp_tables = p
        .imports
        .iter()
        .filter(|i| matches!(i.kind, ImportKind::Table(_)))
        .count();
    let imp_mems = p
        .imports
        .iter()
        .filter(|i| matches!(i.kind, ImportKind::Memory(_)))
        .count();
    let imp_globals = p
        .imports
        .iter()
        .filter(|i| matches!(i.kind, ImportKind::Global(_)))
        .count();

    if imp_tables + p.tables.len() > 1 || imp_mems + p.memories.len() > 1 {
        return Err(WasmError::Compile(
            "MVP allows at most 1 table and 1 memory".into(),
        ));
    }
    for imp in &p.imports {
        if let ImportKind::Function(ty) = imp.kind
            && (ty as usize) >= p.types.len()
        {
            return Err(WasmError::Compile("import references invalid type".into()));
        }
    }
    for &ty in &p.func_type_indices {
        if (ty as usize) >= p.types.len() {
            return Err(WasmError::Compile(
                "function references invalid type".into(),
            ));
        }
    }
    let total_funcs = imp_funcs + p.func_type_indices.len();
    let total_tables = imp_tables + p.tables.len();
    let total_mems = imp_mems + p.memories.len();
    let total_globals = imp_globals + p.globals.len();

    if let Some(start_idx) = p.start {
        if (start_idx as usize) >= total_funcs {
            return Err(WasmError::Compile("start index out of bounds".into()));
        }
        let sig = func_type_for(&p.types, &p.imports, &p.func_type_indices, start_idx);
        if !sig.params.is_empty() || !sig.results.is_empty() {
            return Err(WasmError::Compile(
                "start fn must have signature ()->()".into(),
            ));
        }
    }
    let mut seen_exports = HashSet::new();
    for exp in &p.exports {
        if !seen_exports.insert(exp.name.as_str()) {
            return Err(WasmError::Compile(format!(
                "duplicate export '{}'",
                exp.name
            )));
        }
        let limit = match exp.kind {
            ExternKind::Function => total_funcs,
            ExternKind::Table => total_tables,
            ExternKind::Memory => total_mems,
            ExternKind::Global => total_globals,
        };
        if (exp.index as usize) >= limit {
            return Err(WasmError::Compile(format!(
                "export '{}' out of bounds",
                exp.name
            )));
        }
    }
    for elem in &p.elements {
        if (elem.table_index as usize) >= total_tables {
            return Err(WasmError::Compile(
                "element references missing table".into(),
            ));
        }
        if elem
            .func_indices
            .iter()
            .any(|&f| (f as usize) >= total_funcs)
        {
            return Err(WasmError::Compile(
                "element references invalid function".into(),
            ));
        }
    }
    for seg in &p.data {
        if (seg.mem_index as usize) >= total_mems {
            return Err(WasmError::Compile("data references missing memory".into()));
        }
    }
    Ok(DecodedModule {
        types: p.types,
        imports: p.imports,
        func_type_indices: p.func_type_indices,
        tables: p.tables,
        memories: p.memories,
        globals: p.globals,
        exports: p.exports,
        start: p.start,
        elements: p.elements,
        codes: p.codes,
        data: p.data,
    })
}

fn func_type_for<'a>(
    types: &'a [FuncType],
    imports: &[ImportDesc],
    local_types: &[u32],
    func_idx: u32,
) -> &'a FuncType {
    let mut current = 0u32;
    for imp in imports {
        if let ImportKind::Function(ty) = imp.kind {
            if current == func_idx {
                return &types[ty as usize];
            }
            current += 1;
        }
    }
    &types[local_types[(func_idx - current) as usize] as usize]
}
