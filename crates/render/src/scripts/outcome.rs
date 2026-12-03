//! Script execution result types (`ScriptExecution` and `ConsoleMessage`).

use megi_core::Document;
#[cfg(feature = "js")]
use megi_core::NodeId;

use super::{HistoryAction, LocationAction};

/// A captured `console.*` call (level + already-stringified message).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleMessage {
    /// `log`, `info`, `warn` or `error`.
    pub level: String,
    /// Space-joined stringification of the arguments.
    pub message: String,
}

/// Result of the execution stage: the mutated document plus observability data.
#[derive(Clone, Debug)]
pub struct ScriptExecution {
    /// Document after all scripts, microtasks and timer callbacks have run.
    pub document: Document,
    /// Canvas 2D surfaces created/filled by scripts (#1545), keyed by `<canvas>` node.
    /// Only available when the `js` feature is enabled (no canvas without scripts).
    #[cfg(feature = "js")]
    pub canvas_surfaces:
        std::collections::HashMap<megi_core::NodeId, megi_js::canvas::CanvasSurface>,
    /// Final `<video>` / `<audio>` playback positions (`currentTime` seconds) per node (M6#6).
    #[cfg(feature = "js")]
    pub media_positions: std::collections::HashMap<megi_core::NodeId, f64>,
    /// Per-element decoded MSE streams attached via `MediaSource` during scripts.
    #[cfg(feature = "js")]
    pub mse_media: megi_js::MseMediaStore,
    /// Mutated/initialized child `<iframe>` documents captured during scripting (#1544).
    #[cfg(feature = "js")]
    pub frame_documents: Vec<(NodeId, Document, megi_js::SandboxFlags, String)>,
    /// Scripts evaluated without an error.
    pub executed: usize,
    /// Classic scripts parsed in the realm (cache misses).
    pub scripts_parsed: usize,
    /// Classic scripts served from the parsed-script cache.
    pub scripts_reused: usize,
    /// Scripts that raised an exception or exhausted a budget.
    pub failed: usize,
    /// Captured `console.*` entries in execution order.
    pub console: Vec<ConsoleMessage>,
    /// Number of timer callbacks pumped.
    pub tasks_ran: usize,
    /// `true` when the total loop-iteration budget or the timer budget ran out.
    pub limited: bool,
    /// Event-loop iterations (timer batches + virtual-time steps).
    pub loop_iterations: usize,
    /// Virtual time advanced by the event loop (milliseconds).
    pub virtual_time_ms: u64,
    /// Timers still pending when the event loop stopped.
    pub timers_pending: usize,
    /// `location.assign/replace/reload` actions requested by scripts, in order.
    pub location_actions: Vec<LocationAction>,
    /// `history.pushState/replaceState/back/forward/go` actions, in order.
    pub history_actions: Vec<HistoryAction>,
    /// Notifications emitted by `new Notification(...)` when permission was `"granted"` (M11#2).
    pub notifications: Vec<crate::RenderNotification>,
    /// True if page scripts invoked `window.print()` (M11#3).
    pub print_requested: bool,
    /// Lifecycle events successfully dispatched (`DOMContentLoaded`, `load`).
    pub events_dispatched: usize,
    /// Wall-clock duration of the event-loop stage (microtasks + events + timers).
    pub event_loop: std::time::Duration,
}
