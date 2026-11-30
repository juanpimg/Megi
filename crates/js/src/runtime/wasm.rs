//! Pure-Rust W3C WebAssembly Core 1.0 MVP interpreter and `WebAssembly.*` JS API (M4#6).

mod bridge;
mod cursor;
mod decode;
mod decode_ops;
mod exec;
mod exec_mem;
mod memory;
mod model;
mod numeric;
mod ops;
mod registry;

pub(crate) use bridge::{WasmOps, install_js};
pub(crate) use registry::WasmRegistry;
