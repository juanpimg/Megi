//! WebGPU bindings for the native VM (`navigator.gpu`, compute pipeline):
//! a deterministic CPU executor over the ported WGSL subset, gated on the
//! performance profile exactly like the former Boa binding.

use std::sync::{Arc, Mutex, PoisonError};

use super::Vm;
use super::dom_host_state::{NativeHostState, prop_by_name};
use super::dom_interfaces::throw_named;
use super::heap::Heap;
use super::value::Value;
use super::webgpu_store::{RecordedCommand, make_device, set_method, set_num};

fn handle_of(value: Value, prop: &str, heap: &Heap) -> Option<usize> {
    let Value::Obj(object) = value else {
        return None;
    };
    let number = prop_by_name(object, prop, heap)?.to_f64(heap);
    if number >= 0.0 && number.is_finite() {
        Some(number as usize)
    } else {
        None
    }
}

fn fulfilled(value: Value, vm: &mut Vm) -> Value {
    super::exec_promise::fulfilled(value, vm)
}

fn buffer_bytes_of(value: Value, heap: &Heap) -> Option<Vec<u8>> {
    let Value::Obj(id) = value else {
        return None;
    };
    if let Some(bytes) = heap.object(id).and_then(|o| o.bytes.clone()) {
        return Some(bytes);
    }
    heap.array_elements(id)
        .map(|els| els.iter().map(|v| v.to_f64(heap) as u8).collect())
}

/// Handles native ids `700..=721` (WebGPU device/encoder/buffer surface).
pub(super) fn handle_webgpu_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    vm: &mut Vm,
) -> Value {
    let arg_obj = |i: usize| match args.get(i).copied() {
        Some(Value::Obj(o)) => Some(o),
        _ => None,
    };
    let arg_u32 = |i: usize, heap: &Heap| args.get(i).map_or(0, |v| v.to_i32(heap).max(0) as u32);
    match id {
        710 => {
            // navigator.gpu.requestAdapter(): null outside the performance
            // profile, a fallback adapter inside it (WebGPU §3.6).
            let perf = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .performance_profile;
            if !perf {
                return fulfilled(Value::Null, vm);
            }
            let adapter = vm.heap.alloc_object(None);
            let flag_key = vm.heap.intern("isFallbackAdapter");
            vm.heap.set_prop(adapter, flag_key, Value::Bool(true));
            set_method(&mut vm.heap, adapter, "requestDevice", 712);
            fulfilled(Value::Obj(adapter), vm)
        }
        711 => Value::Str(vm.heap.intern("rgba8unorm")),
        712 => fulfilled(make_device(vm), vm),
        713 => {
            let Some(desc) = arg_obj(0) else {
                throw_named(vm, "TypeError", "createBuffer descriptor required");
                return Value::Undefined;
            };
            let size = prop_by_name(desc, "size", &vm.heap).map_or(0, |v| v.to_i32(&vm.heap).max(0))
                as usize;
            let usage = prop_by_name(desc, "usage", &vm.heap)
                .map_or(0, |v| v.to_i32(&vm.heap).max(0)) as u32;
            let mapped = prop_by_name(desc, "mappedAtCreation", &vm.heap)
                .is_some_and(|v| v.to_bool(&vm.heap));
            let created = {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.webgpu.create_buffer(size, usage, mapped)
            };
            match created {
                Ok(buf_id) => {
                    let buf = vm.heap.alloc_object(None);
                    set_num(&mut vm.heap, buf, "__gpu_buf", buf_id);
                    let sk = vm.heap.intern("size");
                    vm.heap.set_prop(buf, sk, Value::Int(size as i32));
                    let uk = vm.heap.intern("usage");
                    vm.heap.set_prop(buf, uk, Value::Int(usage as i32));
                    for (name, mid) in [
                        ("mapAsync", 717_u16),
                        ("getMappedRange", 718),
                        ("unmap", 719),
                        ("destroy", 720),
                    ] {
                        set_method(&mut vm.heap, buf, name, mid);
                    }
                    Value::Obj(buf)
                }
                Err(message) => throw_named(vm, "RangeError", &message),
            }
        }
        709 => {
            let Some(buf_id) = args
                .first()
                .and_then(|v| handle_of(*v, "__gpu_buf", &vm.heap))
            else {
                throw_named(vm, "TypeError", "expected GPUBuffer");
                return Value::Undefined;
            };
            let dst_offset = arg_u32(1, &vm.heap) as usize;
            let Some(bytes) = args.get(2).and_then(|v| buffer_bytes_of(*v, &vm.heap)) else {
                throw_named(vm, "TypeError", "expected BufferSource");
                return Value::Undefined;
            };
            let result = {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.webgpu.write_buffer(buf_id, dst_offset, &bytes)
            };
            match result {
                Ok(()) => Value::Undefined,
                Err(message) => throw_named(vm, "RangeError", &message),
            }
        }
        717 => {
            match handle_of(this_val, "__gpu_buf", &vm.heap) {
                Some(buf_id) => {
                    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(buf) = st.webgpu.buffers.get_mut(buf_id) {
                        buf.mapped = true;
                    }
                }
                None => {
                    throw_named(vm, "TypeError", "invalid GPUBuffer");
                    return Value::Undefined;
                }
            }
            fulfilled(Value::Undefined, vm)
        }
        718 => {
            let Some(buf_id) = handle_of(this_val, "__gpu_buf", &vm.heap) else {
                throw_named(vm, "TypeError", "invalid GPUBuffer");
                return Value::Undefined;
            };
            let offset = arg_u32(0, &vm.heap) as usize;
            let size_opt = args
                .get(1)
                .filter(|v| !matches!(v, Value::Undefined))
                .map(|v| v.to_i32(&vm.heap).max(0));
            let slice = {
                let st = state.lock().unwrap_or_else(PoisonError::into_inner);
                let Some(buf) = st.webgpu.buffers.get(buf_id) else {
                    throw_named(vm, "RangeError", "invalid buffer");
                    return Value::Undefined;
                };
                if !buf.mapped {
                    throw_named(vm, "TypeError", "buffer is not mapped");
                    return Value::Undefined;
                }
                let size =
                    size_opt.map_or_else(|| buf.bytes.len().saturating_sub(offset), |s| s as usize);
                match buf.bytes.get(offset..offset.saturating_add(size)) {
                    Some(slice) => slice.to_vec(),
                    None => {
                        throw_named(vm, "RangeError", "mapped range out of bounds");
                        return Value::Undefined;
                    }
                }
            };
            let ab = vm
                .heap
                .alloc_bytes(slice, super::typed_data::KIND_ARRAY_BUFFER);
            Value::Obj(ab)
        }
        719 | 720 => {
            if let Some(buf_id) = handle_of(this_val, "__gpu_buf", &vm.heap) {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(buf) = st.webgpu.buffers.get_mut(buf_id) {
                    if id == 719 {
                        buf.mapped = false;
                    } else {
                        buf.destroyed = true;
                        buf.bytes.clear();
                    }
                }
            }
            Value::Undefined
        }
        714 => {
            let Some(desc) = arg_obj(0) else {
                throw_named(vm, "TypeError", "shader descriptor required");
                return Value::Undefined;
            };
            let code = prop_by_name(desc, "code", &vm.heap)
                .map_or_else(String::new, |v| v.format(&vm.heap));
            match super::webgpu_wgsl::parse_wgsl(&code) {
                Ok(program) => {
                    let shader_id = {
                        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                        let id = st.webgpu.shaders.len();
                        st.webgpu.shaders.push(program);
                        id
                    };
                    let obj = vm.heap.alloc_object(None);
                    set_num(&mut vm.heap, obj, "__gpu_shader", shader_id);
                    Value::Obj(obj)
                }
                Err(message) => throw_named(vm, "SyntaxError", &message),
            }
        }
        715 => {
            let Some(desc) = arg_obj(0) else {
                throw_named(vm, "TypeError", "pipeline descriptor required");
                return Value::Undefined;
            };
            let compute = prop_by_name(desc, "compute", &vm.heap).and_then(|v| match v {
                Value::Obj(o) => Some(o),
                _ => None,
            });
            let Some(compute) = compute else {
                throw_named(vm, "TypeError", "pipeline.compute required");
                return Value::Undefined;
            };
            let shader_val = prop_by_name(compute, "module", &vm.heap).unwrap_or(Value::Undefined);
            let Some(shader_id) = handle_of(shader_val, "__gpu_shader", &vm.heap) else {
                throw_named(vm, "TypeError", "invalid GPUShaderModule");
                return Value::Undefined;
            };
            let entry_point = prop_by_name(compute, "entryPoint", &vm.heap)
                .filter(|v| !matches!(v, Value::Undefined | Value::Null))
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let pid = {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                let id = st.webgpu.pipelines.len();
                st.webgpu.pipelines.push((shader_id, entry_point));
                id
            };
            let obj = vm.heap.alloc_object(None);
            set_num(&mut vm.heap, obj, "__gpu_pipe", pid);
            set_method(&mut vm.heap, obj, "getBindGroupLayout", 721);
            Value::Obj(obj)
        }
        721 => {
            let group = arg_u32(0, &vm.heap);
            let layout = vm.heap.alloc_object(None);
            let gk = vm.heap.intern("group");
            vm.heap.set_prop(layout, gk, Value::Int(group as i32));
            Value::Obj(layout)
        }
        716 => {
            let Some(desc) = arg_obj(0) else {
                throw_named(vm, "TypeError", "bindGroup descriptor required");
                return Value::Undefined;
            };
            let entries = prop_by_name(desc, "entries", &vm.heap)
                .and_then(|v| match v {
                    Value::Obj(o) => vm.heap.array_elements(o).map(<[Value]>::to_vec),
                    _ => None,
                })
                .unwrap_or_default();
            let mut bindings = Vec::new();
            for entry in entries {
                let Value::Obj(entry_obj) = entry else {
                    continue;
                };
                let binding = prop_by_name(entry_obj, "binding", &vm.heap)
                    .map_or(0, |v| v.to_i32(&vm.heap).max(0)) as u32;
                let buffer_val = prop_by_name(entry_obj, "resource", &vm.heap)
                    .and_then(|v| match v {
                        Value::Obj(resource) => prop_by_name(resource, "buffer", &vm.heap),
                        _ => None,
                    })
                    .unwrap_or(Value::Undefined);
                if let Some(buf_id) = handle_of(buffer_val, "__gpu_buf", &vm.heap) {
                    bindings.push((binding, buf_id));
                }
            }
            let bg_id = {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                let id = st.webgpu.bind_groups.len();
                st.webgpu.bind_groups.push(bindings);
                id
            };
            let obj = vm.heap.alloc_object(None);
            set_num(&mut vm.heap, obj, "__gpu_bg", bg_id);
            Value::Obj(obj)
        }
        700 => {
            let enc_id = {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                let id = st.webgpu.encoders.len();
                st.webgpu.encoders.push(Vec::new());
                id
            };
            let enc = vm.heap.alloc_object(None);
            set_num(&mut vm.heap, enc, "__gpu_enc", enc_id);
            for (name, mid) in [
                ("beginComputePass", 701_u16),
                ("copyBufferToBuffer", 702),
                ("finish", 703),
            ] {
                set_method(&mut vm.heap, enc, name, mid);
            }
            Value::Obj(enc)
        }
        701 => {
            let Some(enc_id) = handle_of(this_val, "__gpu_enc", &vm.heap) else {
                throw_named(vm, "TypeError", "invalid command encoder");
                return Value::Undefined;
            };
            let pass = vm.heap.alloc_object(None);
            set_num(&mut vm.heap, pass, "__gpu_enc", enc_id);
            let pipe_key = vm.heap.intern("__gpu_pipe");
            vm.heap.set_prop(pass, pipe_key, Value::Int(-1));
            let bgs = vm.heap.alloc_array(Vec::new());
            let bgs_key = vm.heap.intern("__gpu_bgs");
            vm.heap.set_prop(pass, bgs_key, Value::Obj(bgs));
            for (name, mid) in [
                ("setPipeline", 704_u16),
                ("setBindGroup", 705),
                ("dispatchWorkgroups", 706),
                ("end", 707),
            ] {
                set_method(&mut vm.heap, pass, name, mid);
            }
            Value::Obj(pass)
        }
        704 => {
            if let (Value::Obj(pass), Some(pipe_id)) = (
                this_val,
                args.first()
                    .and_then(|v| handle_of(*v, "__gpu_pipe", &vm.heap)),
            ) {
                // handle_of returns usize; recover signed storage form.
                let key = vm.heap.intern("__gpu_pipe");
                vm.heap.set_prop(pass, key, Value::Int(pipe_id as i32));
            }
            Value::Undefined
        }
        705 => {
            if let Value::Obj(pass) = this_val {
                let group = arg_u32(0, &vm.heap);
                if let Some(bg_id) = args
                    .get(1)
                    .and_then(|v| handle_of(*v, "__gpu_bg", &vm.heap))
                {
                    let pair = vm
                        .heap
                        .alloc_array(vec![Value::Int(group as i32), Value::Int(bg_id as i32)]);
                    let bgs_key = vm.heap.intern("__gpu_bgs");
                    if let Some((Value::Obj(bgs), _)) = vm.heap.get_prop(pass, bgs_key)
                        && let Some(elems) = vm.heap.array_elements(bgs).map(<[Value]>::to_vec)
                    {
                        let mut next = elems;
                        next.push(Value::Obj(pair));
                        let replaced = vm.heap.alloc_array(next);
                        vm.heap.set_prop(pass, bgs_key, Value::Obj(replaced));
                    }
                }
            }
            Value::Undefined
        }
        706 => {
            let Value::Obj(pass) = this_val else {
                return Value::Undefined;
            };
            let Some(enc_id) = handle_of(this_val, "__gpu_enc", &vm.heap) else {
                return Value::Undefined;
            };
            let pipe_id =
                prop_by_name(pass, "__gpu_pipe", &vm.heap).map_or(-1, |v| v.to_i32(&vm.heap));
            if pipe_id < 0 {
                return Value::Undefined;
            }
            let x = arg_u32(0, &vm.heap).max(1);
            let y = args
                .get(1)
                .filter(|v| !matches!(v, Value::Undefined))
                .map_or(1, |v| v.to_i32(&vm.heap).max(0) as u32)
                .max(1);
            let z = args
                .get(2)
                .filter(|v| !matches!(v, Value::Undefined))
                .map_or(1, |v| v.to_i32(&vm.heap).max(0) as u32)
                .max(1);
            let mut bind_groups = Vec::new();
            let bgs_key = vm.heap.intern("__gpu_bgs");
            if let Some((Value::Obj(bgs), _)) = vm.heap.get_prop(pass, bgs_key)
                && let Some(pairs) = vm.heap.array_elements(bgs).map(<[Value]>::to_vec)
            {
                for pair in pairs {
                    if let Value::Obj(pair_obj) = pair
                        && let Some(parts) = vm.heap.array_elements(pair_obj)
                        && parts.len() >= 2
                    {
                        bind_groups.push((
                            parts[0].to_i32(&vm.heap).max(0) as u32,
                            parts[1].to_i32(&vm.heap).max(0) as usize,
                        ));
                    }
                }
            }
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(commands) = st.webgpu.encoders.get_mut(enc_id) {
                commands.push(RecordedCommand::Dispatch {
                    pipeline_id: pipe_id as usize,
                    bind_groups,
                    x,
                    y,
                    z,
                });
            }
            Value::Undefined
        }
        707 => Value::Undefined,
        702 => {
            let Some(enc_id) = handle_of(this_val, "__gpu_enc", &vm.heap) else {
                throw_named(vm, "TypeError", "invalid command encoder");
                return Value::Undefined;
            };
            let src_id = args
                .first()
                .and_then(|v| handle_of(*v, "__gpu_buf", &vm.heap));
            let dst_id = args
                .get(2)
                .and_then(|v| handle_of(*v, "__gpu_buf", &vm.heap));
            let (Some(src_id), Some(dst_id)) = (src_id, dst_id) else {
                throw_named(vm, "TypeError", "invalid buffer in copyBufferToBuffer");
                return Value::Undefined;
            };
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(commands) = st.webgpu.encoders.get_mut(enc_id) {
                commands.push(RecordedCommand::CopyBuffer {
                    src_id,
                    src_offset: arg_u32(1, &vm.heap) as usize,
                    dst_id,
                    dst_offset: arg_u32(3, &vm.heap) as usize,
                    size: arg_u32(4, &vm.heap) as usize,
                });
            }
            Value::Undefined
        }
        703 => {
            let Some(enc_id) = handle_of(this_val, "__gpu_enc", &vm.heap) else {
                throw_named(vm, "TypeError", "invalid command encoder");
                return Value::Undefined;
            };
            let cb_id = {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                let commands = st
                    .webgpu
                    .encoders
                    .get_mut(enc_id)
                    .map_or_else(Vec::new, std::mem::take);
                let id = st.webgpu.command_buffers.len();
                st.webgpu.command_buffers.push(commands);
                id
            };
            let obj = vm.heap.alloc_object(None);
            set_num(&mut vm.heap, obj, "__gpu_cb", cb_id);
            Value::Obj(obj)
        }
        708 => {
            let ids: Vec<usize> = args
                .first()
                .and_then(|v| match v {
                    Value::Obj(o) => vm.heap.array_elements(*o),
                    _ => None,
                })
                .map_or_else(Vec::new, |els| {
                    els.iter()
                        .filter_map(|v| handle_of(*v, "__gpu_cb", &vm.heap))
                        .collect()
                });
            let result = {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.webgpu.submit(&ids)
            };
            match result {
                Ok(()) => Value::Undefined,
                Err(message) => throw_named(vm, "RangeError", &message),
            }
        }
        _ => Value::Undefined,
    }
}
