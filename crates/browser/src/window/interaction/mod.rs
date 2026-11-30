//! Pointer, keyboard and form interaction: the input half of the window shell.
//!
//! Every module here only reads and mutates [`WindowApp`](super::WindowApp) through the
//! lower layers (`state`, `pipeline`), so the grouping adds no dependencies.

mod form_controls;
mod input;
mod keyboard;
mod shell_input;
