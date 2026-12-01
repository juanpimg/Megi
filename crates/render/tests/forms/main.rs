//! Integration tests for native form-control rendering.
//!
//! Cargo discovers `tests/<dir>/main.rs` as an integration target; the concrete
//! cases live in the sibling modules next to this file.

mod control_tree;
mod hidden_input;
mod input_pipeline;
mod input_sizing;
mod input_value;
mod select;
