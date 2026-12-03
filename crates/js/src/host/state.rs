use super::*;

pub(crate) struct Host {
    /// The document scripts operate on.
    pub document: Document,
    /// Captured `console` calls (until the host drains them). A deque keeps the
    /// 4096-entry cap O(1) per push instead of shifting the whole Vec (#1144).
    pub console: VecDeque<ConsoleEntry>,
    /// `document.title` value.
    pub title: String,
    /// `document.URL` value.
    pub url: String,
    /// Live `NodeId` table referenced by JS handles (`__megi_node`).
    pub nodes: Vec<NodeId>,
    /// Raw packed id → handle index, to avoid one entry per wrapper creation.
    pub(crate) node_index: HashMap<u32, usize>,
    /// Maximum number of side-table entries (anti-DoS for wrapper churn).
    pub max_handles: usize,
    /// Registered event listeners.
    pub listeners: Vec<Listener>,
    /// Reusable slots in the JS `__megi_listeners` array freed by `removeEventListener` / `once` (#567).
    pub free_listener_slots: Vec<u32>,
    /// Intrinsic pixel size of each decoded image, by node.
    ///
    /// Filled by the render after the resource stage: `naturalWidth` and
    /// `naturalHeight` read it (WHATWG HTML §4.8.4).
    pub image_sizes: HashMap<NodeId, (u32, u32)>,
    /// Scheduled timers.
    pub timers: TimerQueue,
    /// Next timer id (insertion order for `(due, id)` ordering).
    pub next_timer_id: u64,
    /// Cumulative bytes written through `document.write` in this document (anti-DoS).
    pub document_write_bytes: usize,
    /// Maximum cumulative `document.write` payload (bytes).
    pub max_document_write_bytes: usize,
    /// Maximum node count for the document scripts write into.
    pub max_document_write_nodes: usize,
    /// Maximum live nodes a script may grow the document to through DOM mutations
    /// (`cloneNode`, parsed HTML setters, …). Distinct from the `document.write` byte budget:
    /// this one bounds *arena* growth, which a few lines of `appendChild(cloneNode(true))`
    /// can otherwise double without limit (#657).
    pub max_dom_nodes: usize,
    /// Whether the DOM node-budget rejection was already reported.
    pub dom_budget_warned: bool,
    /// Whether the `document.write` budget rejection was already reported.
    pub document_write_warned: bool,
    /// Real-clock origin.
    pub started_at: Instant,
    /// Virtual clock override (`Some(ms)` after `advance`/`run_until`).
    pub virtual_now_ms: Option<u64>,
    /// Dispatch state of the event currently being delivered.
    pub dispatch: Option<DispatchState>,
    /// Injected computed-style provider.
    pub computed_style_provider: Option<ComputedStyleProvider>,
    /// Inline `on<event>` handlers (callbacks live in the JS-side rooted table).
    pub inline_handlers: Vec<InlineHandler>,
    /// Injected `matchMedia` provider.
    pub media_provider: Option<MediaProvider>,
    /// Injected viewport provider.
    pub viewport_provider: Option<ViewportProvider>,
    /// Current `document.readyState` (`loading` until the host sets it).
    pub ready_state: String,
    /// Scroll offsets changed by `window.scrollTo`/`scrollBy`.
    pub scroll_x: f64,
    pub scroll_y: f64,
    /// Last non-fatal exception thrown by an event listener (dispatch continues).
    pub last_event_error: Option<String>,
    /// History API provider and current length.
    pub history_provider: Option<HistoryProvider>,
    pub history_length: u32,
    /// Current history state serialized as JSON (rooted JS value also kept).
    pub history_state: String,
    /// `location` navigation provider.
    pub location_provider: Option<LocationProvider>,
    /// Web Storage maps (per realm) and optional persistence provider.
    pub local_storage: StorageMap,
    pub session_storage: StorageMap,
    pub storage_provider: Option<StorageProvider>,
    /// Optional host cookie jar provider and per-realm fallback store for `document.cookie`.
    pub cookie_provider: Option<CookieProvider>,
    pub cookies_fallback: Vec<FallbackCookie>,
    /// MutationObserver registrations and per-observer pending records.
    pub observers: Vec<ObserverRegistration>,
    /// IntersectionObserver registrations (W3C IO §3); entries are computed from the
    /// layout provider at delivery time instead of on layout changes.
    pub intersection_observers: Vec<IntersectionObserverRegistration>,
    /// Observed target `NodeId` -> `(observer_index_in_observers, target_options)` index (#1134).
    pub observer_index: HashMap<NodeId, Vec<(usize, ObserverTarget)>>,
    /// Currently focused element (best-effort `focus()`/`blur()` bookkeeping).
    pub active_element: Option<NodeId>,
    /// `<script>` elements that a script inserted and the host has not run yet.
    pub pending_scripts: Vec<PendingScript>,
    /// Scripts the insertion steps already handed to the host (WHATWG HTML §4.12.1 keeps a
    /// per-element "already started" flag; the handle stands in for it).
    pub started_scripts: std::collections::HashSet<NodeId>,
    /// `<script>` element currently being evaluated (`document.currentScript`, #1887).
    pub current_script: Option<NodeId>,
    /// Injected layout geometry provider (`getBoundingClientRect`/offset/client metrics).
    pub layout_provider: Option<LayoutProvider>,
    /// Worker script loader injected by the host.
    pub worker_loader: Option<WorkerLoader>,
    /// `fetch()` provider injected by the host.
    pub fetch_provider: Option<FetchProvider>,
    /// Injected WebSocket transport provider (#1534).
    pub websocket_provider: Option<WebSocketProvider>,
    /// Live WebSocket transports keyed by an opaque handle.
    pub websockets: std::collections::HashMap<u32, Box<dyn WebSocketTransport>>,
    /// Monotonic handle counter for WebSocket transports.
    pub websocket_next_handle: u32,
    /// Shadow DOM (#1541): host element `NodeId` -> shadow-root `NodeId`.
    pub shadow_roots: std::collections::HashMap<NodeId, NodeId>,
    /// Reverse map: shadow-root `NodeId` -> host element `NodeId`.
    pub shadow_hosts: std::collections::HashMap<NodeId, NodeId>,
    /// Canvas 2D surfaces keyed by `<canvas>` node id (#1545).
    pub canvas_store: crate::canvas::CanvasStore,
    /// Custom element registry (#1541): name -> integer handle; the JS constructor is stored on
    /// `globalThis.__megi_ce_<handle>` so it stays reachable without a cross-crate handle type.
    pub custom_elements: std::collections::HashMap<String, u32>,
    /// Monotonic handle counter for custom element constructors.
    pub custom_element_next_handle: u32,
    /// Same-origin framed documents for `iframe.contentDocument` (#1544).
    pub frame_documents: std::collections::HashMap<u32, megi_core::Document>,
    pub iframe_frames: std::collections::HashMap<megi_core::NodeId, u32>,
    pub frame_next_handle: u32,
    pub frame_nodes: std::collections::HashMap<u32, megi_core::NodeId>,
    pub(super) frame_node_next_handle: u32,
    /// Deterministic cooperative workers (no threads); `None` slots are terminated/dropped.
    pub workers: Vec<Option<crate::runtime::WorkerState>>,
    /// Worker id in the parent host (worker realms only).
    pub worker_id: Option<u32>,
    /// Outbox queue of the worker realm (`postMessage` from the worker), owned by this host.
    pub worker_outbox: Option<VecDeque<String>>,
    /// ES module resolver/loader injected by the host (no I/O in `js`).
    pub module_resolver: Option<ModuleResolver>,
    pub module_loader: Option<ModuleLoader>,
    /// Resolved URL → namespace of every module already evaluated in this realm.
    ///
    /// ECMA-262 §16.2.1.6: a realm has exactly one Module Record per URL, so module-level
    /// state (React's `ReactSharedInternals`, webpack's chunk registry) must survive across
    /// `<script type="module">` elements and `import()` calls. Without this map each top-level
    /// module graph got its own copy of every shared dependency.
    pub(crate) module_registry: HashMap<String, boa_engine::JsObject>,
    /// Installed import map (resolution happens before the host resolver).
    pub import_map: Option<crate::import_map::ImportMap>,
    /// Pre-mutation `value` attribute (or textarea text) for form controls, used by `form.reset()`.
    pub initial_control_values: HashMap<NodeId, Option<String>>,
    /// Pre-mutation `checked` / `selected` state for form controls/options, used by `form.reset()`.
    pub initial_control_checked: HashMap<NodeId, bool>,
    /// True when sandboxed without `allow-same-origin` (`origin === "null"`).
    pub opaque_origin: bool,
    /// Sandbox `allow-forms` capability flag (true when unsandboxed or explicitly allowed).
    pub allow_forms: bool,
    /// Sandbox `allow-popups` capability flag (true when unsandboxed or explicitly allowed).
    pub allow_popups: bool,
    /// Current frame nesting depth (`0` for top-level document).
    pub frame_depth: usize,
    /// Optional host loader for `<iframe src="...">` documents.
    pub frame_loader: Option<FrameLoader>,
    /// True when this host represents a child `<iframe>` browsing context.
    pub is_child_frame: bool,
    /// Parent host's serialized origin when `is_child_frame` is true.
    pub parent_origin: Option<String>,
    /// Whether this child frame is same-origin with its parent (and not opaque).
    pub parent_same_origin: bool,
    /// Outbox for `window.parent.postMessage(...)` (`(json_payload, child_origin, target_origin)`),
    /// owned by this (child) host; the parent drains it through the child's context.
    pub parent_outbox: Option<VecDeque<(String, String, String)>>,
    /// Pending self-targeted `window.postMessage(...)` messages (`(json_payload, origin)`).
    pub self_messages: VecDeque<(String, String)>,
    /// Child `<iframe>` browsing contexts owned by this document.
    // ARCH-EXCEPTION(#1853): iframe realms are JS-owned state reached from Boa callbacks
    // (frame bridge) and the host simultaneously; move to NodeId + arena when the frame
    // bridge stops capturing Rc across native-function boundaries. Plan: #1853.
    pub frames: Vec<Option<Rc<RefCell<crate::runtime::IframeState>>>>,
    /// Map from `<iframe>` element `NodeId` to index in `frames`.
    pub frame_by_node: HashMap<NodeId, u32>,
    /// IDL (dirty) `value` of an input, distinct from its `value` content attribute (#1953).
    pub idl_values: HashMap<NodeId, String>,
    /// IDL (dirty) `checked` state of a control, distinct from its attribute (#1953).
    pub idl_checked: HashMap<NodeId, bool>,
    /// Worker DOM-proxy event subscriptions: (worker id, NodeId, event type, proxy token).
    pub(crate) worker_dom_listeners: Vec<(u32, megi_core::NodeId, String, u64)>,
    /// Shadow mode per host `NodeId` (`open` or `closed`) — WHATWG DOM §4.9.
    pub shadow_modes: std::collections::HashMap<NodeId, String>,
    /// Local name being constructed by a registered custom element constructor.
    /// WHATWG Custom Elements §4.4.3: `super()` in a custom element constructor must
    /// create the element for that registry name instead of throwing.
    pub custom_element_construction: Option<String>,
    /// Node whose existing JS wrapper must be returned by `super()` while upgrading.
    /// WHATWG Custom Elements §4.2: upgrade reactions reuse the element's identity.
    pub custom_element_upgrade_target: Option<NodeId>,
    /// Nodes already upgraded for a registry name, in insertion order per name.
    pub custom_element_upgraded: std::collections::HashMap<NodeId, String>,
    /// Optional `extends` local name for each registered custom element.
    /// WHATWG Custom Elements §4.2: customized built-ins keep their base interface.
    pub custom_element_extends: std::collections::HashMap<String, String>,
    /// Registered service worker (its realm lives in `workers`; WHATWG SW §4/§5).
    pub service_worker: Option<crate::runtime::service_worker::SwRegistration>,
    /// In-memory CacheStorage backing `caches` in this realm (W3C Cache API §5).
    pub cache_store: crate::runtime::service_worker::CacheStore,
    /// Script URL of this realm when it is a service worker global scope.
    pub sw_script_url: String,
    /// Response handed to `FetchEvent.respondWith` in this (worker) realm (SW §5.2).
    pub sw_captured: Option<crate::runtime::service_worker::CachedResponse>,
    /// Running UTF-8 byte total of `console` (kept in sync by `push_console`/`take_console`).
    pub(crate) console_bytes: usize,
    /// Hard cap on live WebSocket transports for this realm (#2311).
    pub max_websockets: usize,
    /// Pure-Rust W3C WebAssembly Core 1.0 MVP module/instance/memory arena (M4#6).
    pub(crate) wasm: crate::runtime::wasm::WasmRegistry,
    /// `<video>` / `<audio>` (`HTMLMediaElement`) playback & metadata state (M6#6).
    pub(crate) media: crate::runtime::media::MediaStore,
    /// Per-element decoded MSE frames, PCM, and buffered ranges.
    pub(crate) mse_media: crate::runtime::media::MseMediaStore,
    /// Optional host decoder for MSE segments (`SourceBuffer.appendBuffer`).
    pub(crate) media_decode_provider: Option<crate::runtime::media::MediaDecodeProvider>,
    /// `document.domain` relaxation installed by the setter (HTML §7.1.1.2). `None`
    /// means the origin is untouched and the effective domain is the URL host.
    pub domain_override: Option<String>,
    /// Promises rejected while no handler was attached (ECMA-262 §27.2.1.6.2). The
    /// microtask checkpoint drains this list into `unhandledrejection` reports
    /// (WHATWG HTML §8.1.6.3); `Handle` removes an entry, so a late `.catch()` is not
    /// reported.
    pub(crate) unhandled_rejections:
        Vec<boa_engine::JsObject<boa_engine::builtins::promise::Promise>>,
    /// `observedAttributes` of every definition (custom element `attributeChangedCallback`
    /// filtering, WHATWG HTML §4.13.5 step 5 of "enqueue a custom element callback").
    pub(crate) custom_element_observed: std::collections::HashMap<String, Vec<String>>,
    /// The custom element reaction queue (WHATWG HTML §4.13.5 "element queue"). Reactions
    /// are enqueued by the upgrade algorithm and by the insertion/removal/attribute steps,
    /// then invoked at the outermost mutation boundary so callbacks never re-enter the DOM
    /// operations that produced them.
    pub(crate) custom_element_reactions: std::collections::VecDeque<CustomElementReaction>,
    /// Nesting depth of [`crate::runtime::node_methods::flush_custom_elements`]: a callback
    /// that mutates the DOM only enqueues, and the outermost flush drains the queue.
    pub(crate) custom_element_reaction_depth: usize,
    /// Set once a reaction is dropped because the queue cap was reached, so a pathological
    /// page gets a single warning instead of one per dropped reaction.
    pub(crate) custom_element_queue_warned: bool,
    /// Sheets adopted into a shadow root (`ShadowRoot.adoptedStyleSheets`, CSSOM §3.1).
    /// Keyed by the shadow root node so `[SameObject]` identity and length survive a
    /// round trip; the engine has no shadow cascade, so these never reach the author
    /// collection (see `crates/js/src/runtime/cssom/adopted.rs`).
    pub(crate) shadow_adopted_sheets: std::collections::HashMap<NodeId, Vec<boa_engine::JsValue>>,
    /// User Timing entries created by `performance.mark`/`measure` (#2245).
    pub performance_entries: Vec<PerformanceEntry>,
    /// Host-seeded permission states for `navigator.permissions` / `Notification` (M11#2).
    pub permission_grants: Vec<PermissionGrant>,
    /// Notifications emitted by `new Notification(...)` when permission is `"granted"` (M11#2).
    pub notifications: Vec<HostNotification>,
    /// Number of `window.print()` calls recorded in this realm (M11#3).
    pub print_requests: u32,
    /// True when `ExecutionProfile::Performance` is active, enabling WebGPU compute (M10#1).
    pub performance_profile: bool,
    /// Per-realm software WebGPU resource arena (M10#1).
    pub(crate) webgpu: crate::runtime::webgpu::WebGpuStore,
    /// Optional host XR device adapter injected via [`crate::JsRuntime::set_xr_device_adapter`] (M10#2).
    pub(crate) xr_adapter: Option<std::sync::Arc<dyn crate::host::XrDeviceAdapter>>,
    /// Per-realm WebXR session registry (M10#2).
    pub(crate) webxr: crate::runtime::webxr::WebXrStore,
    /// Per-realm WebRTC signaling, track, and DataChannel store (M10#3).
    pub(crate) webrtc: crate::runtime::webrtc::WebRtcStore,
}

/// One queued custom element reaction (WHATWG HTML §4.13.5 "custom element reactions").
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CustomElementReaction {
    /// The element's `connectedCallback`.
    Connected(megi_core::NodeId),
    /// The element's `disconnectedCallback`.
    Disconnected(megi_core::NodeId),
    /// The element's `attributeChangedCallback(localName, oldValue, newValue)`; `None`
    /// means the attribute was absent (passed to JS as `null`, per DOM §4.9.1).
    AttributeChanged {
        node: megi_core::NodeId,
        name: String,
        old: Option<String>,
        value: Option<String>,
    },
}

/// One cookie in the fallback jar used when no [`CookieProvider`] is installed.
///
/// Models the RFC 6265 §5.3 attributes that affect scoping/expiry; `HttpOnly` cookies
/// cannot be created through `document.cookie` and are never stored here.
#[derive(Clone, Debug, PartialEq)]
pub struct FallbackCookie {
    pub name: String,
    pub value: String,
    pub path: String,
    pub domain: Option<String>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<String>,
    /// Absolute expiry in the host clock (ms); `None` makes it a session cookie.
    pub expires_at_ms: Option<u64>,
    /// Creation time (ms) used as the ordering tiebreak (RFC 6265 §5.4).
    pub created_ms: u64,
}

/// One User Timing entry (`performance.mark` or `measure`).
#[derive(Clone, Debug)]
pub struct PerformanceEntry {
    pub name: String,
    pub entry_type: String,
    pub start_time: f64,
    pub duration: f64,
}
