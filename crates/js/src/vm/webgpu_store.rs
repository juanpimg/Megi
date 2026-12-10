//! WebGPU resource arena and `navigator.gpu` installation for the native
//! VM (buffers, shaders, pipelines, recorded commands).

use super::Vm;
use super::heap::Heap;
use super::value::{ObjId, Value};
use super::webgpu_wgsl::{BufferBytes, WgslProgram};

pub(super) const MAX_GPU_BUFFERS: usize = 256;
pub(super) const MAX_GPU_BUFFER_BYTES: usize = 64 * 1024 * 1024;

/// Owned GPU storage buffer bytes.
#[derive(Clone, Debug)]
pub(super) struct GpuBufferData {
    pub bytes: Vec<u8>,
    pub mapped: bool,
    pub destroyed: bool,
    /// Live getMappedRange views: (ArrayBuffer object, byte offset, byte
    /// size). Writes land in the buffer on unmap (copy-back, since VM
    /// typed arrays do not share storage with the GPU buffer).
    pub mapped_views: Vec<(ObjId, usize, usize)>,
}

impl BufferBytes for GpuBufferData {
    fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

/// One recorded command inside a finished command buffer.
#[derive(Clone, Debug)]
pub(super) enum RecordedCommand {
    Dispatch {
        pipeline_id: usize,
        bind_groups: Vec<(u32, usize)>,
        x: u32,
        y: u32,
        z: u32,
    },
    CopyBuffer {
        src_id: usize,
        src_offset: usize,
        dst_id: usize,
        dst_offset: usize,
        size: usize,
    },
}

/// Per-realm WebGPU resource arena.
#[derive(Default)]
pub(super) struct WebGpuStore {
    pub buffers: Vec<GpuBufferData>,
    pub shaders: Vec<WgslProgram>,
    pub pipelines: Vec<(usize, String)>,
    pub bind_groups: Vec<Vec<(u32, usize)>>,
    pub command_buffers: Vec<Vec<RecordedCommand>>,
    pub encoders: Vec<Vec<RecordedCommand>>,
}

impl WebGpuStore {
    pub(super) fn create_buffer(
        &mut self,
        size: usize,
        usage: u32,
        mapped_at_creation: bool,
    ) -> Result<usize, String> {
        if usage == 0 {
            return Err("GPUBufferDescriptor.usage must be non-zero".to_owned());
        }
        if self.buffers.len() >= MAX_GPU_BUFFERS {
            return Err("WebGPU buffer count limit exceeded".to_owned());
        }
        if size > MAX_GPU_BUFFER_BYTES {
            return Err("WebGPU buffer byte cap exceeded".to_owned());
        }
        let id = self.buffers.len();
        self.buffers.push(GpuBufferData {
            bytes: vec![0u8; size],
            mapped: mapped_at_creation,
            destroyed: false,
            mapped_views: Vec::new(),
        });
        Ok(id)
    }

    pub(super) fn write_buffer(
        &mut self,
        id: usize,
        offset: usize,
        data: &[u8],
    ) -> Result<(), String> {
        let Some(buf) = self.buffers.get_mut(id) else {
            return Err("invalid GPUBuffer handle".to_owned());
        };
        if buf.destroyed {
            return Err("GPUBuffer already destroyed".to_owned());
        }
        let end = offset
            .checked_add(data.len())
            .ok_or_else(|| "writeBuffer offset overflow".to_owned())?;
        if end > buf.bytes.len() {
            return Err("writeBuffer out of bounds".to_owned());
        }
        buf.bytes[offset..end].copy_from_slice(data);
        Ok(())
    }

    pub(super) fn submit(&mut self, cmd_ids: &[usize]) -> Result<(), String> {
        for &cid in cmd_ids {
            let cmds = self
                .command_buffers
                .get(cid)
                .cloned()
                .ok_or_else(|| "invalid GPUCommandBuffer handle".to_owned())?;
            for cmd in cmds {
                match cmd {
                    RecordedCommand::CopyBuffer {
                        src_id,
                        src_offset,
                        dst_id,
                        dst_offset,
                        size,
                    } => {
                        let slice = {
                            let src = self
                                .buffers
                                .get(src_id)
                                .ok_or_else(|| "invalid source buffer".to_owned())?;
                            let end = src_offset.saturating_add(size);
                            if src.destroyed || end > src.bytes.len() {
                                return Err("copyBufferToBuffer source out of bounds".to_owned());
                            }
                            src.bytes[src_offset..end].to_vec()
                        };
                        self.write_buffer(dst_id, dst_offset, &slice)?;
                    }
                    RecordedCommand::Dispatch {
                        pipeline_id,
                        bind_groups,
                        x,
                        y,
                        z,
                    } => {
                        let (shader_id, entry_point) = self
                            .pipelines
                            .get(pipeline_id)
                            .ok_or_else(|| "invalid GPUComputePipeline".to_owned())?
                            .clone();
                        let program = self
                            .shaders
                            .get(shader_id)
                            .ok_or_else(|| "invalid GPUShaderModule".to_owned())?
                            .clone();
                        let mut bound = Vec::new();
                        for (group, bg_id) in bind_groups {
                            if let Some(bg) = self.bind_groups.get(bg_id) {
                                for &(binding, buf_id) in bg {
                                    bound.push((group, binding, buf_id));
                                }
                            }
                        }
                        super::webgpu_wgsl::execute_dispatch(
                            &program,
                            &entry_point,
                            &bound,
                            &mut self.buffers,
                            (x, y, z),
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Installs `navigator.gpu` plus the `GPUBufferUsage`/`GPUMapMode` globals.
pub(super) fn install_webgpu(heap: &mut Heap, global_obj: ObjId, nav: ObjId) {
    let gpu = heap.alloc_object(None);
    for (name, id) in [
        ("requestAdapter", 710_u16),
        ("getPreferredCanvasFormat", 711),
    ] {
        let key = heap.intern(name);
        heap.set_prop(gpu, key, Value::NativeFunc(id));
    }
    let gpu_key = heap.intern("gpu");
    heap.set_prop(nav, gpu_key, Value::Obj(gpu));

    let usage_obj = heap.alloc_object(None);
    for (name, value) in [
        ("MAP_READ", 1_i32),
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
        let key = heap.intern(name);
        heap.set_prop(usage_obj, key, Value::Int(value));
    }
    let usage_key = heap.intern("GPUBufferUsage");
    heap.set_prop(global_obj, usage_key, Value::Obj(usage_obj));

    let map_obj = heap.alloc_object(None);
    for (name, value) in [("READ", 1_i32), ("WRITE", 2)] {
        let key = heap.intern(name);
        heap.set_prop(map_obj, key, Value::Int(value));
    }
    let map_key = heap.intern("GPUMapMode");
    heap.set_prop(global_obj, map_key, Value::Obj(map_obj));
}

pub(super) fn set_num(heap: &mut Heap, obj: ObjId, name: &str, id: usize) {
    let key = heap.intern(name);
    heap.set_prop(obj, key, Value::Int(id as i32));
}

pub(super) fn set_method(heap: &mut Heap, obj: ObjId, name: &str, id: u16) {
    let key = heap.intern(name);
    heap.set_prop(obj, key, Value::NativeFunc(id));
}

pub(super) fn make_device(vm: &mut Vm) -> Value {
    let queue = vm.heap.alloc_object(None);
    set_method(&mut vm.heap, queue, "writeBuffer", 709);
    set_method(&mut vm.heap, queue, "submit", 708);
    let device = vm.heap.alloc_object(None);
    set_prop_obj(&mut vm.heap, device, "queue", queue);
    for (name, id) in [
        ("createBuffer", 713_u16),
        ("createShaderModule", 714),
        ("createComputePipeline", 715),
        ("createBindGroup", 716),
        ("createCommandEncoder", 700),
    ] {
        set_method(&mut vm.heap, device, name, id);
    }
    Value::Obj(device)
}

pub(super) fn set_prop_obj(heap: &mut Heap, obj: ObjId, name: &str, value: ObjId) {
    let key = heap.intern(name);
    heap.set_prop(obj, key, Value::Obj(value));
}
