use std::sync::{Arc, Mutex};

use crate::{HistoryAction, LocationAction};

use megi_core::{Document, NodeId};
use megi_css::ComputedStyle;

pub const DEFAULT_MAX_SCRIPT_BYTES: usize = 16 * 1024 * 1024;

pub const DEFAULT_MAX_TOTAL_SCRIPT_BYTES: usize = 32 * 1024 * 1024;

pub const DEFAULT_MAX_SCRIPTS: usize = 256;

const DEFAULT_MAX_SCRIPT_ATTEMPTS: usize = 256;

const DEFAULT_MAX_MODULE_FETCHES: usize = 1024;

const DEFAULT_MAX_FETCH_CALLS: usize = 64;

const DEFAULT_MAX_FETCH_BYTES: usize = 32 * 1024 * 1024;

const DEFAULT_MAX_WEBSOCKETS: usize = 16;

const HARD_MAX_WEBSOCKETS: usize = DEFAULT_MAX_WEBSOCKETS;

pub const DEFAULT_MAX_TOTAL_LOOP_ITERATIONS: u64 = 1_000_000;

pub const DEFAULT_MAX_TASKS: usize = 10_000;

pub const DEFAULT_MAX_VIRTUAL_TIME_MS: u64 = 1_000;

pub const HARD_MAX_TOTAL_LOOP_ITERATIONS: u64 = 50_000_000;
pub const HARD_MAX_TASKS: usize = 200_000;
pub const HARD_MAX_VIRTUAL_TIME_MS: u64 = 10_000;

pub const REAL_SITE_MAX_TOTAL_LOOP_ITERATIONS: u64 = 10_000_000;
pub const REAL_SITE_MAX_TASKS: usize = 50_000;
pub const REAL_SITE_MAX_VIRTUAL_TIME_MS: u64 = 5_000;

pub const REAL_SITE_WEBSOCKET_SETTLE_MS: u64 = 500;

pub const HARD_MAX_WEBSOCKET_SETTLE_MS: u64 = 2_000;

pub const VIRTUAL_TIME_STEP_MS: u64 = 1;

#[cfg(feature = "js")]
pub(crate) const VIRTUAL_EPOCH_MS: u64 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptBudget {
    pub loop_iterations: u64,

    pub recursion_limit: usize,

    pub stack_size_limit: usize,
}

impl ScriptBudget {
    pub const SMALL: Self = Self {
        loop_iterations: 100_000,
        recursion_limit: 256,
        stack_size_limit: 10_240,
    };
}

impl Default for ScriptBudget {
    fn default() -> Self {
        Self::SMALL
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptingLimits {
    pub max_scripts: usize,

    pub max_script_attempts: usize,

    pub max_module_fetches: usize,

    pub max_fetch_calls: usize,

    pub max_fetch_bytes: usize,

    pub max_websockets: usize,

    pub max_script_bytes: usize,

    pub max_total_bytes: usize,

    pub budget: ScriptBudget,

    pub total_loop_iterations: u64,

    pub max_tasks: usize,

    pub max_virtual_time_ms: u64,

    pub websocket_settle_ms: u64,
}

impl ScriptingLimits {
    pub fn for_real_sites() -> Self {
        Self {
            total_loop_iterations: REAL_SITE_MAX_TOTAL_LOOP_ITERATIONS,
            max_tasks: REAL_SITE_MAX_TASKS,
            max_virtual_time_ms: REAL_SITE_MAX_VIRTUAL_TIME_MS,
            websocket_settle_ms: REAL_SITE_WEBSOCKET_SETTLE_MS,
            budget: ScriptBudget {
                loop_iterations: 100_000,
                recursion_limit: 4096,
                stack_size_limit: 40_960,
            },
            ..Self::default()
        }
    }

    pub fn clamped(mut self) -> Self {
        self.total_loop_iterations = self
            .total_loop_iterations
            .min(HARD_MAX_TOTAL_LOOP_ITERATIONS);
        self.max_tasks = self.max_tasks.min(HARD_MAX_TASKS);
        self.max_virtual_time_ms = self.max_virtual_time_ms.min(HARD_MAX_VIRTUAL_TIME_MS);
        self.max_websockets = self.max_websockets.min(HARD_MAX_WEBSOCKETS);
        self.websocket_settle_ms = self.websocket_settle_ms.min(HARD_MAX_WEBSOCKET_SETTLE_MS);
        self
    }
}

impl Default for ScriptingLimits {
    fn default() -> Self {
        Self {
            max_scripts: DEFAULT_MAX_SCRIPTS,
            max_script_attempts: DEFAULT_MAX_SCRIPT_ATTEMPTS,
            max_module_fetches: DEFAULT_MAX_MODULE_FETCHES,
            max_fetch_calls: DEFAULT_MAX_FETCH_CALLS,
            max_fetch_bytes: DEFAULT_MAX_FETCH_BYTES,
            max_websockets: DEFAULT_MAX_WEBSOCKETS,
            max_script_bytes: DEFAULT_MAX_SCRIPT_BYTES,
            max_total_bytes: DEFAULT_MAX_TOTAL_SCRIPT_BYTES,
            budget: ScriptBudget::default(),
            total_loop_iterations: DEFAULT_MAX_TOTAL_LOOP_ITERATIONS,
            max_tasks: DEFAULT_MAX_TASKS,
            max_virtual_time_ms: DEFAULT_MAX_VIRTUAL_TIME_MS,
            websocket_settle_ms: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptCandidate {
    pub element: NodeId,

    pub inline_text: Option<String>,

    pub src: Option<String>,

    pub deferred: bool,

    pub is_async: bool,

    pub is_module: bool,

    pub integrity: Option<String>,
    /// `nonce` attribute, used by CSP `script-src 'nonce-…'` (#1526).
    pub nonce: Option<String>,

    pub crossorigin: bool,

    pub charset: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedScript {
    pub element: megi_core::NodeId,

    pub text: String,
    /// Source name used in diagnostics (`inline-script-N` or the resolved URL).
    pub source_name: String,

    pub bytes: usize,

    pub is_module: bool,
    /// Module base URL used for relative imports (external `src` URL or the document URL for
    /// inline modules); `None` for classic scripts.
    pub module_url: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ScriptLoadReport {
    pub scripts: Vec<LoadedScript>,

    pub script_bytes: usize,

    pub skipped: usize,
}

/// Persistent Web Storage shared across renders (R155).
///
/// Only `localStorage` is persisted: `sessionStorage` is a per-render in-memory area (a
/// new render is a new browsing context). Pass it through
/// [`crate::RenderOptions::storage`] as `Arc<Mutex<RenderStorage>>` to emulate a browser
/// profile: writes made by scripts in one render are visible to later renders sharing the
/// same value. Without a shared value every render starts with empty storage.
#[derive(Clone, Debug, Default)]
pub struct RenderStorage {
    /// `localStorage` entries for non-HTTP(S) documents (single-origin compatibility).
    pub local: Vec<(String, String)>,

    pub by_origin: std::collections::HashMap<String, Vec<(String, String)>>,
}

/// Host environment exposed to page scripts (WP-6.5): the **pre-script computed style
/// snapshot**, the render's media context, the real viewport, shared Web Storage and any
/// host-dispatched events (e.g. `hashchange`/`popstate`).
///
/// The style snapshot is taken right after parsing (author + UA cascade) and before scripts
/// run, so `getComputedStyle` reads what the page looked like when scripting started;
/// layout/paint are recomputed afterwards from the mutated DOM. `matchMedia` and
/// `innerWidth`/`innerHeight` use the same viewport as the stylesheet cascade and layout.
pub struct ScriptingHostContext {
    pub styles: Option<Arc<std::collections::HashMap<NodeId, ComputedStyle>>>,

    pub media: megi_css::MediaContext,
    /// Viewport size in CSS pixels (`window.innerWidth`/`innerHeight`).
    pub viewport: (u32, u32),

    pub device_pixel_ratio: f32,

    pub storage: Option<Arc<Mutex<RenderStorage>>>,
    /// Shared cookie jar backing `document.cookie` (and HTTP requests); `None` = per-render jar.
    pub cookie_jar: Option<Arc<Mutex<megi_net::CookieJar>>>,

    pub fetch_options: megi_net::FetchOptions,

    pub no_network: bool,

    pub enable_workers: bool,
    /// Events dispatched on `window` by the host after `load` (e.g. `hashchange`,
    /// `popstate`) so their listeners can mutate the DOM before the final re-render.
    pub host_events: Vec<String>,
    #[cfg(feature = "js")]
    pub frame_documents: Vec<(megi_core::NodeId, megi_core::Document)>,

    pub csp: Option<megi_net::csp::ContentSecurityPolicy>,
    /// Structured DOM/UI events forwarded from the host UI into the live JS realm (#1504).
    pub host_dom_events: Vec<crate::HostDomEvent>,

    #[cfg(feature = "js")]
    pub layout: Option<
        std::sync::Arc<std::collections::HashMap<megi_core::NodeId, megi_js::host::LayoutRect>>,
    >,

    #[cfg(feature = "js")]
    pub layout_provider: Option<
        Arc<
            dyn Fn() -> std::collections::HashMap<megi_core::NodeId, megi_js::host::LayoutRect>
                + Send
                + Sync,
        >,
    >,

    #[cfg(feature = "js")]
    pub(crate) layout_lookup: Option<megi_js::host::LayoutProvider>,

    #[cfg(feature = "js")]
    pub sandbox_flags: Option<megi_js::SandboxFlags>,

    pub frame_depth: usize,

    #[cfg(feature = "js")]
    pub animation_time_ms: f64,

    #[cfg(feature = "js")]
    pub timeline_events_provider: Option<TimelineEventsProvider>,

    #[cfg(feature = "js")]
    pub media_metadata: std::collections::HashMap<NodeId, megi_js::runtime::MediaMetadata>,

    #[cfg(feature = "js")]
    pub permission_grants: Vec<(String, String)>,
    /// True when `ExecutionProfile::Performance` is active (enables WebGPU, M10#1).
    #[cfg(feature = "js")]
    pub performance_profile: bool,
}

/// Callback that computes deterministic CSS animation and transition events for a document.
#[cfg(feature = "js")]
pub type TimelineEventsProvider = Arc<dyn Fn(&Document, f32) -> Vec<TimelineEvent> + Send + Sync>;

/// Deterministic CSS animation/transition DOM event computed from style diffs (#941).
#[cfg(feature = "js")]
#[derive(Clone, Debug)]
pub struct TimelineEvent {
    pub target: NodeId,
    /// DOM event type (`"animationstart"`, `"animationend"`, `"transitionend"`, ...).
    pub event_type: &'static str,

    pub kind: TimelineEventKind,
}

#[cfg(feature = "js")]
#[derive(Clone, Debug)]
pub enum TimelineEventKind {
    Animation {
        animation_name: String,
        elapsed_time_secs: f64,
    },

    Transition {
        property_name: String,
        elapsed_time_secs: f64,
    },
}

impl ScriptingHostContext {
    pub fn new(
        styles: Option<Arc<std::collections::HashMap<NodeId, ComputedStyle>>>,
        media: megi_css::MediaContext,
        viewport: (u32, u32),
    ) -> Self {
        Self {
            styles,
            media,
            viewport,
            device_pixel_ratio: 1.0,
            storage: None,
            cookie_jar: None,
            fetch_options: megi_net::FetchOptions::default(),
            no_network: false,
            host_events: Vec::new(),
            #[cfg(feature = "js")]
            frame_documents: Vec::new(),
            host_dom_events: Vec::new(),
            enable_workers: true,
            csp: None,
            #[cfg(feature = "js")]
            layout: None,
            #[cfg(feature = "js")]
            layout_provider: None,
            #[cfg(feature = "js")]
            layout_lookup: None,
            #[cfg(feature = "js")]
            sandbox_flags: None,
            frame_depth: 0,
            #[cfg(feature = "js")]
            animation_time_ms: 0.0,
            #[cfg(feature = "js")]
            timeline_events_provider: None,
            #[cfg(feature = "js")]
            media_metadata: std::collections::HashMap::new(),
            #[cfg(feature = "js")]
            permission_grants: Vec::new(),
            #[cfg(feature = "js")]
            performance_profile: false,
        }
    }

    pub fn empty() -> Self {
        Self {
            styles: None,
            media: megi_css::MediaContext::with_viewport(800.0, 600.0),
            viewport: (800, 600),
            device_pixel_ratio: 1.0,
            storage: None,
            cookie_jar: None,
            fetch_options: megi_net::FetchOptions::default(),
            no_network: false,
            host_events: Vec::new(),
            #[cfg(feature = "js")]
            frame_documents: Vec::new(),
            host_dom_events: Vec::new(),
            enable_workers: true,
            csp: None,
            #[cfg(feature = "js")]
            layout: None,
            #[cfg(feature = "js")]
            layout_provider: None,
            #[cfg(feature = "js")]
            layout_lookup: None,
            #[cfg(feature = "js")]
            sandbox_flags: None,
            frame_depth: 0,
            #[cfg(feature = "js")]
            animation_time_ms: 0.0,
            #[cfg(feature = "js")]
            timeline_events_provider: None,
            #[cfg(feature = "js")]
            media_metadata: std::collections::HashMap::new(),
            #[cfg(feature = "js")]
            permission_grants: Vec::new(),
            #[cfg(feature = "js")]
            performance_profile: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleMessage {
    pub level: String,

    pub message: String,
}

#[derive(Clone, Debug)]
pub struct ScriptExecution {
    pub document: Document,
    /// Canvas 2D surfaces created/filled by scripts (#1545), keyed by `<canvas>` node.
    /// Only available when the `js` feature is enabled (no canvas without scripts).
    #[cfg(feature = "js")]
    pub canvas_surfaces:
        std::collections::HashMap<megi_core::NodeId, megi_js::canvas::CanvasSurface>,

    #[cfg(feature = "js")]
    pub media_positions: std::collections::HashMap<megi_core::NodeId, f64>,

    #[cfg(feature = "js")]
    pub frame_documents: Vec<(NodeId, Document, megi_js::SandboxFlags, String)>,

    pub executed: usize,

    pub failed: usize,

    pub console: Vec<ConsoleMessage>,

    pub tasks_ran: usize,

    pub limited: bool,

    pub loop_iterations: usize,

    pub virtual_time_ms: u64,

    pub timers_pending: usize,

    pub location_actions: Vec<LocationAction>,

    pub history_actions: Vec<HistoryAction>,
    /// Notifications emitted by `new Notification(...)` when permission was `"granted"` (M11#2).
    pub notifications: Vec<crate::RenderNotification>,

    pub print_requested: bool,

    pub events_dispatched: usize,

    pub event_loop: std::time::Duration,
}

#[cfg(test)]
#[path = "types_tests.rs"]
mod types_tests;
