//! Native safe-Rust JavaScript engine (`megi-js` M-JS1/M-JS2 foundation).
//!
//! Uses lazy function-body parsing, arena-allocated objects with hidden-class
//! shapes, mark-and-sweep GC without `Rc`/`RefCell`, and a register-based
//! bytecode VM with inline property caching.

pub mod ast;
pub mod bytecode;
pub mod bytecode_chunk;
pub mod compiler;
mod compiler_async;
mod compiler_es6;
mod compiler_expr;
mod compiler_iter;
mod compiler_optional;
mod compiler_stmt;
mod date_calc;
mod dom_browser_apis;
mod dom_builtins;
mod dom_canvas_ops;
mod dom_custom_elements;
mod dom_events;
mod dom_factories;
mod dom_fetch;
mod dom_form_data;
pub(crate) mod dom_frame_bridge;
mod dom_frame_proxies;
mod dom_history;
pub(super) mod dom_host_state;
mod dom_interface_api;
mod dom_interfaces;
mod dom_intersection;
mod dom_intersection_poll;
pub(crate) mod dom_media;
mod dom_media_api;
mod dom_media_inspect;
mod dom_mse_api;
pub(crate) mod dom_mse_store;
mod dom_net_canvas;
mod dom_node_extras;
mod dom_node_ops;
mod dom_observers;
mod dom_providers;
pub mod dom_runtime;
mod dom_shadow;
mod dom_storage_sync;
mod dom_timers;
mod dom_upgrade;
mod dom_vm_host;
mod dom_web_apis;
mod dom_webgpu;
mod dom_xhr_ws;
pub mod exec;
mod exec_array;
mod exec_async;
mod exec_builtins;
mod exec_closure;
pub(super) mod exec_collections;
mod exec_construct;
mod exec_getset;
mod exec_invoke;
mod exec_iter;
pub(super) mod exec_json;
mod exec_math;
mod exec_object;
mod exec_op_groups;
mod exec_ops;
pub(super) mod exec_promise;
mod exec_regexp;
mod exec_string;
mod exec_typed_array;
mod extended;
mod fused;
pub mod heap;
pub mod host;
pub mod lexer;
mod parse_numbers;
pub mod parser;
mod parser_async;
mod parser_es6;
mod parser_expr;
mod slotchange;
pub mod token;
mod typed_data;
pub mod value;
pub(super) mod wasm_exec;
pub(super) mod wasm_interp;
pub(super) mod webgpu_store;
pub(super) mod webgpu_wgsl;

pub use dom_events::UiEventFields;
pub use dom_host_state::{ListenerTarget, NativeHostState, prop_by_name};
pub use dom_runtime::DomRuntime;
pub use exec::{Vm, VmBudget, VmHost, VmStats};
pub use token::VmError;
pub use value::Value;

#[cfg(test)]
mod fused_tests;
