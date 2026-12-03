//! Counters for the per-realm structures a long-running page can grow.

/// Counters for the per-realm structures a long-running page can grow.
///
/// Printed by `MEGI_TRACE_PHASES=1` after scripting so a memory spike can be attributed to a
/// table (handles, listeners, observers) instead of the document itself (#perf-audit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostUsage {
    /// Live node handles handed to scripts.
    pub nodes: usize,
    /// Registered event listeners.
    pub listeners: usize,
    /// `MutationObserver` registrations.
    pub observers: usize,
    /// Pending mutation records across every observer.
    pub observer_records: usize,
    /// Nodes in the document arena, including text nodes.
    pub document_nodes: usize,
    /// Scripts a script inserted and the host has not run yet.
    pub pending_scripts: usize,
    /// Captured console entries not drained yet.
    pub console: usize,
}
