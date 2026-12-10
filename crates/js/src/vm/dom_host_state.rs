//! Shared host state, listeners, timers, and storage sync for [`super::dom_runtime::DomRuntime`].

use std::collections::{HashMap, HashSet};
#[cfg(any(feature = "js", feature = "native-vm"))]
use std::sync::PoisonError;
use std::sync::{Arc, Mutex};

use megi_core::{Document, NodeId};

use super::dom_custom_elements::CustomElementDefinition;
use super::heap::Heap;
use super::value::{Accessor, FuncId, ObjId, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListenerTarget {
    Window,
    Document,
    Node(NodeId),
}

/// One queued custom-element reaction (HTML §4.13.5), drained at the
/// microtask checkpoint after the triggering mutation returns.
pub(super) struct CustomReaction {
    pub node: NodeId,
    pub kind: &'static str,
    pub args: Vec<Value>,
}

/// A dynamic `import()` deferred to the microtask checkpoint, where the
/// runtime resolves, loads and evaluates the module graph.
#[cfg(any(feature = "js", feature = "native-vm"))]
pub(crate) struct PendingDynamicImport {
    pub promise: ObjId,
    pub specifier: String,
    pub base_url: String,
}

/// A fetch deferred to the microtask checkpoint because it carries an
/// AbortSignal: the provider call (and the aborted check) happens when the
/// checkpoint drains, matching the Boa fetch wrapper's timing — an abort()
/// issued synchronously after fetch() must reject the promise.
#[cfg(any(feature = "js", feature = "native-vm"))]
pub(super) struct PendingFetch {
    pub promise: ObjId,
    pub request: crate::host::FetchRequest,
    pub signal: ObjId,
}

#[cfg(any(feature = "js", feature = "native-vm"))]
pub(crate) struct SwPendingRegistration {
    pub promise: ObjId,
    pub url: String,
    pub scope: String,
}

pub(super) struct XhrEntry {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// `open(..., async=false)`: a failed synchronous send throws a
    /// NetworkError instead of firing `error` (XHR §4.6; the Boa prelude
    /// propagated the native bridge error the same way).
    pub sync: bool,
}

#[cfg(any(feature = "js", feature = "native-vm"))]
pub(super) type WsBox = Box<dyn crate::host::WebSocketTransport>;
#[cfg(not(any(feature = "js", feature = "native-vm")))]
pub(super) type WsBox = ();

/// Shared host provider & browser state accessed across `DomRuntime` and `WebDomHost`.
pub struct NativeHostState {
    pub allow_eval: bool,
    pub ready_state: String,
    pub scroll: (f64, f64),
    pub url: String,
    pub history_stack: Vec<(String, String)>,
    pub history_index: usize,
    pub cookies: String,
    pub doc_obj: ObjId,
    pub global_obj: ObjId,
    pub node_proto: ObjId,
    pub local_loaded: bool,
    pub session_loaded: bool,
    pub listeners: HashMap<(ListenerTarget, String), Vec<FuncId>>,
    /// Last observed slot distribution: slot node -> assigned nodes.
    pub slot_snapshot: Vec<(NodeId, Vec<NodeId>)>,
    /// Custom element definitions in definition order (WHATWG HTML §4.13).
    pub custom_elements: Vec<CustomElementDefinition>,
    /// Re-entrancy guard for `customElements.define` (HTML §4.13.5.1).
    pub custom_element_definition_running: bool,
    /// Pending `customElements.whenDefined` promises keyed by element name.
    pub when_defined: Vec<(String, ObjId)>,
    /// Shared prototype for `element.classList` (DOMTokenList) objects.
    pub class_list_proto: Option<ObjId>,
    /// DOMTokenList object handle -> tokens, used by its getters.
    pub class_lists: Vec<(ObjId, Vec<String>)>,
    pub timers: Vec<(u32, u64, u64, FuncId)>,
    /// MutationObserver callback per observer object (WHATWG DOM §4.4.1).
    pub(super) mutation_callbacks: HashMap<ObjId, FuncId>,
    /// Live MutationObserver registrations with delivery snapshots.
    pub(super) mutation_registrations: Vec<super::dom_observers::MutationRegistration>,
    /// IntersectionObserver configurations by observer object.
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub(super) intersection_configs: HashMap<ObjId, super::dom_intersection::IoConfig>,
    /// Live IntersectionObserver registrations with delivery state.
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub(super) intersection_registrations: Vec<super::dom_intersection::IoRegistration>,
    /// Queued custom-element reactions awaiting the microtask checkpoint.
    pub(super) custom_reactions: Vec<CustomReaction>,
    /// Child `<iframe>` realms keyed by the iframe node id in this document.
    pub(crate) child_frames: HashMap<NodeId, super::dom_frame_bridge::ChildFrameState>,
    /// Frame loader copied from the runtime so accessors can create realms
    /// lazily during script execution.
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub(crate) frame_loader: Option<crate::providers::FrameLoader>,
    /// Parent-to-child queued messages per iframe: (JSON text, sender origin).
    pub(crate) frame_inboxes: HashMap<NodeId, Vec<(String, String)>>,
    /// contentDocument proxy objects per iframe (parent heap).
    pub(crate) frame_doc_proxies: HashMap<NodeId, ObjId>,
    /// contentWindow proxy objects per iframe (parent heap).
    pub(crate) frame_window_proxies: HashMap<NodeId, ObjId>,
    /// Child-node proxy objects per (iframe, child node).
    pub(crate) frame_node_proxies: HashMap<(NodeId, NodeId), ObjId>,
    /// Opaque origin (sandboxed without allow-same-origin): location.origin
    /// reads "null" and storage access throws.
    pub opaque_origin: bool,
    /// Child-to-parent inbox shared with the parent realm's frame entry.
    pub(crate) parent_inbox: Arc<Mutex<Vec<(String, String)>>>,
    /// AbortSignal `abort` listeners by signal object (native fallback path).
    pub(super) signal_listeners: HashMap<ObjId, Vec<FuncId>>,
    /// Queued dialog toggle/close events for the microtask checkpoint.
    pub(super) pending_dialog_events: Vec<(NodeId, &'static str)>,
    /// Pending `navigator.serviceWorker.register()` calls awaiting the
    /// microtask checkpoint (worker evaluation happens there).
    pub(crate) sw_pending_registrations: Vec<SwPendingRegistration>,
    /// Live WebAssembly instances keyed by their wrapper object id.
    pub(super) wasm_instances: HashMap<ObjId, super::wasm_interp::WasmInstance>,
    /// HTMLMediaElement playback/metadata state (media bridge).
    pub(crate) media_store: super::dom_media::MediaStore,
    /// Decoded MSE payloads per media element.
    pub(crate) mse_store: super::dom_mse_store::MseStore,
    /// WebGPU resource arena (buffers/shaders/pipelines/commands).
    pub(super) webgpu: super::webgpu_store::WebGpuStore,
    /// Performance execution profile: WebGPU adapter resolves non-null.
    pub performance_profile: bool,
    /// Host media decode provider copied from the runtime (MSE appends).
    #[cfg(all(not(feature = "js"), feature = "native-vm"))]
    pub(crate) media_decode: Option<crate::native_vm_runtime::types::MediaDecodeProvider>,
    /// Max timer/rAF callbacks one `run_timers` batch may fire (embedder task
    /// budget); `usize::MAX` when unbounded. Set per batch by the runtime.
    pub timer_task_limit: usize,
    /// Cumulative timer/rAF callbacks fired; the runtime diffs it per batch
    /// so worker deliveries never inflate the timer-task count (#1221).
    pub timer_callbacks_fired: usize,
    /// window.postMessage queue drained as tasks by the event loop.
    pub message_queue: Vec<String>,
    pub next_timer: u32,
    /// Virtual clock mirrored from the embedder, in ms.
    pub now_ms: u64,
    pub raf_timers: Vec<(u32, FuncId)>,
    pub next_raf: u32,
    pub(super) xhrs: HashMap<u32, XhrEntry>,
    pub next_xhr: u32,
    pub sockets: HashMap<u32, WsBox>,
    pub socket_objs: HashMap<u32, ObjId>,
    /// WebSocket open errors awaiting delivery to the JS `onerror` handler.
    pub ws_errors: Vec<(ObjId, String)>,
    pub next_socket: u32,
    pub max_websockets: usize,
    pub max_dom_nodes: Option<usize>,
    pub active_element: Option<NodeId>,
    pub current_script: Option<NodeId>,
    pub print_requests: u32,
    pub sw_registrations: Vec<String>,
    pub worker_requests: Vec<(u32, String, ObjId)>,
    pub next_worker: u32,
    pub worker_inboxes: HashMap<u32, Vec<String>>,
    pub terminated_workers: HashSet<u32>,
    pub canvas_ctx_proto: Option<ObjId>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub canvas_store: crate::canvas::CanvasStore,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub font: Option<crate::providers::FontProvider>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub notifications: Vec<crate::host::HostNotification>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub permission_grants: Vec<crate::host::PermissionGrant>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub pending_scripts: Vec<crate::host::PendingScript>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub computed_style: Option<crate::providers::ComputedStyleProvider>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub layout: Option<crate::providers::LayoutProvider>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub storage_load: Option<crate::providers::StorageLoadFn>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub storage_save: Option<crate::providers::StorageSaveFn>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub location: Option<crate::providers::LocationProvider>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub history: Option<crate::providers::HistoryProvider>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub cookie_get: Option<crate::providers::CookieGetFn>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub cookie_set: Option<crate::providers::CookieSetFn>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub viewport: Option<crate::providers::ViewportProvider>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub media: Option<crate::providers::MediaProvider>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub fetch: Option<crate::providers::FetchProvider>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub websocket: Option<crate::providers::WebSocketProvider>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub(super) pending_fetches: Vec<PendingFetch>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub(crate) pending_dynamic_imports: Vec<PendingDynamicImport>,
}

impl NativeHostState {
    pub(super) fn new(url: String, doc_obj: ObjId, global_obj: ObjId, node_proto: ObjId) -> Self {
        Self {
            allow_eval: true,
            ready_state: "loading".to_owned(),
            scroll: (0.0, 0.0),
            history_stack: vec![("null".to_owned(), url.clone())],
            history_index: 0,
            url,
            cookies: String::new(),
            doc_obj,
            global_obj,
            node_proto,
            local_loaded: false,
            session_loaded: false,
            listeners: HashMap::new(),
            slot_snapshot: Vec::new(),
            custom_elements: Vec::new(),
            custom_element_definition_running: false,
            when_defined: Vec::new(),
            class_list_proto: None,
            class_lists: Vec::new(),
            timers: Vec::new(),
            mutation_callbacks: HashMap::new(),
            mutation_registrations: Vec::new(),
            custom_reactions: Vec::new(),
            child_frames: HashMap::new(),
            #[cfg(any(feature = "js", feature = "native-vm"))]
            frame_loader: None,
            frame_inboxes: HashMap::new(),
            frame_doc_proxies: HashMap::new(),
            frame_window_proxies: HashMap::new(),
            frame_node_proxies: HashMap::new(),
            opaque_origin: false,
            parent_inbox: Arc::new(Mutex::new(Vec::new())),
            signal_listeners: HashMap::new(),
            pending_dialog_events: Vec::new(),
            wasm_instances: HashMap::new(),
            media_store: super::dom_media::MediaStore::default(),
            mse_store: super::dom_mse_store::MseStore::default(),
            #[cfg(all(not(feature = "js"), feature = "native-vm"))]
            media_decode: None,
            webgpu: super::webgpu_store::WebGpuStore::default(),
            performance_profile: false,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            sw_pending_registrations: Vec::new(),
            #[cfg(any(feature = "js", feature = "native-vm"))]
            intersection_configs: HashMap::new(),
            #[cfg(any(feature = "js", feature = "native-vm"))]
            intersection_registrations: Vec::new(),
            timer_task_limit: usize::MAX,
            timer_callbacks_fired: 0,
            message_queue: Vec::new(),
            now_ms: 0,
            next_timer: 1,
            raf_timers: Vec::new(),
            next_raf: 1,
            xhrs: HashMap::new(),
            next_xhr: 1,
            sockets: HashMap::new(),
            socket_objs: HashMap::new(),
            ws_errors: Vec::new(),
            next_socket: 1,
            max_websockets: 16,
            max_dom_nodes: None,
            active_element: None,
            current_script: None,
            print_requests: 0,
            sw_registrations: Vec::new(),
            worker_requests: Vec::new(),
            next_worker: 1,
            worker_inboxes: HashMap::new(),
            terminated_workers: HashSet::new(),
            canvas_ctx_proto: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            canvas_store: crate::canvas::CanvasStore::new(),
            #[cfg(any(feature = "js", feature = "native-vm"))]
            font: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            notifications: Vec::new(),
            #[cfg(any(feature = "js", feature = "native-vm"))]
            permission_grants: Vec::new(),
            #[cfg(any(feature = "js", feature = "native-vm"))]
            pending_scripts: Vec::new(),
            #[cfg(any(feature = "js", feature = "native-vm"))]
            computed_style: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            layout: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            storage_load: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            storage_save: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            location: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            history: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            cookie_get: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            cookie_set: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            viewport: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            media: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            fetch: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            websocket: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            pending_fetches: Vec::new(),
            #[cfg(any(feature = "js", feature = "native-vm"))]
            pending_dynamic_imports: Vec::new(),
        }
    }
}

/// Looks up an own property value by name without mutating the string table.
pub fn prop_by_name(obj: ObjId, name: &str, heap: &Heap) -> Option<Value> {
    let object = heap.object(obj)?;
    let shape = heap.shape(object.shape);
    shape
        .props
        .iter()
        .find(|&(&k, _)| heap.get_str(k) == name)
        .and_then(|(_, &slot)| object.slots.get(slot as usize).copied())
}

pub(super) fn resolve_listener_target(
    this_val: Value,
    st: &NativeHostState,
    heap: &Heap,
) -> ListenerTarget {
    if let Some(nid) = node_from(this_val, heap) {
        return ListenerTarget::Node(nid);
    }
    if this_val == Value::Obj(st.doc_obj) {
        ListenerTarget::Document
    } else {
        ListenerTarget::Window
    }
}

pub(super) fn install_accessor(
    heap: &mut Heap,
    obj: ObjId,
    name: &str,
    get_id: Option<u16>,
    set_id: Option<u16>,
) {
    let key = heap.intern(name);
    let aid = heap.alloc_accessor(Accessor {
        get: get_id.map(Value::NativeFunc),
        set: set_id.map(Value::NativeFunc),
    });
    heap.set_prop(obj, key, Value::Accessor(aid));
}

pub(super) fn wrap_node(id: NodeId, node_proto: ObjId, heap: &mut Heap) -> Value {
    wrap_node_with_proto(id, node_proto, node_proto, heap)
}

/// Like [`wrap_node`], but a fresh wrapper gets `proto` (the most specific DOM
/// interface); the per-node identity registry still lives on `node_proto`.
pub(super) fn wrap_node_with_proto(
    id: NodeId,
    proto: ObjId,
    node_proto: ObjId,
    heap: &mut Heap,
) -> Value {
    // WHATWG DOM §4.5: a node has exactly one wrapper object per realm, so
    // `document.querySelector('p') === paragraph` holds. The registry lives on
    // the node prototype (a heap object) to keep `wrap_node` free of host locks.
    let registry_key = heap.intern("__megiNodeWrappers");
    let registry = match heap.get_prop(node_proto, registry_key) {
        Some((Value::Obj(registry), _)) => Some(registry),
        _ => None,
    };
    // NodeId carries its slot generation, so a reused slot is a new key.
    let id_key = heap.intern(&id.get().to_string());
    if let Some(registry) = registry
        && let Some((Value::Obj(wrapper), _)) = heap.get_prop(registry, id_key)
    {
        return Value::Obj(wrapper);
    }
    let obj = heap.alloc_object(Some(proto));
    let key = heap.intern("__node");
    heap.set_prop(obj, key, Value::from_f64(f64::from(id.get())));
    let registry = match registry {
        Some(registry) => registry,
        None => {
            let registry = heap.alloc_object(None);
            heap.set_prop(node_proto, registry_key, Value::Obj(registry));
            registry
        }
    };
    heap.set_prop(registry, id_key, Value::Obj(obj));
    Value::Obj(obj)
}

pub(super) fn node_from(value: Value, heap: &Heap) -> Option<NodeId> {
    let Value::Obj(obj) = value else {
        return None;
    };
    let key = prop_by_name(obj, "__node", heap)?;
    // The packed handle carries a 12-bit generation above bit 20, so it can
    // exceed i32::MAX; round-trip through f64 (which represents every u32
    // exactly) instead of the lossy ToInt32 conversion.
    let raw = key.to_f64(heap);
    if !raw.is_finite() || raw < 0.0 || raw > f64::from(u32::MAX) {
        return None;
    }
    NodeId::from_raw(raw as u32)
}

pub(super) fn query_selector(doc: &Document, selector: &str) -> Vec<NodeId> {
    // Full selector engine (compounds, combinators, pseudo-classes) when the
    // megi-css dependency is available; the simple tag/class/id fallback
    // covers builds without it.
    #[cfg(feature = "native-vm")]
    {
        megi_css::query::query_selector_all(doc, selector)
    }
    #[cfg(not(feature = "native-vm"))]
    {
        if let Some(id) = selector.strip_prefix('#') {
            doc.get_element_by_id(id).into_iter().collect()
        } else if let Some(class) = selector.strip_prefix('.') {
            doc.get_elements_by_class_name(class)
        } else {
            doc.get_elements_by_tag_name(selector)
        }
    }
}

pub(super) fn sync_storage_before(
    is_local: bool,
    target: &mut HashMap<String, String>,
    state: &Arc<Mutex<NativeHostState>>,
) {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        let already = if is_local {
            st.local_loaded
        } else {
            st.session_loaded
        };
        if already {
            return;
        }
        if is_local {
            st.local_loaded = true;
        } else {
            st.session_loaded = true;
        }
        let loader = st.storage_load.clone();
        drop(st);
        if let Some(load_fn) = loader {
            let kind = if is_local {
                crate::host::StorageKind::Local
            } else {
                crate::host::StorageKind::Session
            };
            for (k, v) in load_fn(kind) {
                target.entry(k).or_insert(v);
            }
        }
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (is_local, target, state);
}

pub(super) fn sync_storage_after(
    id: u16,
    map: &HashMap<String, String>,
    state: &Arc<Mutex<NativeHostState>>,
) {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    {
        if !matches!(id, 353..=355 | 358..=360) {
            return;
        }
        let is_local = (352..=356).contains(&id);
        let saver = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .storage_save
            .clone();
        if let Some(save_fn) = saver {
            let kind = if is_local {
                crate::host::StorageKind::Local
            } else {
                crate::host::StorageKind::Session
            };
            let pairs: Vec<(String, String)> =
                map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            save_fn(kind, &pairs);
        }
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (id, map, state);
}
