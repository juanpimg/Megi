//! Owned GPU resource tables for [`crate::host::Host`].

pub const MAX_GPU_BUFFERS: usize = 256;
pub const MAX_GPU_BUFFER_BYTES: usize = 64 * 1024 * 1024;

/// Owned storage/staging buffer data (`Send`, zero unsafe/FFI).
#[derive(Clone, Debug)]
pub(crate) struct GpuBufferData {
    pub bytes: Vec<u8>,
    pub mapped: bool,
    pub destroyed: bool,
}

impl super::wgsl::BufferBytes for GpuBufferData {
    fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

/// Bind group entry mapping binding index `b` -> buffer handle `id`.
#[derive(Clone, Debug)]
pub(crate) struct BindGroupData {
    pub bindings: Vec<(u32, usize)>,
}

/// Compiled WGSL compute shader module.
#[derive(Clone, Debug)]
pub(crate) struct CompiledShader {
    pub program: super::wgsl::WgslProgram,
}

/// Compute pipeline binding a shader module handle.
#[derive(Clone, Debug)]
pub(crate) struct ComputePipelineData {
    pub shader_id: usize,
    pub entry_point: String,
}

/// Recorded GPU command inside a finished command buffer.
#[derive(Clone, Debug)]
pub(crate) enum RecordedCommand {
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
pub(crate) struct WebGpuStore {
    pub buffers: Vec<GpuBufferData>,
    pub shaders: Vec<CompiledShader>,
    pub pipelines: Vec<ComputePipelineData>,
    pub bind_groups: Vec<BindGroupData>,
    pub command_buffers: Vec<Vec<RecordedCommand>>,
}

impl WebGpuStore {
    pub fn create_buffer(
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
        });
        Ok(id)
    }

    pub fn write_buffer(&mut self, id: usize, offset: usize, data: &[u8]) -> Result<(), String> {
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

    pub fn submit(&mut self, cmd_ids: &[usize]) -> Result<(), String> {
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
                        let pipe = self
                            .pipelines
                            .get(pipeline_id)
                            .ok_or_else(|| "invalid GPUComputePipeline".to_owned())?
                            .clone();
                        let shader = self
                            .shaders
                            .get(pipe.shader_id)
                            .ok_or_else(|| "invalid GPUShaderModule".to_owned())?
                            .clone();
                        let mut bound = Vec::new();
                        for (group, bg_id) in bind_groups {
                            if let Some(bg) = self.bind_groups.get(bg_id) {
                                for &(binding, buf_id) in &bg.bindings {
                                    bound.push((group, binding, buf_id));
                                }
                            }
                        }
                        super::wgsl::execute_dispatch(
                            &shader.program,
                            &pipe.entry_point,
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
