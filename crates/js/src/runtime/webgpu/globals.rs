//! Boa JS bindings for WebGPU (`navigator.gpu`, `GPUBufferUsage`, `GPUMapMode`, compute pipeline).

use boa_engine::object::builtins::{JsArrayBuffer, JsPromise};
use boa_engine::property::Attribute;

use super::encoder::{device_create_command_encoder, handle_of, queue_submit};
use super::wgsl::parse_wgsl;
use crate::runtime::buffer_source::extract_buffer_source_bytes;
use crate::runtime::*;

fn range_err(msg: String) -> boa_engine::JsError {
    JsNativeError::range().with_message(msg).into()
}

fn syntax_err(msg: String) -> boa_engine::JsError {
    JsNativeError::syntax().with_message(msg).into()
}

fn resolved_promise(value: JsValue, context: &mut Context) -> JsResult<JsValue> {
    JsPromise::new(
        move |resolvers, context| {
            resolvers
                .resolve
                .call(&JsValue::undefined(), std::slice::from_ref(&value), context)?;
            Ok(JsValue::undefined())
        },
        context,
    )
    .map(JsValue::from)
}

fn gpu_request_adapter(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let perf = host_ref(context).is_ok_and(|h| h.performance_profile);
    if !perf {
        return resolved_promise(JsValue::null(), context);
    }
    let mut adapter = ObjectInitializer::new(context);
    adapter.property(
        js_string!("isFallbackAdapter"),
        JsValue::from(true),
        Attribute::all(),
    );
    adapter.function(
        native(adapter_request_device),
        js_string!("requestDevice"),
        0,
    );
    resolved_promise(JsValue::from(adapter.build()), context)
}

fn adapter_request_device(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let queue_obj = {
        let mut queue = ObjectInitializer::new(context);
        queue.function(native(queue_write_buffer), js_string!("writeBuffer"), 3);
        queue.function(native(queue_submit), js_string!("submit"), 1);
        queue.build()
    };

    let mut device = ObjectInitializer::new(context);
    device.property(
        js_string!("queue"),
        JsValue::from(queue_obj),
        Attribute::all(),
    );
    device.function(native(device_create_buffer), js_string!("createBuffer"), 1);
    device.function(
        native(device_create_shader_module),
        js_string!("createShaderModule"),
        1,
    );
    device.function(
        native(device_create_compute_pipeline),
        js_string!("createComputePipeline"),
        1,
    );
    device.function(
        native(device_create_bind_group),
        js_string!("createBindGroup"),
        1,
    );
    device.function(
        native(device_create_command_encoder),
        js_string!("createCommandEncoder"),
        0,
    );
    resolved_promise(JsValue::from(device.build()), context)
}

fn device_create_buffer(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let desc = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| JsNativeError::typ().with_message("createBuffer descriptor required"))?;
    let size = desc.get(js_string!("size"), context)?.to_u32(context)? as usize;
    let usage = desc.get(js_string!("usage"), context)?.to_u32(context)?;
    let mapped_at_creation = desc
        .get(js_string!("mappedAtCreation"), context)?
        .to_boolean();

    let id = {
        let mut host = host_cell(context)?;
        host.webgpu
            .create_buffer(size, usage, mapped_at_creation)
            .map_err(range_err)?
    };

    let mut buf = ObjectInitializer::new(context);
    buf.property(
        js_string!("__gpu_buf"),
        JsValue::from(id as f64),
        Attribute::empty(),
    );
    buf.property(
        js_string!("size"),
        JsValue::from(size as f64),
        Attribute::all(),
    );
    buf.property(
        js_string!("usage"),
        JsValue::from(usage as f64),
        Attribute::all(),
    );
    buf.function(native(buffer_map_async), js_string!("mapAsync"), 1);
    buf.function(
        native(buffer_get_mapped_range),
        js_string!("getMappedRange"),
        0,
    );
    buf.function(native(buffer_unmap), js_string!("unmap"), 0);
    buf.function(native(buffer_destroy), js_string!("destroy"), 0);
    Ok(JsValue::from(buf.build()))
}

fn queue_write_buffer(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let buf_id = handle_of(
        args.first().unwrap_or(&JsValue::undefined()),
        "__gpu_buf",
        context,
    )
    .ok_or_else(|| JsNativeError::typ().with_message("expected GPUBuffer"))?;
    let dst_offset = args
        .get(1)
        .map(|v| v.to_u32(context))
        .transpose()?
        .unwrap_or(0) as usize;
    let src_obj = args
        .get(2)
        .and_then(JsValue::as_object)
        .ok_or_else(|| JsNativeError::typ().with_message("expected BufferSource"))?;
    let bytes = extract_buffer_source_bytes(&src_obj, context)?
        .ok_or_else(|| JsNativeError::typ().with_message("invalid BufferSource"))?;
    let mut host = host_cell(context)?;
    host.webgpu
        .write_buffer(buf_id, dst_offset, &bytes)
        .map_err(range_err)?;
    Ok(JsValue::undefined())
}

fn buffer_map_async(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(buf_id) = handle_of(this, "__gpu_buf", context) else {
        return Err(JsNativeError::typ()
            .with_message("invalid GPUBuffer")
            .into());
    };
    if let Ok(mut host) = host_cell(context)
        && let Some(buf) = host.webgpu.buffers.get_mut(buf_id)
    {
        buf.mapped = true;
    }
    resolved_promise(JsValue::undefined(), context)
}

fn buffer_get_mapped_range(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let buf_id = handle_of(this, "__gpu_buf", context)
        .ok_or_else(|| JsNativeError::typ().with_message("invalid GPUBuffer"))?;
    let offset = args
        .first()
        .filter(|v| !v.is_undefined())
        .map(|v| v.to_u32(context))
        .transpose()?
        .unwrap_or(0) as usize;
    let size_opt = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|v| v.to_u32(context))
        .transpose()?
        .map(|s| s as usize);
    let slice = {
        let host = host_ref(context)?;
        let buf = host
            .webgpu
            .buffers
            .get(buf_id)
            .ok_or_else(|| JsNativeError::range().with_message("invalid buffer"))?;
        if !buf.mapped {
            return Err(JsNativeError::typ()
                .with_message("buffer is not mapped")
                .into());
        }
        let size = size_opt.unwrap_or_else(|| buf.bytes.len().saturating_sub(offset));
        buf.bytes
            .get(offset..offset.saturating_add(size))
            .ok_or_else(|| JsNativeError::range().with_message("mapped range out of bounds"))?
            .to_vec()
    };
    let block = AlignedVec::from_iter(0, slice);
    let ab = JsArrayBuffer::from_byte_block(block, context)?;
    Ok(JsValue::from(ab))
}

fn buffer_unmap(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    if let Some(buf_id) = handle_of(this, "__gpu_buf", context)
        && let Ok(mut host) = host_cell(context)
        && let Some(buf) = host.webgpu.buffers.get_mut(buf_id)
    {
        buf.mapped = false;
    }
    Ok(JsValue::undefined())
}

fn buffer_destroy(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    if let Some(buf_id) = handle_of(this, "__gpu_buf", context)
        && let Ok(mut host) = host_cell(context)
        && let Some(buf) = host.webgpu.buffers.get_mut(buf_id)
    {
        buf.destroyed = true;
        buf.bytes.clear();
    }
    Ok(JsValue::undefined())
}

fn device_create_shader_module(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let desc = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| JsNativeError::typ().with_message("shader descriptor required"))?;
    let code = desc
        .get(js_string!("code"), context)?
        .to_string(context)?
        .to_std_string_escaped();
    let program = parse_wgsl(&code).map_err(syntax_err)?;
    let shader_id = {
        let mut host = host_cell(context)?;
        let id = host.webgpu.shaders.len();
        host.webgpu
            .shaders
            .push(super::state::CompiledShader { program });
        id
    };
    let mut obj = ObjectInitializer::new(context);
    obj.property(
        js_string!("__gpu_shader"),
        JsValue::from(shader_id as f64),
        Attribute::empty(),
    );
    Ok(JsValue::from(obj.build()))
}

fn device_create_compute_pipeline(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let desc = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| JsNativeError::typ().with_message("pipeline descriptor required"))?;
    let compute = desc
        .get(js_string!("compute"), context)?
        .as_object()
        .ok_or_else(|| JsNativeError::typ().with_message("pipeline.compute required"))?;
    let shader_val = compute.get(js_string!("module"), context)?;
    let shader_id = handle_of(&shader_val, "__gpu_shader", context)
        .ok_or_else(|| JsNativeError::typ().with_message("invalid GPUShaderModule"))?;
    let ep_val = compute.get(js_string!("entryPoint"), context)?;
    let entry_point = if ep_val.is_undefined() || ep_val.is_null() {
        String::new()
    } else {
        ep_val.to_string(context)?.to_std_string_escaped()
    };

    let pid = {
        let mut host = host_cell(context)?;
        let id = host.webgpu.pipelines.len();
        host.webgpu
            .pipelines
            .push(super::state::ComputePipelineData {
                shader_id,
                entry_point,
            });
        id
    };
    let mut obj = ObjectInitializer::new(context);
    obj.property(
        js_string!("__gpu_pipe"),
        JsValue::from(pid as f64),
        Attribute::empty(),
    );
    obj.function(
        native(|_t, a, context| {
            let idx = a
                .first()
                .map(|v| v.to_u32(context))
                .transpose()?
                .unwrap_or(0);
            let mut l = ObjectInitializer::new(context);
            l.property(js_string!("group"), JsValue::from(idx), Attribute::all());
            Ok(JsValue::from(l.build()))
        }),
        js_string!("getBindGroupLayout"),
        1,
    );
    Ok(JsValue::from(obj.build()))
}

fn device_create_bind_group(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let desc = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| JsNativeError::typ().with_message("bindGroup descriptor required"))?;
    let entries_val = desc.get(js_string!("entries"), context)?;
    let entries_obj = entries_val
        .as_object()
        .ok_or_else(|| JsNativeError::typ().with_message("bindGroup.entries required"))?;
    let len = entries_obj
        .get(js_string!("length"), context)?
        .to_u32(context)?;
    let mut bindings = Vec::new();
    for i in 0..len {
        let entry = entries_obj
            .get(i, context)?
            .as_object()
            .ok_or_else(|| JsNativeError::typ().with_message("invalid bindGroup entry"))?;
        let binding = entry.get(js_string!("binding"), context)?.to_u32(context)?;
        let res = entry
            .get(js_string!("resource"), context)?
            .as_object()
            .ok_or_else(|| JsNativeError::typ().with_message("invalid resource"))?;
        let buf_val = res.get(js_string!("buffer"), context)?;
        let buf_id = handle_of(&buf_val, "__gpu_buf", context)
            .ok_or_else(|| JsNativeError::typ().with_message("resource.buffer invalid"))?;
        bindings.push((binding, buf_id));
    }
    let bg_id = {
        let mut host = host_cell(context)?;
        let id = host.webgpu.bind_groups.len();
        host.webgpu
            .bind_groups
            .push(super::state::BindGroupData { bindings });
        id
    };
    let mut obj = ObjectInitializer::new(context);
    obj.property(
        js_string!("__gpu_bg"),
        JsValue::from(bg_id as f64),
        Attribute::empty(),
    );
    Ok(JsValue::from(obj.build()))
}

/// Builds `navigator.gpu` (W3C WebGPU §3.6).
pub(crate) fn build_navigator_gpu(context: &mut Context) -> JsObject {
    let mut init = ObjectInitializer::new(context);
    init.function(native(gpu_request_adapter), js_string!("requestAdapter"), 1);
    init.function(
        native(|_, _, _| Ok(JsValue::from(js_string!("rgba8unorm")))),
        js_string!("getPreferredCanvasFormat"),
        0,
    );
    init.build()
}

/// Installs global `GPUBufferUsage` and `GPUMapMode` bitmask objects.
pub(crate) fn install_webgpu_constants(context: &mut Context) -> Result<(), JsError> {
    let usage_obj = {
        let mut usage = ObjectInitializer::new(context);
        for (k, v) in [
            ("MAP_READ", 1u32),
            ("MAP_WRITE", 2),
            ("COPY_SRC", 4),
            ("COPY_DST", 8),
            ("INDEX", 16),
            ("VERTEX", 32),
            ("UNIFORM", 64),
            ("STORAGE", 128),
            ("INDIRECT", 256),
            ("QUERY_RESOLVE", 512),
        ] {
            usage.property(js_string!(k), JsValue::from(v), Attribute::all());
        }
        usage.build()
    };

    let map_obj = {
        let mut map_mode = ObjectInitializer::new(context);
        map_mode.property(js_string!("READ"), JsValue::from(1u32), Attribute::all());
        map_mode.property(js_string!("WRITE"), JsValue::from(2u32), Attribute::all());
        map_mode.build()
    };

    for (name, val) in [
        ("GPUBufferUsage", JsValue::from(usage_obj)),
        ("GPUMapMode", JsValue::from(map_obj)),
    ] {
        context
            .global_object()
            .set(js_string!(name), val, false, context)
            .map_err(|e| JsError::Internal(e.to_string()))?;
    }
    Ok(())
}
