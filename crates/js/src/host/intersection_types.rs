use super::*;

/// One side of an `IntersectionObserver` `rootMargin`, kept unresolved so a
/// percentage can be expanded against the root box at delivery time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct MarginSide {
    /// Absolute pixels contributed by this side.
    pub px: f64,
    /// Percentage of the root dimension on this side's axis.
    pub percent: f64,
}

impl MarginSide {
    /// Resolves the side against `basis` (the undilated root width, W3C IO §2.2).
    pub(crate) fn resolve(self, basis: f64) -> f64 {
        self.px + self.percent * basis / 100.0
    }

    /// Serializes the side the way `IntersectionObserver.rootMargin` getter does:
    /// pixel lengths without decimals, percentages with a `%` suffix (W3C IO §2.2).
    pub(crate) fn serialize(self) -> String {
        if self.percent != 0.0 {
            format!("{}%", self.percent)
        } else {
            format!("{}px", self.px)
        }
    }
}

impl IntersectionMargin {
    /// Serializes the four sides space-separated, as the `rootMargin` getter must.
    pub(crate) fn serialize(self) -> String {
        [
            self.top.serialize(),
            self.right.serialize(),
            self.bottom.serialize(),
            self.left.serialize(),
        ]
        .join(" ")
    }
}

/// The four `rootMargin` sides of an `IntersectionObserver` (W3C IO §2).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct IntersectionMargin {
    pub top: MarginSide,
    pub right: MarginSide,
    pub bottom: MarginSide,
    pub left: MarginSide,
}

/// A single observed target of an `IntersectionObserver`.
///
/// The last delivered entry is remembered so a later delivery only queues a new one
/// when the spec's notification condition holds (W3C IO §3.2: `isIntersecting`
/// changed, or the ratio crossed a threshold).
#[derive(Clone, Copy, Debug)]
pub(crate) struct IntersectionTarget {
    pub node: NodeId,
    /// Whether an entry was already delivered for this target.
    pub notified: bool,
    /// `intersectionRatio` reported by the last delivered entry.
    pub last_ratio: f64,
    /// `isIntersecting` reported by the last delivered entry.
    pub last_intersecting: bool,
}

/// An `IntersectionObserver` registration (callback/object live in JS-side roots).
#[derive(Clone, Debug)]
pub(crate) struct IntersectionObserverRegistration {
    pub callback_slot: u32,
    pub object_slot: u32,
    /// Explicit root element; `None` means the implicit viewport root (W3C IO §2).
    pub root: Option<NodeId>,
    pub margin: IntersectionMargin,
    pub thresholds: Vec<f64>,
    pub targets: Vec<IntersectionTarget>,
}
