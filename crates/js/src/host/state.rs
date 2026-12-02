use super::*;

pub(crate) struct Host {
    pub document: Document,

    pub console: VecDeque<ConsoleEntry>,

    pub title: String,
    /// `document.URL` value.
    pub url: String,

    pub nodes: Vec<NodeId>,

    pub(crate) node_index: HashMap<u32, usize>,

    pub max_handles: usize,

    pub listeners: Vec<Listener>,

    pub free_listener_slots: Vec<u32>,

    pub timers: TimerQueue,

    pub next_timer_id: u64,

    pub document_write_bytes: usize,

    pub max_document_write_bytes: usize,

    pub max_document_write_nodes: usize,
    /// Maximum live nodes a script may grow the document to through DOM mutations
    /// (`cloneNode`, parsed HTML setters, …). Distinct from the `document.write` byte budget:
    /// this one bounds *arena* growth, which a few lines of `appendChild(cloneNode(true))`
    /// can otherwise double without limit (#657).
    pub max_dom_nodes: usize,
    /// Whether the DOM node-budget rejection was already reported.
    pub dom_budget_warned: bool,

    pub document_write_warned: bool,

    pub started_at: Instant,

    pub virtual_now_ms: Option<u64>,

    pub dispatch: Option<DispatchState>,

    pub computed_style_provider: Option<ComputedStyleProvider>,

    pub inline_handlers: Vec<InlineHandler>,

    pub media_provider: Option<MediaProvider>,

    pub viewport_provider: Option<ViewportProvider>,

    pub ready_state: String,

    pub scroll_x: f64,
    pub scroll_y: f64,

    pub last_event_error: Option<String>,
    /// History API provider and current length.
    pub history_provider: Option<HistoryProvider>,
    pub history_length: u32,
    /// Current history state serialized as JSON (rooted JS value also kept).
    pub history_state: String,

    pub location_provider: Option<LocationProvider>,
    /// Web Storage maps (per realm) and optional persistence provider.
    pub local_storage: StorageMap,
    pub session_storage: StorageMap,
    pub storage_provider: Option<StorageProvider>,

    pub cookie_provider: Option<CookieProvider>,
    pub cookies_fallback: Vec<FallbackCookie>,

    pub observers: Vec<ObserverRegistration>,
    /// IntersectionObserver registrations (W3C IO §3); entries are computed from the
    /// layout provider at delivery time instead of on layout changes.
    pub intersection_observers: Vec<IntersectionObserverRegistration>,

    pub observer_index: HashMap<NodeId, Vec<(usize, ObserverTarget)>>,

    pub active_element: Option<NodeId>,

    pub pending_scripts: Vec<PendingScript>,
    /// Scripts the insertion steps already handed to the host (WHATWG HTML §4.12.1 keeps a
    /// per-element "already started" flag; the handle stands in for it).
    pub started_scripts: std::collections::HashSet<NodeId>,

    pub current_script: Option<NodeId>,

    pub layout_provider: Option<LayoutProvider>,

    pub worker_loader: Option<WorkerLoader>,

    pub fetch_provider: Option<FetchProvider>,

    pub websocket_provider: Option<WebSocketProvider>,

    pub websockets: std::collections::HashMap<u32, Box<dyn WebSocketTransport>>,

    pub websocket_next_handle: u32,
    /// Shadow DOM (#1541): host element `NodeId` -> shadow-root `NodeId`.
    pub shadow_roots: std::collections::HashMap<NodeId, NodeId>,

    pub shadow_hosts: std::collections::HashMap<NodeId, NodeId>,
    /// Canvas 2D surfaces keyed by `<canvas>` node id (#1545).
    pub canvas_store: crate::canvas::CanvasStore,

    pub custom_elements: std::collections::HashMap<String, u32>,

    pub custom_element_next_handle: u32,

    pub frame_documents: std::collections::HashMap<u32, megi_core::Document>,
    pub iframe_frames: std::collections::HashMap<megi_core::NodeId, u32>,
    pub frame_next_handle: u32,
    pub frame_nodes: std::collections::HashMap<u32, megi_core::NodeId>,
    pub(super) frame_node_next_handle: u32,

    pub workers: Vec<Option<crate::runtime::WorkerState>>,

    pub worker_id: Option<u32>,

    pub worker_outbox: Option<VecDeque<String>>,

    pub module_resolver: Option<ModuleResolver>,
    pub module_loader: Option<ModuleLoader>,
    /// Resolved URL → namespace of every module already evaluated in this realm.
    ///
    /// ECMA-262 §16.2.1.6: a realm has exactly one Module Record per URL, so module-level
    /// state (React's `ReactSharedInternals`, webpack's chunk registry) must survive across
    /// `<script type="module">` elements and `import()` calls. Without this map each top-level
    /// module graph got its own copy of every shared dependency.
    pub(crate) module_registry: HashMap<String, boa_engine::JsObject>,

    pub import_map: Option<crate::import_map::ImportMap>,

    pub initial_control_values: HashMap<NodeId, Option<String>>,

    pub initial_control_checked: HashMap<NodeId, bool>,

    pub opaque_origin: bool,

    pub allow_forms: bool,

    pub allow_popups: bool,

    pub frame_depth: usize,

    pub frame_loader: Option<FrameLoader>,

    pub is_child_frame: bool,

    pub parent_origin: Option<String>,

    pub parent_same_origin: bool,

    pub parent_outbox: Option<VecDeque<(String, String, String)>>,

    pub self_messages: VecDeque<(String, String)>,

    pub frames: Vec<Option<Rc<RefCell<crate::runtime::IframeState>>>>,

    pub frame_by_node: HashMap<NodeId, u32>,

    pub idl_values: HashMap<NodeId, String>,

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

    pub max_websockets: usize,
    /// Pure-Rust W3C WebAssembly Core 1.0 MVP module/instance/memory arena (M4#6).
    pub(crate) wasm: crate::runtime::wasm::WasmRegistry,

    pub(crate) media: crate::runtime::media::MediaStore,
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

    pub(crate) custom_element_queue_warned: bool,
    /// Sheets adopted into a shadow root (`ShadowRoot.adoptedStyleSheets`, CSSOM §3.1).
    /// Keyed by the shadow root node so `[SameObject]` identity and length survive a
    /// round trip; the engine has no shadow cascade, so these never reach the author
    /// collection (see `crates/js/src/runtime/cssom/adopted.rs`).
    pub(crate) shadow_adopted_sheets: std::collections::HashMap<NodeId, Vec<boa_engine::JsValue>>,

    pub performance_entries: Vec<PerformanceEntry>,

    pub permission_grants: Vec<PermissionGrant>,
    /// Notifications emitted by `new Notification(...)` when permission is `"granted"` (M11#2).
    pub notifications: Vec<HostNotification>,

    pub print_requests: u32,
    /// True when `ExecutionProfile::Performance` is active, enabling WebGPU compute (M10#1).
    pub performance_profile: bool,
    /// Per-realm software WebGPU resource arena (M10#1).
    pub(crate) webgpu: crate::runtime::webgpu::WebGpuStore,

    pub(crate) xr_adapter: Option<std::sync::Arc<dyn crate::host::XrDeviceAdapter>>,
    /// Per-realm WebXR session registry (M10#2).
    pub(crate) webxr: crate::runtime::webxr::WebXrStore,
    /// Per-realm WebRTC signaling, track, and DataChannel store (M10#3).
    pub(crate) webrtc: crate::runtime::webrtc::WebRtcStore,
}

/// One queued custom element reaction (WHATWG HTML §4.13.5 "custom element reactions").
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CustomElementReaction {
    Connected(megi_core::NodeId),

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

    pub expires_at_ms: Option<u64>,
    /// Creation time (ms) used as the ordering tiebreak (RFC 6265 §5.4).
    pub created_ms: u64,
}

#[derive(Clone, Debug)]
pub struct PerformanceEntry {
    pub name: String,
    pub entry_type: String,
    pub start_time: f64,
    pub duration: f64,
}
