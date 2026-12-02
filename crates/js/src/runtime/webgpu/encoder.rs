//! WebGPU `GPUCommandEncoder`, `GPUComputePassEncoder`, and `queue.submit` bindings (M10#1).

use boa_engine::property::Attribute;

use super::state::RecordedCommand;
use crate::runtime::*;

pub(crate) fn eval_err(msg: String) -> boa_engine::JsError {
    JsNativeError::eval().with_message(msg).into()
}

pub(crate) fn handle_of(val: &JsValue, prop: &str, context: &mut Context) -> Option<usize> {
    val.as_object()
        .and_then(|o| o.get(js_string!(prop), context).ok())
        .and_then(|v| v.as_number())
        .filter(|n| *n >= 0.0)
        .map(|n| n as usize)
}

pub(crate) fn device_create_command_encoder(
    _this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let ops = JsArray::from_iter([], context);
    let mut enc = ObjectInitializer::new(context);
    enc.property(js_string!("__ops"), JsValue::from(ops), Attribute::empty());
    enc.function(
        native(encoder_begin_compute_pass),
        js_string!("beginComputePass"),
        0,
    );
    enc.function(
        native(encoder_copy_buffer),
        js_string!("copyBufferToBuffer"),
        5,
    );
    enc.function(native(encoder_finish), js_string!("finish"), 0);
    Ok(JsValue::from(enc.build()))
}

fn encoder_begin_compute_pass(
    this: &JsValue,
    _args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let enc = this
        .as_object()
        .ok_or_else(|| JsNativeError::typ().with_message("invalid command encoder"))?;
    let ops = enc.get(js_string!("__ops"), context)?;
    let bgs = JsArray::from_iter([], context);
    let mut pass = ObjectInitializer::new(context);
    pass.property(js_string!("__ops"), ops, Attribute::empty());
    pass.property(js_string!("__bgs"), JsValue::from(bgs), Attribute::empty());
    pass.function(native(pass_set_pipeline), js_string!("setPipeline"), 1);
    pass.function(native(pass_set_bind_group), js_string!("setBindGroup"), 2);
    pass.function(native(pass_dispatch), js_string!("dispatchWorkgroups"), 3);
    pass.function(
        native(|_, _, _| Ok(JsValue::undefined())),
        js_string!("end"),
        0,
    );
    Ok(JsValue::from(pass.build()))
}

fn pass_set_pipeline(this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    if let Some(pass) = this.as_object()
        && let Some(pid) = handle_of(
            args.first().unwrap_or(&JsValue::undefined()),
            "__gpu_pipe",
            context,
        )
    {
        pass.set(
            js_string!("__pipe"),
            JsValue::from(pid as f64),
            false,
            context,
        )?;
    }
    Ok(JsValue::undefined())
}

fn pass_set_bind_group(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(pass) = this.as_object() else {
        return Ok(JsValue::undefined());
    };
    let group = args
        .first()
        .map(|v| v.to_u32(context))
        .transpose()?
        .unwrap_or(0);
    if let Some(bg_id) = handle_of(
        args.get(1).unwrap_or(&JsValue::undefined()),
        "__gpu_bg",
        context,
    ) && let Some(bgs) = pass.get(js_string!("__bgs"), context)?.as_object()
    {
        let pair = JsArray::from_iter([JsValue::from(group), JsValue::from(bg_id as f64)], context);
        let len = bgs.get(js_string!("length"), context)?.to_u32(context)?;
        bgs.set(len, JsValue::from(pair), false, context)?;
    }
    Ok(JsValue::undefined())
}

fn pass_dispatch(this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(pass) = this.as_object() else {
        return Ok(JsValue::undefined());
    };
    let x = args
        .first()
        .map(|v| v.to_u32(context))
        .transpose()?
        .unwrap_or(1);
    let y = args
        .get(1)
        .filter(|v| !v.is_undefined())
        .map(|v| v.to_u32(context))
        .transpose()?
        .unwrap_or(1);
    let z = args
        .get(2)
        .filter(|v| !v.is_undefined())
        .map(|v| v.to_u32(context))
        .transpose()?
        .unwrap_or(1);
    let pipe = pass.get(js_string!("__pipe"), context)?;
    let bgs = pass.get(js_string!("__bgs"), context)?;
    let ops = pass.get(js_string!("__ops"), context)?;
    if let Some(ops_obj) = ops.as_object() {
        let built = {
            let mut cmd = ObjectInitializer::new(context);
            cmd.property(js_string!("kind"), js_string!("dispatch"), Attribute::all());
            cmd.property(js_string!("pipe"), pipe, Attribute::all());
            cmd.property(js_string!("bgs"), bgs, Attribute::all());
            cmd.property(js_string!("x"), JsValue::from(x), Attribute::all());
            cmd.property(js_string!("y"), JsValue::from(y), Attribute::all());
            cmd.property(js_string!("z"), JsValue::from(z), Attribute::all());
            cmd.build()
        };
        let len = ops_obj
            .get(js_string!("length"), context)?
            .to_u32(context)?;
        ops_obj.set(len, JsValue::from(built), false, context)?;
    }
    Ok(JsValue::undefined())
}

fn encoder_copy_buffer(
    this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let Some(enc) = this.as_object() else {
        return Ok(JsValue::undefined());
    };
    let src_id = handle_of(
        args.first().unwrap_or(&JsValue::undefined()),
        "__gpu_buf",
        context,
    )
    .ok_or_else(|| JsNativeError::typ().with_message("invalid source buffer"))?;
    let src_off = args
        .get(1)
        .map(|v| v.to_u32(context))
        .transpose()?
        .unwrap_or(0);
    let dst_id = handle_of(
        args.get(2).unwrap_or(&JsValue::undefined()),
        "__gpu_buf",
        context,
    )
    .ok_or_else(|| JsNativeError::typ().with_message("invalid dest buffer"))?;
    let dst_off = args
        .get(3)
        .map(|v| v.to_u32(context))
        .transpose()?
        .unwrap_or(0);
    let size = args
        .get(4)
        .map(|v| v.to_u32(context))
        .transpose()?
        .unwrap_or(0);
    if let Some(ops_obj) = enc.get(js_string!("__ops"), context)?.as_object() {
        let built = {
            let mut cmd = ObjectInitializer::new(context);
            cmd.property(js_string!("kind"), js_string!("copy"), Attribute::all());
            cmd.property(
                js_string!("src"),
                JsValue::from(src_id as f64),
                Attribute::all(),
            );
            cmd.property(
                js_string!("srcOff"),
                JsValue::from(src_off),
                Attribute::all(),
            );
            cmd.property(
                js_string!("dst"),
                JsValue::from(dst_id as f64),
                Attribute::all(),
            );
            cmd.property(
                js_string!("dstOff"),
                JsValue::from(dst_off),
                Attribute::all(),
            );
            cmd.property(js_string!("size"), JsValue::from(size), Attribute::all());
            cmd.build()
        };
        let len = ops_obj
            .get(js_string!("length"), context)?
            .to_u32(context)?;
        ops_obj.set(len, JsValue::from(built), false, context)?;
    }
    Ok(JsValue::undefined())
}

fn encoder_finish(this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let enc = this
        .as_object()
        .ok_or_else(|| JsNativeError::typ().with_message("invalid command encoder"))?;
    let ops = enc
        .get(js_string!("__ops"), context)?
        .as_object()
        .ok_or_else(|| JsNativeError::typ().with_message("missing __ops"))?;
    let len = ops.get(js_string!("length"), context)?.to_u32(context)?;
    let mut recorded = Vec::new();
    for i in 0..len {
        let cmd = ops
            .get(i, context)?
            .as_object()
            .ok_or_else(|| JsNativeError::typ().with_message("invalid command"))?;
        let kind = cmd
            .get(js_string!("kind"), context)?
            .to_string(context)?
            .to_std_string_escaped();
        if kind == "copy" {
            recorded.push(RecordedCommand::CopyBuffer {
                src_id: cmd.get(js_string!("src"), context)?.to_u32(context)? as usize,
                src_offset: cmd.get(js_string!("srcOff"), context)?.to_u32(context)? as usize,
                dst_id: cmd.get(js_string!("dst"), context)?.to_u32(context)? as usize,
                dst_offset: cmd.get(js_string!("dstOff"), context)?.to_u32(context)? as usize,
                size: cmd.get(js_string!("size"), context)?.to_u32(context)? as usize,
            });
        } else if kind == "dispatch" {
            let pipeline_id = cmd.get(js_string!("pipe"), context)?.to_u32(context)? as usize;
            let bgs_obj = cmd.get(js_string!("bgs"), context)?.as_object();
            let mut bind_groups = Vec::new();
            if let Some(arr) = bgs_obj {
                let b_len = arr.get(js_string!("length"), context)?.to_u32(context)?;
                for j in 0..b_len {
                    if let Some(pair) = arr.get(j, context)?.as_object() {
                        let g = pair.get(0, context)?.to_u32(context)?;
                        let bg = pair.get(1, context)?.to_u32(context)? as usize;
                        bind_groups.push((g, bg));
                    }
                }
            }
            recorded.push(RecordedCommand::Dispatch {
                pipeline_id,
                bind_groups,
                x: cmd.get(js_string!("x"), context)?.to_u32(context)?,
                y: cmd.get(js_string!("y"), context)?.to_u32(context)?,
                z: cmd.get(js_string!("z"), context)?.to_u32(context)?,
            });
        }
    }
    let cid = {
        let mut host = host_cell(context)?;
        let id = host.webgpu.command_buffers.len();
        host.webgpu.command_buffers.push(recorded);
        id
    };
    let mut cb = ObjectInitializer::new(context);
    cb.property(
        js_string!("__gpu_cb"),
        JsValue::from(cid as f64),
        Attribute::empty(),
    );
    Ok(JsValue::from(cb.build()))
}

pub(crate) fn queue_submit(
    _this: &JsValue,
    args: &[JsValue],
    context: &mut Context,
) -> JsResult<JsValue> {
    let arr = args
        .first()
        .and_then(JsValue::as_object)
        .ok_or_else(|| JsNativeError::typ().with_message("submit expects array"))?;
    let len = arr.get(js_string!("length"), context)?.to_u32(context)?;
    let mut ids = Vec::with_capacity(len as usize);
    for i in 0..len {
        let val = arr.get(i, context)?;
        if let Some(id) = handle_of(&val, "__gpu_cb", context) {
            ids.push(id);
        }
    }
    let mut host = host_cell(context)?;
    host.webgpu.submit(&ids).map_err(eval_err)?;
    Ok(JsValue::undefined())
}
