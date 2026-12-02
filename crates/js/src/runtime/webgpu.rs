//! W3C WebGPU compute pipeline & WGSL software executor gated on `ExecutionProfile::Performance` (M10#1).

pub(crate) mod encoder;
pub(crate) mod globals;
pub(crate) mod state;
pub(crate) mod wgsl;

pub(crate) use globals::{build_navigator_gpu, install_webgpu_constants};
pub(crate) use state::WebGpuStore;
