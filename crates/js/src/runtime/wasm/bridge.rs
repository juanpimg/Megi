//! Boa `WebAssembly.*` bindings decoupled via a `Copy` capability slot (`WasmOps`).
//!
//! Follows the `CanvasOps`/`SwOps` pattern: never imports `Host`, `host_cell`, or `WasmRegistry`.
//! Spec: W3C WebAssembly JavaScript Interface §3–§4.

use boa_engine::object::FunctionObjectBuilder;
use boa_engine::object::ObjectInitializer;
use boa_engine::object::builtins::{AlignedVec, JsArray, JsArrayBuffer};
use boa_engine::property::Attribute;
use boa_engine::{
    Context, JsBigInt, JsNativeError, JsObject, JsResult, JsValue, NativeFunction, Source,
    js_string,
};

use super::exec::run_call_state;
use super::model::{ResolvedImports, WasmCallState};
use super::ops::{
    ExportDesc, ExportSummary, ImportDesc, ImportKind, Limits, ValType, WasmError, WasmValue,
};
use crate::runtime::buffer_source::extract_buffer_source_bytes;

const WASM_PRELUDE: &str = include_str!("wasm_prelude.js");

type InstantiateFn =
    fn(&mut Context, u32, &ResolvedImports) -> Result<(u32, Option<u32>), WasmError>;
type FuncTargetFn = fn(&mut Context, u32, &str) -> Result<(u32, Vec<ValType>), WasmError>;

/// Narrow `Copy` capability table stored in `HostDefined` (installed by `globals::install`).
#[derive(Clone, Copy)]
pub(crate) struct WasmOps {
    pub(crate) validate: fn(&mut Context, &[u8]) -> bool,
    pub(crate) compile: fn(&mut Context, &[u8]) -> Result<u32, WasmError>,
    pub(crate) module_exports: fn(&mut Context, u32) -> Result<Vec<ExportDesc>, WasmError>,
    pub(crate) module_imports: fn(&mut Context, u32) -> Result<Vec<ImportDesc>, WasmError>,
    pub(crate) create_memory: fn(&mut Context, Limits) -> Result<u32, WasmError>,
    pub(crate) memory_bytes: fn(&mut Context, u32) -> Result<Vec<u8>, WasmError>,
    pub(crate) replace_memory: fn(&mut Context, u32, &[u8]) -> Result<(), WasmError>,
    pub(crate) grow_memory: fn(&mut Context, u32, u32) -> Result<i32, WasmError>,
    pub(crate) instantiate: InstantiateFn,
    pub(crate) exports_summary: fn(&mut Context, u32) -> Result<Vec<ExportSummary>, WasmError>,
    pub(crate) export_func_target: FuncTargetFn,
    pub(crate) take_call_state: fn(&mut Context, u32) -> Result<WasmCallState, WasmError>,
    pub(crate) restore_call_state: fn(&mut Context, WasmCallState),
}

impl WasmOps {
    pub(crate) fn install(context: &mut Context, ops: Self) {
        let _ = context.insert_data(ops);
    }

    pub(crate) fn from_context(context: &Context) -> Option<Self> {
        context.get_data::<Self>().copied()
    }
}

fn require_ops(context: &Context) -> JsResult<WasmOps> {
    WasmOps::from_context(context).ok_or_else(|| {
        JsNativeError::error()
            .with_message("WebAssembly ops unavailable")
            .into()
    })
}

fn wasm_err(err: WasmError) -> boa_engine::JsError {
    JsNativeError::typ().with_message(err.to_string()).into()
}

fn require_bytes(val: Option<&JsValue>, context: &mut Context) -> JsResult<Vec<u8>> {
    let Some(obj) = val.and_then(JsValue::as_object) else {
        return Err(JsNativeError::typ()
            .with_message("expected BufferSource")
            .into());
    };
    extract_buffer_source_bytes(&obj, context)?.ok_or_else(|| {
        JsNativeError::typ()
            .with_message("expected BufferSource")
            .into()
    })
}

fn arg_u32(args: &[JsValue], index: usize, context: &mut Context) -> JsResult<u32> {
    let val = args
        .get(index)
        .cloned()
        .unwrap_or_default()
        .to_i32(context)?;
    if val < 0 {
        return Err(wasm_err(WasmError::Runtime(
            "negative integer argument".into(),
        )));
    }
    Ok(val as u32)
}

fn js_to_wasm(val: &JsValue, ty: ValType, context: &mut Context) -> JsResult<WasmValue> {
    match ty {
        ValType::I32 => val.to_i32(context).map(WasmValue::I32),
        ValType::I64 => {
            if let Some(bi) = val.as_bigint() {
                let parsed = bi
                    .to_string_radix(10)
                    .parse::<i64>()
                    .map_err(|_| JsNativeError::typ().with_message("BigInt out of i64 range"))?;
                Ok(WasmValue::I64(parsed))
            } else {
                Ok(WasmValue::I64(val.to_number(context)? as i64))
            }
        }
        ValType::F32 => val.to_number(context).map(|n| WasmValue::F32(n as f32)),
        ValType::F64 => val.to_number(context).map(WasmValue::F64),
    }
}

fn wasm_to_js(val: WasmValue) -> JsValue {
    match val {
        WasmValue::I32(v) => JsValue::from(v),
        WasmValue::I64(v) => JsValue::from(JsBigInt::new(v)),
        WasmValue::F32(v) => JsValue::from(f64::from(v)),
        WasmValue::F64(v) => JsValue::from(v),
    }
}

/// Registers `__megi_wasm_*` natives and evaluates `wasm_prelude.js` (`globalThis.WebAssembly`).
pub(crate) fn install_js(context: &mut Context) -> Result<(), String> {
    type NativeFn = fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>;
    let fns: [(&str, NativeFn, usize); 10] = [
        ("__megi_wasm_validate", wasm_validate, 1),
        ("__megi_wasm_compile", wasm_compile, 1),
        ("__megi_wasm_module_exports", wasm_module_exports, 1),
        ("__megi_wasm_module_imports", wasm_module_imports, 1),
        ("__megi_wasm_instantiate", wasm_instantiate, 2),
        ("__megi_wasm_call", wasm_call, 4),
        ("__megi_wasm_memory_new", wasm_memory_new, 2),
        ("__megi_wasm_memory_read", wasm_memory_read, 2),
        ("__megi_wasm_memory_write", wasm_memory_write, 2),
        ("__megi_wasm_memory_grow", wasm_memory_grow, 2),
    ];
    for (name, func, length) in fns {
        let built = FunctionObjectBuilder::new(context.realm(), NativeFunction::from_fn_ptr(func))
            .name(js_string!(name))
            .length(length)
            .build();
        context
            .global_object()
            .set(js_string!(name), JsValue::from(built), false, context)
            .map_err(|e| e.to_string())?;
    }
    context
        .eval(Source::from_bytes(WASM_PRELUDE))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn wasm_validate(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let ops = require_ops(context)?;
    let Ok(bytes) = require_bytes(args.first(), context) else {
        return Ok(JsValue::from(false));
    };
    Ok(JsValue::from((ops.validate)(context, &bytes)))
}

fn wasm_compile(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let ops = require_ops(context)?;
    let bytes = require_bytes(args.first(), context)?;
    let id = (ops.compile)(context, &bytes).map_err(wasm_err)?;
    Ok(JsValue::from(id))
}

fn wasm_module_exports(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let ops = require_ops(context)?;
    let mod_id = arg_u32(args, 0, context)?;
    let list = (ops.module_exports)(context, mod_id).map_err(wasm_err)?;
    let items: Vec<JsValue> = list
        .into_iter()
        .map(|exp| {
            let mut obj = ObjectInitializer::new(context);
            obj.property(
                js_string!("name"),
                JsValue::from(js_string!(exp.name)),
                Attribute::all(),
            )
            .property(
                js_string!("kind"),
                JsValue::from(js_string!(exp.kind.as_str())),
                Attribute::all(),
            );
            JsValue::from(obj.build())
        })
        .collect();
    Ok(JsValue::from(JsArray::from_iter(items, context)))
}

fn wasm_module_imports(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let ops = require_ops(context)?;
    let mod_id = arg_u32(args, 0, context)?;
    let list = (ops.module_imports)(context, mod_id).map_err(wasm_err)?;
    let items: Vec<JsValue> = list
        .into_iter()
        .map(|imp| {
            let mut obj = ObjectInitializer::new(context);
            obj.property(
                js_string!("module"),
                JsValue::from(js_string!(imp.module)),
                Attribute::all(),
            )
            .property(
                js_string!("name"),
                JsValue::from(js_string!(imp.name)),
                Attribute::all(),
            )
            .property(
                js_string!("kind"),
                JsValue::from(js_string!(imp.kind.extern_kind().as_str())),
                Attribute::all(),
            );
            JsValue::from(obj.build())
        })
        .collect();
    Ok(JsValue::from(JsArray::from_iter(items, context)))
}

fn resolve_imports(
    ops: WasmOps,
    context: &mut Context,
    mod_id: u32,
    import_val: Option<&JsValue>,
) -> JsResult<ResolvedImports> {
    let declared = (ops.module_imports)(context, mod_id).map_err(wasm_err)?;
    let mut resolved = ResolvedImports::default();
    if declared.is_empty() {
        return Ok(resolved);
    }
    let root = import_val
        .and_then(JsValue::as_object)
        .ok_or_else(|| wasm_err(WasmError::Link("importObject must be an object".into())))?;
    for imp in declared {
        let ns_val = root.get(js_string!(imp.module.as_str()), context)?;
        let ns = ns_val.as_object().ok_or_else(|| {
            wasm_err(WasmError::Link(format!(
                "missing import namespace '{}'",
                imp.module
            )))
        })?;
        let item = ns.get(js_string!(imp.name.as_str()), context)?;
        match imp.kind {
            ImportKind::Function(_) => {
                if !item.as_object().is_some_and(|o| o.is_callable()) {
                    return Err(wasm_err(WasmError::Link(format!(
                        "missing callable import '{}.{}'",
                        imp.module, imp.name
                    ))));
                }
                resolved.functions_present.push((imp.module, imp.name));
            }
            ImportKind::Memory(_) => {
                let obj = item
                    .as_object()
                    .ok_or_else(|| wasm_err(WasmError::Link("expected Memory import".into())))?;
                let mem_id = obj.get(js_string!("_id"), context)?.to_i32(context)?;
                if mem_id < 0 {
                    return Err(wasm_err(WasmError::Link("invalid Memory import".into())));
                }
                resolved
                    .memories
                    .push((imp.module, imp.name, mem_id as u32));
            }
            ImportKind::Global(gty) => {
                let val = js_to_wasm(&item, gty.val_type, context)?;
                resolved.globals.push((imp.module, imp.name, val, false));
            }
            ImportKind::Table(_) => {}
        }
    }
    Ok(resolved)
}

fn execute_detached(
    ops: WasmOps,
    context: &mut Context,
    inst_id: u32,
    func_idx: u32,
    args: &[WasmValue],
    import_obj: Option<JsObject>,
) -> JsResult<Vec<WasmValue>> {
    let mut state = (ops.take_call_state)(context, inst_id).map_err(wasm_err)?;
    let res = {
        let mut callback = |mod_name: &str,
                            field_name: &str,
                            cb_args: &[WasmValue],
                            cb_results: &[ValType]|
         -> Result<Vec<WasmValue>, WasmError> {
            let root = import_obj
                .as_ref()
                .ok_or_else(|| WasmError::Link("missing importObject".into()))?;
            let ns = root
                .get(js_string!(mod_name), context)
                .map_err(|e| WasmError::Runtime(e.to_string()))?;
            let ns_obj = ns
                .as_object()
                .ok_or_else(|| WasmError::Link(format!("missing import namespace '{mod_name}'")))?;
            let fn_val = ns_obj
                .get(js_string!(field_name), context)
                .map_err(|e| WasmError::Runtime(e.to_string()))?;
            let fn_obj = fn_val
                .as_object()
                .filter(|o| o.is_callable())
                .ok_or_else(|| {
                    WasmError::Link(format!("missing callable '{mod_name}.{field_name}'"))
                })?;
            let js_args: Vec<JsValue> = cb_args.iter().copied().map(wasm_to_js).collect();
            let ret = fn_obj
                .call(&JsValue::undefined(), &js_args, context)
                .map_err(|e| WasmError::Runtime(e.to_string()))?;
            match cb_results.first() {
                Some(&ty) => Ok(vec![
                    js_to_wasm(&ret, ty, context).map_err(|e| WasmError::Runtime(e.to_string()))?,
                ]),
                None => Ok(Vec::new()),
            }
        };
        run_call_state(&mut state, func_idx, args, &mut callback)
    };
    (ops.restore_call_state)(context, state);
    res.map_err(wasm_err)
}

fn wasm_instantiate(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let ops = require_ops(context)?;
    let mod_id = arg_u32(args, 0, context)?;
    let import_val = args.get(1);
    let resolved = resolve_imports(ops, context, mod_id, import_val)?;
    let (inst_id, start_fn) = (ops.instantiate)(context, mod_id, &resolved).map_err(wasm_err)?;
    if let Some(start_idx) = start_fn {
        let import_obj = import_val.and_then(JsValue::as_object);
        execute_detached(ops, context, inst_id, start_idx, &[], import_obj)?;
    }
    let summary = (ops.exports_summary)(context, inst_id).map_err(wasm_err)?;
    let export_vals: Vec<JsValue> = summary
        .into_iter()
        .map(|(name, kind, mem_id, global_val)| {
            let mut entry = ObjectInitializer::new(context);
            entry
                .property(
                    js_string!("name"),
                    JsValue::from(js_string!(name)),
                    Attribute::all(),
                )
                .property(
                    js_string!("kind"),
                    JsValue::from(js_string!(kind.as_str())),
                    Attribute::all(),
                );
            if let Some(mid) = mem_id {
                entry.property(js_string!("memoryId"), JsValue::from(mid), Attribute::all());
            }
            if let Some(gv) = global_val {
                entry.property(js_string!("globalValue"), wasm_to_js(gv), Attribute::all());
            }
            JsValue::from(entry.build())
        })
        .collect();
    let exports_arr = JsValue::from(JsArray::from_iter(export_vals, context));
    let mut out = ObjectInitializer::new(context);
    out.property(js_string!("id"), JsValue::from(inst_id), Attribute::all())
        .property(js_string!("exports"), exports_arr, Attribute::all());
    Ok(JsValue::from(out.build()))
}

fn wasm_call(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let ops = require_ops(context)?;
    let inst_id = arg_u32(args, 0, context)?;
    let export_name = args
        .get(1)
        .ok_or_else(|| JsNativeError::typ().with_message("missing export name"))?
        .to_string(context)?
        .to_std_string_escaped();
    let (func_idx, param_types) =
        (ops.export_func_target)(context, inst_id, &export_name).map_err(wasm_err)?;
    let mut wasm_args = Vec::with_capacity(param_types.len());
    let arg_arr = args.get(2).and_then(JsValue::as_object);
    for (idx, ty) in param_types.iter().enumerate() {
        let js_val = match arg_arr {
            Some(ref arr) => arr.get(idx as u32, context)?,
            None => JsValue::undefined(),
        };
        wasm_args.push(js_to_wasm(&js_val, *ty, context)?);
    }
    let import_obj = args.get(3).and_then(JsValue::as_object);
    let results = execute_detached(ops, context, inst_id, func_idx, &wasm_args, import_obj)?;
    Ok(results
        .first()
        .copied()
        .map_or(JsValue::undefined(), wasm_to_js))
}

fn wasm_memory_new(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let ops = require_ops(context)?;
    let initial = arg_u32(args, 0, context)?;
    let maximum = match args.get(1) {
        Some(v) if !v.is_null_or_undefined() => Some(arg_u32(args, 1, context)?),
        _ => None,
    };
    let id = (ops.create_memory)(context, Limits { initial, maximum }).map_err(wasm_err)?;
    Ok(JsValue::from(id))
}

fn wasm_memory_read(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let ops = require_ops(context)?;
    let mem_id = arg_u32(args, 0, context)?;
    let bytes = (ops.memory_bytes)(context, mem_id).map_err(wasm_err)?;
    if let Some(obj) = args.get(1).and_then(JsValue::as_object)
        && let Ok(ab) = JsArrayBuffer::from_object(obj.clone())
        && ab.byte_length() == bytes.len()
        && let Some(mut dst) = ab.data_mut()
    {
        dst.copy_from_slice(&bytes);
        return Ok(JsValue::undefined());
    }
    let block = AlignedVec::from_iter(0, bytes);
    Ok(JsValue::from(JsArrayBuffer::from_byte_block(
        block, context,
    )?))
}

fn wasm_memory_write(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let ops = require_ops(context)?;
    let mem_id = arg_u32(args, 0, context)?;
    let bytes = require_bytes(args.get(1), context)?;
    (ops.replace_memory)(context, mem_id, &bytes).map_err(wasm_err)?;
    Ok(JsValue::undefined())
}

fn wasm_memory_grow(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let ops = require_ops(context)?;
    let mem_id = arg_u32(args, 0, context)?;
    let delta = arg_u32(args, 1, context)?;
    let prev = (ops.grow_memory)(context, mem_id, delta).map_err(wasm_err)?;
    Ok(JsValue::from(prev))
}
