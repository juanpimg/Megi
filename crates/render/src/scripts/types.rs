//! Public data types, defensive budgets and host context for the scripting stage.

use std::sync::{Arc, Mutex};

use crate::{HistoryAction, LocationAction};

#[cfg(feature = "js")]
use megi_core::Document;
use megi_core::NodeId;
use megi_css::ComputedStyle;

/// Default maximum size of one script source (2 MiB).
///
/// The cap is a latency budget, not a correctness one: Boa parses ~1 MB/s and interprets about
/// as fast, so a 11 MB bundle costs ~20 s of wall time before the first paint. Skipping it keeps
/// the other 40 scripts and paints YouTube in 4 s instead of 25 s (#perf-audit).
pub const DEFAULT_MAX_SCRIPT_BYTES: usize = 2 * 1024 * 1024;
/// Default total script byte budget per page (32 MiB).
pub const DEFAULT_MAX_TOTAL_SCRIPT_BYTES: usize = 32 * 1024 * 1024;
/// Default maximum number of scripts executed per page.
pub const DEFAULT_MAX_SCRIPTS: usize = 256;
/// Maximum script fetch attempts (successful or not) per page.
const DEFAULT_MAX_SCRIPT_ATTEMPTS: usize = 256;
/// Maximum module-graph fetches (including nested imports) per page.
const DEFAULT_MAX_MODULE_FETCHES: usize = 1024;
/// Maximum number of `fetch()` calls a page's scripts may make (successful or not).
const DEFAULT_MAX_FETCH_CALLS: usize = 64;
/// Maximum total bytes a page's scripts may pull through `fetch()` (#660).
const DEFAULT_MAX_FETCH_BYTES: usize = 32 * 1024 * 1024;
/// Default cap on live WebSocket connections per document (#2311).
const DEFAULT_MAX_WEBSOCKETS: usize = 16;
/// Hard ceiling: callers may tighten the WebSocket budget but never raise it (#2311).
const HARD_MAX_WEBSOCKETS: usize = DEFAULT_MAX_WEBSOCKETS;
/// Default total loop-iteration budget across all scripts of the page.
pub const DEFAULT_MAX_TOTAL_LOOP_ITERATIONS: u64 = 1_000_000;
/// Default maximum number of timer callbacks pumped after the scripts.
pub const DEFAULT_MAX_TASKS: usize = 10_000;
/// Default virtual-time budget of the event loop (milliseconds).
pub const DEFAULT_MAX_VIRTUAL_TIME_MS: u64 = 1_000;
/// Hard anti-DoS ceilings for real-site budgets (#1881). `for_real_sites()` and caller-supplied
/// limits are clamped to these regardless of how large a site's scripts request.
pub const HARD_MAX_TOTAL_LOOP_ITERATIONS: u64 = 50_000_000;
pub const HARD_MAX_TASKS: usize = 200_000;
pub const HARD_MAX_VIRTUAL_TIME_MS: u64 = 60_000;

/// Real-site defaults (10x the conservative ones) for `megi-render` on complex pages.
/// Still bounded by the hard ceilings above; the deterministic test harness keeps the
/// conservative `ScriptingLimits::default()`.
pub const REAL_SITE_MAX_TOTAL_LOOP_ITERATIONS: u64 = 10_000_000;
pub const REAL_SITE_MAX_TASKS: usize = 50_000;
pub const REAL_SITE_MAX_VIRTUAL_TIME_MS: u64 = 5_000;
/// Maximum size of one script source for real-world interactive sites (16 MiB, matches CLI `--help`).
pub const REAL_SITE_MAX_SCRIPT_BYTES: usize = 16 * 1024 * 1024;
/// Real wall-clock settle time for open WebSockets in the real-site profile (#2376).
pub const REAL_SITE_WEBSOCKET_SETTLE_MS: u64 = 500;
/// Hard cap for the opt-in WebSocket settle window (milliseconds).
pub const HARD_MAX_WEBSOCKET_SETTLE_MS: u64 = 2_000;
/// Hard ceiling for the opt-in event-loop wall-clock guard (milliseconds).
pub const HARD_MAX_EVENT_LOOP_WALL_MS: u64 = 60_000;
/// Hard ceiling for the overall scripting stage wall-clock guard (milliseconds).
pub const HARD_MAX_SCRIPTING_WALL_MS: u64 = 60_000;

/// Virtual clock step used between timer batches (milliseconds).
pub const VIRTUAL_TIME_STEP_MS: u64 = 1;
/// Absolute virtual-time origin for script execution: a large fixed origin (16 min)
/// keeps reported times independent of machine-speed startup jitter (CI flake).
#[cfg(feature = "js")]
pub(crate) const VIRTUAL_EPOCH_MS: u64 = 1_000_000;

/// Per-script execution budget (mirrors the `js` crate's `Budget` without requiring the
/// feature to be compiled in, so [`ScriptingLimits`] is part of the stable render API).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptBudget {
    /// Maximum loop iterations for one script.
    pub loop_iterations: u64,
    /// Maximum JS call recursion depth.
    pub recursion_limit: usize,
    /// Boa VM stack-size limit (abstract units).
    pub stack_size_limit: usize,
}

impl ScriptBudget {
    /// Conservative budget for small pages and tests (same values as `megi_js::Budget::SMALL`).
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

/// Defensive caps and budgets applied by the scripting stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptingLimits {
    /// Maximum number of scripts executed.
    pub max_scripts: usize,
    /// Maximum number of script fetch attempts (successful or not).
    pub max_script_attempts: usize,
    /// Maximum number of module-graph fetches (including nested imports).
    pub max_module_fetches: usize,
    /// Maximum number of `fetch()` calls a page's scripts may make (#660). The per-call loader
    /// caps bound one response, but nothing bounded the number of calls.
    pub max_fetch_calls: usize,
    /// Maximum total bytes fetched through `fetch()` per page (#660).
    pub max_fetch_bytes: usize,
    /// Maximum number of simultaneously open WebSockets per document (#2311). Each open
    /// owns a socket and a pump thread; the js runtime enforces this before the provider.
    pub max_websockets: usize,
    /// Maximum size of one script source (bytes).
    pub max_script_bytes: usize,
    /// Maximum total script bytes per page (inline + external, bytes).
    pub max_total_bytes: usize,
    /// Per-script execution budget.
    pub budget: ScriptBudget,
    /// Total loop-iteration budget shared by all scripts of the page.
    pub total_loop_iterations: u64,
    /// Maximum number of timer callbacks pumped after execution.
    pub max_tasks: usize,
    /// Maximum virtual time the event loop may advance (milliseconds). Timers whose delay
    /// would need more virtual time are left pending and the run is marked limited.
    pub max_virtual_time_ms: u64,
    /// Opt-in wall-clock window (milliseconds) to settle open WebSockets before the
    /// render finishes. `0` (the deterministic default) never sleeps; the real-site
    /// profile uses `REAL_SITE_WEBSOCKET_SETTLE_MS` (crate-private, #2376).
    pub websocket_settle_ms: u64,
    /// Optional wall-clock ceiling (milliseconds) for the post-script event loop.
    /// `0` disables wall-clock checks so deterministic test suites never depend on host speed.
    pub max_event_loop_wall_ms: u64,
    /// Optional wall-clock ceiling (milliseconds) across static + dynamic script execution.
    /// `0` disables wall-clock checks so deterministic test suites remain deterministic.
    pub max_scripting_wall_ms: u64,
}

impl ScriptingLimits {
    /// Budgets for real-world sites (#1881): 10x the conservative defaults, bounded by hard caps.
    pub fn for_real_sites() -> Self {
        Self {
            max_fetch_calls: 256,
            max_fetch_bytes: 128 * 1024 * 1024,
            max_script_bytes: REAL_SITE_MAX_SCRIPT_BYTES,
            total_loop_iterations: REAL_SITE_MAX_TOTAL_LOOP_ITERATIONS,
            max_tasks: REAL_SITE_MAX_TASKS,
            max_virtual_time_ms: REAL_SITE_MAX_VIRTUAL_TIME_MS,
            websocket_settle_ms: REAL_SITE_WEBSOCKET_SETTLE_MS,
            max_event_loop_wall_ms: 4_000,
            max_scripting_wall_ms: 10_000,
            budget: ScriptBudget {
                loop_iterations: 100_000,
                recursion_limit: 1024,
                stack_size_limit: 20_480,
            },
            ..Self::default()
        }
    }

    /// Extended budgets for 60 fps media/WebGPU workloads (YouTube MSE 30s+ playback, M10).
    pub fn for_performance() -> Self {
        Self {
            max_fetch_calls: 512,
            max_fetch_bytes: 256 * 1024 * 1024,
            max_total_bytes: 64 * 1024 * 1024,
            total_loop_iterations: HARD_MAX_TOTAL_LOOP_ITERATIONS,
            max_tasks: 100_000,
            max_virtual_time_ms: 35_000,
            max_event_loop_wall_ms: 15_000,
            max_scripting_wall_ms: 20_000,
            ..Self::for_real_sites()
        }
    }

    /// Clamps any caller-supplied limits to the hard anti-DoS ceilings (#1881).
    pub fn clamped(mut self) -> Self {
        self.total_loop_iterations = self
            .total_loop_iterations
            .min(HARD_MAX_TOTAL_LOOP_ITERATIONS);
        self.max_tasks = self.max_tasks.min(HARD_MAX_TASKS);
        self.max_virtual_time_ms = self.max_virtual_time_ms.min(HARD_MAX_VIRTUAL_TIME_MS);
        self.max_websockets = self.max_websockets.min(HARD_MAX_WEBSOCKETS);
        self.websocket_settle_ms = self.websocket_settle_ms.min(HARD_MAX_WEBSOCKET_SETTLE_MS);
        self.max_event_loop_wall_ms = self.max_event_loop_wall_ms.min(HARD_MAX_EVENT_LOOP_WALL_MS);
        self.max_scripting_wall_ms = self.max_scripting_wall_ms.min(HARD_MAX_SCRIPTING_WALL_MS);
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
            max_event_loop_wall_ms: 0,
            max_scripting_wall_ms: 0,
        }
    }
}

/// A `<script>` element found in the document (before loading).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptCandidate {
    /// `<script>` element handle.
    pub element: NodeId,
    /// Inline source text, when the script has no `src`.
    pub inline_text: Option<String>,
    /// Raw `src` attribute, when present.
    pub src: Option<String>,
    /// `defer` attribute (recorded; execution is always after parsing).
    pub deferred: bool,
    /// `async` attribute (recorded; ordering is document order, see module docs).
    pub is_async: bool,
    /// `<script type="module">` (ES module evaluated with the js crate's module subset).
    pub is_module: bool,
    /// `integrity` attribute (Subresource Integrity); verified against the fetched bytes before
    /// execution (#1527). Inline scripts are not subject to SRI.
    pub integrity: Option<String>,
    /// `nonce` attribute, used by CSP `script-src 'nonce-…'` (#1526).
    pub nonce: Option<String>,
    /// `crossorigin` attribute; classic scripts without it fetch in `no-cors` mode (#1537).
    pub crossorigin: bool,
    /// `charset` attribute of an external script, used to decode legacy bytes (#1910).
    pub charset: Option<String>,
}

/// A script ready to be evaluated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedScript {
    /// `<script>` element this source came from (`document.currentScript`, #1887).
    pub element: megi_core::NodeId,
    /// JavaScript source text.
    pub text: String,
    /// Source name used in diagnostics (`inline-script-N` or the resolved URL).
    pub source_name: String,
    /// Source size in bytes (for the byte budget).
    pub bytes: usize,
    /// `true` for `<script type="module">`.
    pub is_module: bool,
    /// Module base URL used for relative imports (external `src` URL or the document URL for
    /// inline modules); `None` for classic scripts.
    pub module_url: Option<String>,
}

/// Result of the discovery + loading stage.
#[derive(Clone, Debug, Default)]
pub struct ScriptLoadReport {
    /// Scripts ready to execute, in document order.
    pub scripts: Vec<LoadedScript>,
    /// Bytes accepted by the caps (inline + external).
    pub script_bytes: usize,
    /// Candidates dropped before execution (unsupported type, cap, duplicate, fetch error).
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
    /// Per-origin `localStorage` entries; the key is the serialized tuple origin.
    /// Prevents a page on origin A from reading/writing origin B's storage (#1476).
    pub by_origin: std::collections::HashMap<String, Vec<(String, String)>>,
}

/// Pre-script computed styles resolved on demand.
///
/// The full cascade costs hundreds of milliseconds on large pages and is only
/// observable through `getComputedStyle`, measurement APIs or transitions. The
/// pipeline installs this source instead of resolving eagerly; `snapshot_dom_signature`
/// lets the resource stage prove that scripts did not mutate the document, in which
/// case the pre-script styles are identical to the final ones and never needed.
pub trait LazyStyleSnapshot: Send + Sync {
    /// Computed style per node of the pre-script document.
    fn styles(&self) -> Arc<std::collections::HashMap<NodeId, ComputedStyle>>;
    /// Pre-script pseudo-element styles.
    fn pseudos(&self) -> Arc<megi_css::PseudoStyles>;
    /// `style_dom_signature` of the document the snapshot was taken from.
    fn snapshot_dom_signature(&self) -> u128;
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
    /// Snapshot of the computed styles (pre-script) used by `getComputedStyle`.
    pub styles: Option<Arc<std::collections::HashMap<NodeId, ComputedStyle>>>,
    /// Lazily resolved pre-script styles, used when `styles` is `None`.
    pub styles_lazy: Option<Arc<dyn LazyStyleSnapshot>>,
    /// Media context (viewport + screen medium) used to evaluate `matchMedia` queries.
    pub media: megi_css::MediaContext,
    /// Viewport size in CSS pixels (`window.innerWidth`/`innerHeight`).
    pub viewport: (u32, u32),
    /// Device pixel ratio exposed as `window.devicePixelRatio` (`RenderOptions::device_pixel_ratio`).
    pub device_pixel_ratio: f32,
    /// Shared `localStorage` (see [`RenderStorage`]); `None` = per-render memory only.
    pub storage: Option<Arc<Mutex<RenderStorage>>>,
    /// Shared normalized-script-source cache for this WebView (`None` = per-render cache).
    #[cfg(feature = "js")]
    pub script_source_cache: Option<Arc<megi_js::ScriptSourceCache>>,
    /// Shared cookie jar backing `document.cookie` (and HTTP requests); `None` = per-render jar.
    pub cookie_jar: Option<Arc<Mutex<megi_net::CookieJar>>>,
    /// Fetch configuration used by the ES module loader (`http(s)` imports share the same
    /// timeouts/caps/cookie jar as the rest of the render).
    pub fetch_options: megi_net::FetchOptions,
    /// `--no-network`: `http(s)` module imports fail with a non-fatal warning.
    pub no_network: bool,
    /// Enable deterministic cooperative Web Workers (file:// scripts).
    pub enable_workers: bool,
    /// Events dispatched on `window` by the host after `load` (e.g. `hashchange`,
    /// `popstate`) so their listeners can mutate the DOM before the final re-render.
    pub host_events: Vec<String>,
    #[cfg(feature = "js")]
    pub frame_documents: Vec<(megi_core::NodeId, megi_core::Document)>,
    /// Optional Content Security Policy enforced across `fetch`/`XHR`, modules, and `eval` (#1526).
    pub csp: Option<megi_net::csp::ContentSecurityPolicy>,
    /// Structured DOM/UI events forwarded from the host UI into the live JS realm (#1504).
    pub host_dom_events: Vec<crate::HostDomEvent>,
    /// Pre-script layout geometry (`NodeId → viewport rects`) installed into the JS
    /// runtime so scripts can measure the initial layout (viewport coords, scroll = 0).
    #[cfg(feature = "js")]
    pub layout: Option<
        std::sync::Arc<std::collections::HashMap<megi_core::NodeId, megi_js::host::LayoutRect>>,
    >,
    /// Lazy pre-script layout resolver invoked only if a script queries geometry (#534).
    #[cfg(feature = "js")]
    pub layout_provider: Option<
        Arc<
            dyn Fn() -> std::collections::HashMap<megi_core::NodeId, megi_js::host::LayoutRect>
                + Send
                + Sync,
        >,
    >,
    /// Direct node-rect lookup used by the render pipeline so repeated geometry queries
    /// reuse a single lazy snapshot without cloning the full rect map (#2163).
    #[cfg(feature = "js")]
    pub(crate) layout_lookup: Option<megi_js::host::LayoutProvider>,
    /// Optional `<iframe sandbox>` flags applied when this document is a framed subdocument (#1544).
    #[cfg(feature = "js")]
    pub sandbox_flags: Option<megi_js::SandboxFlags>,
    /// Current nesting depth in the frame tree (`0` for top-level document).
    pub frame_depth: usize,
    /// Deterministic animation/transition timeline timestamp (`RenderOptions::time_ms`).
    #[cfg(feature = "js")]
    pub animation_time_ms: f64,
    /// Lazy post-script animation/transition event resolver invoked only when listeners exist (#941).
    #[cfg(feature = "js")]
    pub timeline_events_provider: Option<TimelineEventsProvider>,
    /// Pre-decoded `<video>` / `<audio>` metadata seeded into `JsRuntime` before scripts run (M6#6).
    #[cfg(feature = "js")]
    pub media_metadata: std::collections::HashMap<NodeId, megi_js::runtime::MediaMetadata>,
    /// Live probe intrinsic image sizes (`naturalWidth`/`naturalHeight`).
    #[cfg(feature = "js")]
    pub image_sizes: Option<SharedImageSizes>,
    /// Host-seeded `(name, state)` permission grants for `navigator.permissions` / `Notification` (M11#2).
    #[cfg(feature = "js")]
    pub permission_grants: Vec<(String, String)>,
    /// True when `ExecutionProfile::Performance` is active (enables WebGPU, M10#1).
    #[cfg(feature = "js")]
    pub performance_profile: bool,
}

/// Shared live map of intrinsic image sizes from the render probe.
#[cfg(feature = "js")]
pub type SharedImageSizes = Arc<Mutex<std::collections::HashMap<NodeId, (f32, f32)>>>;

/// Callback that computes deterministic CSS animation and transition events for a document.
#[cfg(feature = "js")]
pub type TimelineEventsProvider = Arc<dyn Fn(&Document, f32) -> Vec<TimelineEvent> + Send + Sync>;

/// Deterministic CSS animation/transition DOM event computed from style diffs (#941).
#[cfg(feature = "js")]
#[derive(Clone, Debug)]
pub struct TimelineEvent {
    /// Element receiving the event.
    pub target: NodeId,
    /// DOM event type (`"animationstart"`, `"animationend"`, `"transitionend"`, ...).
    pub event_type: &'static str,
    /// Typed event payload.
    pub kind: TimelineEventKind,
}

/// Typed payload for [`TimelineEvent`].
#[cfg(feature = "js")]
#[derive(Clone, Debug)]
pub enum TimelineEventKind {
    /// `AnimationEvent` payload.
    Animation {
        animation_name: String,
        elapsed_time_secs: f64,
    },
    /// `TransitionEvent` payload.
    Transition {
        property_name: String,
        elapsed_time_secs: f64,
    },
}

impl ScriptingHostContext {
    /// Creates the host context for a render.
    pub fn new(
        styles: Option<Arc<std::collections::HashMap<NodeId, ComputedStyle>>>,
        media: megi_css::MediaContext,
        viewport: (u32, u32),
    ) -> Self {
        Self {
            styles,
            styles_lazy: None,
            media,
            viewport,
            device_pixel_ratio: 1.0,
            storage: None,
            #[cfg(feature = "js")]
            script_source_cache: None,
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
            image_sizes: None,
            #[cfg(feature = "js")]
            permission_grants: Vec::new(),
            #[cfg(feature = "js")]
            performance_profile: false,
        }
    }

    /// Empty context for direct `execute_scripts` callers: no style snapshot, default media
    /// and a 800x600 viewport (matches the pipeline default).
    pub fn empty() -> Self {
        Self {
            styles: None,
            styles_lazy: None,
            media: megi_css::MediaContext::with_viewport(800.0, 600.0),
            viewport: (800, 600),
            device_pixel_ratio: 1.0,
            storage: None,
            #[cfg(feature = "js")]
            script_source_cache: None,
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
            image_sizes: None,
            #[cfg(feature = "js")]
            permission_grants: Vec::new(),
            #[cfg(feature = "js")]
            performance_profile: false,
        }
    }
}

#[path = "outcome.rs"]
mod outcome;
pub use outcome::{ConsoleMessage, ScriptExecution};

#[cfg(test)]
#[path = "types_tests.rs"]
mod types_tests;
