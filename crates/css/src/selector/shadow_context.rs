//! Shadow tree origin for selector matching (CSS Scoping Level 1 §3).
//!
//! A stylesheet inside a shadow tree matches against that tree: `:host`
//! refers to the host element and `::slotted()` to nodes distributed by one of
//! its slots. The origin travels in a scoped thread-local so the matching
//! functions keep their `(document, node)` signature.

use super::*;

/// Shadow tree origin of the selector being matched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShadowContext {
    /// Host element of the shadow tree, for `:host`.
    pub host: Option<NodeId>,
    /// Slot originating a `::slotted()` match.
    pub slot: Option<NodeId>,
}

thread_local! {
    static SHADOW_CONTEXT: Cell<ShadowContext> = const { Cell::new(ShadowContext { host: None, slot: None }) };
}

/// Installs a [`ShadowContext`] for the duration of a match and restores the
/// previous one on drop (nested matches keep their own origin).
pub struct ShadowContextScope {
    previous: ShadowContext,
}

impl ShadowContextScope {
    /// Makes `context` the matching origin until the guard is dropped.
    #[must_use]
    pub fn enter(context: ShadowContext) -> Self {
        let previous = SHADOW_CONTEXT.with(|cell| cell.replace(context));
        Self { previous }
    }
}

impl Drop for ShadowContextScope {
    fn drop(&mut self) {
        let previous = self.previous;
        SHADOW_CONTEXT.with(|cell| cell.set(previous));
    }
}

/// Current shadow context; empty when matching outside a shadow tree.
pub(crate) fn shadow_context() -> ShadowContext {
    SHADOW_CONTEXT.with(Cell::get)
}
