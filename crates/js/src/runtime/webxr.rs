//! W3C WebXR Device API bindings (`navigator.xr`, M10#2).

pub(crate) mod globals;
pub(crate) mod state;

pub(crate) use globals::build_navigator_xr;
pub(crate) use state::WebXrStore;
