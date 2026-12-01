use super::*;

// ---------------------------------------------------------------------------
// `IntersectionObserverEntry` payloads (W3C Intersection Observer §3.2)
// ---------------------------------------------------------------------------
//
// A leaf module on purpose: both the `IntersectionObserver` bindings and the
// geometry that fills the entries need this type, and letting either one own it
// would close a module cycle between them.

/// One computed `IntersectionObserverEntry`, before it becomes a JS object.
#[derive(Clone, Copy, Debug)]
pub(crate) struct IntersectionEntry {
    pub node: NodeId,
    pub is_intersecting: bool,
    pub ratio: f64,
    pub bounding_rect: (f64, f64, f64, f64),
    pub intersection_rect: (f64, f64, f64, f64),
    /// `None` when the explicit root is gone (§3.2: rootBounds becomes null).
    pub root_bounds: Option<(f64, f64, f64, f64)>,
    pub time: f64,
}
