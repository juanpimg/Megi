//! WebGPU queue/buffer mapping operations (`writeBuffer`, `mapAsync`,
//! `getMappedRange`, `unmap`, `destroy`) for the native VM. Split from
//! `dom_webgpu` for the per-file size cap.

use std::sync::{Arc, Mutex, PoisonError};

use super::Vm;
use super::dom_host_state::NativeHostState;
use super::dom_interfaces::throw_named;
use super::dom_webgpu::{buffer_bytes_of, fulfilled, handle_of};
use super::heap::Heap;
use super::value::{ObjId, Value};

fn arg_u32(args: &[Value], i: usize, heap: &Heap) -> u32 {
    args.get(i).map_or(0, |v| v.to_i32(heap).max(0) as u32)
}

pub(super) fn handle_write_buffer(
    vm: &mut Vm,
    state: &Arc<Mutex<NativeHostState>>,
    args: &[Value],
) -> Value {
    let Some(buf_id) = args
        .first()
        .and_then(|v| handle_of(*v, "__gpu_buf", &vm.heap))
    else {
        throw_named(vm, "TypeError", "expected GPUBuffer");
        return Value::Undefined;
    };
    let dst_offset = arg_u32(args, 1, &vm.heap) as usize;
    let Some(bytes) = args.get(2).and_then(|v| buffer_bytes_of(*v, &vm.heap)) else {
        throw_named(vm, "TypeError", "expected BufferSource");
        return Value::Undefined;
    };
    // GPUQueue.writeBuffer(buffer, bufferOffset, data, dataOffset,
    // size): only data[dataOffset..dataOffset+size] is written.
    let data_offset = args
        .get(3)
        .filter(|v| !matches!(v, Value::Undefined))
        .map_or(0, |v| v.to_i32(&vm.heap).max(0) as usize);
    let size = args
        .get(4)
        .filter(|v| !matches!(v, Value::Undefined))
        .map_or(bytes.len().saturating_sub(data_offset), |v| {
            v.to_i32(&vm.heap).max(0) as usize
        });
    if !dst_offset.is_multiple_of(4) || !data_offset.is_multiple_of(4) || !size.is_multiple_of(4) {
        throw_named(
            vm,
            "RangeError",
            "writeBuffer offsets and size must be multiples of 4",
        );
        return Value::Undefined;
    }
    let Some(end) = data_offset.checked_add(size) else {
        throw_named(vm, "RangeError", "writeBuffer data range out of bounds");
        return Value::Undefined;
    };
    if end > bytes.len() {
        throw_named(vm, "RangeError", "writeBuffer data range out of bounds");
        return Value::Undefined;
    }
    let bytes = &bytes[data_offset..end];
    let result = {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        st.webgpu.write_buffer(buf_id, dst_offset, bytes)
    };
    match result {
        Ok(()) => Value::Undefined,
        Err(message) => throw_named(vm, "RangeError", &message),
    }
}

pub(super) fn handle_map_async(
    vm: &mut Vm,
    state: &Arc<Mutex<NativeHostState>>,
    this_val: Value,
) -> Value {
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

pub(super) fn handle_get_mapped_range(
    vm: &mut Vm,
    state: &Arc<Mutex<NativeHostState>>,
    this_val: Value,
    args: &[Value],
) -> Value {
    let Some(buf_id) = handle_of(this_val, "__gpu_buf", &vm.heap) else {
        throw_named(vm, "TypeError", "invalid GPUBuffer");
        return Value::Undefined;
    };
    let offset = arg_u32(args, 0, &vm.heap) as usize;
    let size_opt = args
        .get(1)
        .filter(|v| !matches!(v, Value::Undefined))
        .map(|v| v.to_i32(&vm.heap).max(0));
    let (slice, slice_len) = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(buf) = st.webgpu.buffers.get(buf_id) else {
            throw_named(vm, "RangeError", "invalid buffer");
            return Value::Undefined;
        };
        if !buf.mapped {
            throw_named(vm, "TypeError", "buffer is not mapped");
            return Value::Undefined;
        }
        let size = size_opt.map_or_else(|| buf.bytes.len().saturating_sub(offset), |s| s as usize);
        match buf.bytes.get(offset..offset.saturating_add(size)) {
            Some(slice) => (slice.to_vec(), slice.len()),
            None => {
                throw_named(vm, "RangeError", "mapped range out of bounds");
                return Value::Undefined;
            }
        }
    };
    let ab = vm
        .heap
        .alloc_bytes(slice, super::typed_data::KIND_ARRAY_BUFFER);
    // Register the view so unmap() copies writes back (VM typed
    // arrays do not share storage with the GPU buffer).
    {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(buf) = st.webgpu.buffers.get_mut(buf_id) {
            buf.mapped_views.push((ab, offset, slice_len));
        }
    }
    Value::Obj(ab)
}

pub(super) fn handle_unmap_destroy(
    vm: &mut Vm,
    state: &Arc<Mutex<NativeHostState>>,
    this_val: Value,
    id: u16,
) -> Value {
    if let Some(buf_id) = handle_of(this_val, "__gpu_buf", &vm.heap) {
        let views = {
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.webgpu
                .buffers
                .get_mut(buf_id)
                .map_or_else(Vec::new, |buf| std::mem::take(&mut buf.mapped_views))
        };
        // Sync typed-array views written through the mapped
        // ArrayBuffers back into those buffers first.
        for &(ab, _, _) in &views {
            let links: Vec<(ObjId, usize, usize)> = vm
                .heap
                .views
                .iter()
                .filter(|&&(_, buffer, _, _)| buffer == ab)
                .map(|&(view, _, off, len)| (view, off, len))
                .collect();
            for (view, offset, len) in links {
                let Some((_, _, window)) = vm.heap.typed_window(view) else {
                    continue;
                };
                let bytes = window.to_vec();
                if let Some(obj) = vm.heap.object_mut(ab)
                    && let Some(ab_bytes) = &mut obj.bytes
                {
                    let end = (offset + len.min(bytes.len())).min(ab_bytes.len());
                    if offset < end {
                        ab_bytes[offset..end].copy_from_slice(&bytes[..end - offset]);
                    }
                }
            }
        }
        // Snapshot view bytes before locking the store again.
        let copies: Vec<(usize, Vec<u8>)> = views
            .iter()
            .filter_map(|(ab, offset, _size)| {
                let bytes = vm.heap.object(*ab)?.bytes.clone()?;
                Some((*offset, bytes))
            })
            .collect();
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(buf) = st.webgpu.buffers.get_mut(buf_id) {
            if id == 719 {
                buf.mapped = false;
                for (offset, bytes) in copies {
                    let end = (offset + bytes.len()).min(buf.bytes.len());
                    if offset < end {
                        buf.bytes[offset..end].copy_from_slice(&bytes[..end - offset]);
                    }
                }
            } else {
                buf.destroyed = true;
                buf.bytes.clear();
            }
        }
    }
    Value::Undefined
}
