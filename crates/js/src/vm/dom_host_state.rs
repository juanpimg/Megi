//! Shared host state, listeners, timers, and storage sync for [`super::dom_runtime::DomRuntime`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, NodeId};

use super::dom_web_apis::WebApiState;
use super::heap::Heap;
use super::value::{FuncId, ObjId, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListenerTarget {
    Window,
    Document,
    Node(NodeId),
}

pub(super) struct XhrEntry {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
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
    pub timers: Vec<(u32, FuncId)>,
    pub next_timer: u32,
    pub raf_timers: Vec<(u32, FuncId)>,
    pub next_raf: u32,
    pub(super) xhrs: HashMap<u32, XhrEntry>,
    pub next_xhr: u32,
    pub sockets: HashMap<u32, WsBox>,
    pub next_socket: u32,
    pub canvas_ctx_proto: Option<ObjId>,
    #[cfg(any(feature = "js", feature = "native-vm"))]
    pub canvas_store: crate::canvas::CanvasStore,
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
            timers: Vec::new(),
            next_timer: 1,
            raf_timers: Vec::new(),
            next_raf: 1,
            xhrs: HashMap::new(),
            next_xhr: 1,
            sockets: HashMap::new(),
            next_socket: 1,
            canvas_ctx_proto: None,
            #[cfg(any(feature = "js", feature = "native-vm"))]
            canvas_store: crate::canvas::CanvasStore::new(),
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
    if let Some(nid) = super::dom_runtime::node_from(this_val, heap) {
        return ListenerTarget::Node(nid);
    }
    if this_val == Value::Obj(st.doc_obj) {
        ListenerTarget::Document
    } else {
        ListenerTarget::Window
    }
}

pub(super) fn sync_storage_before(
    id: u16,
    web_apis: &mut WebApiState,
    state: &Arc<Mutex<NativeHostState>>,
) {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    {
        let is_local = (352..=356).contains(&id);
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
            let target = if is_local {
                &mut web_apis.local_storage
            } else {
                &mut web_apis.session_storage
            };
            for (k, v) in load_fn(kind) {
                target.entry(k).or_insert(v);
            }
        }
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (id, web_apis, state);
}

pub(super) fn sync_storage_after(
    id: u16,
    web_apis: &WebApiState,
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
            let map = if is_local {
                &web_apis.local_storage
            } else {
                &web_apis.session_storage
            };
            let pairs: Vec<(String, String)> =
                map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            save_fn(kind, &pairs);
        }
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (id, web_apis, state);
}

pub(super) fn dispatch_event_from_state(
    vm: &mut super::Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
    target: ListenerTarget,
    event_type: &str,
    bubbles: bool,
) -> Result<bool, super::VmError> {
    let mut path = vec![target];
    if bubbles {
        if let ListenerTarget::Node(mut cur) = target {
            let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
            while let Some(parent) = guard.try_node(cur).and_then(|n| n.parent) {
                if parent != guard.root() {
                    path.push(ListenerTarget::Node(parent));
                }
                cur = parent;
            }
            path.push(ListenerTarget::Document);
            path.push(ListenerTarget::Window);
        } else if target == ListenerTarget::Document {
            path.push(ListenerTarget::Window);
        }
    }
    let st_snap = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        (
            st.global_obj,
            st.doc_obj,
            st.node_proto,
            path.iter()
                .map(|&t| {
                    (
                        t,
                        st.listeners
                            .get(&(t, event_type.to_owned()))
                            .cloned()
                            .unwrap_or_default(),
                    )
                })
                .collect::<Vec<_>>(),
        )
    };
    let ev = vm.heap.alloc_object(None);
    let target_val = match target {
        ListenerTarget::Window => Value::Obj(st_snap.0),
        ListenerTarget::Document => Value::Obj(st_snap.1),
        ListenerTarget::Node(nid) => super::dom_runtime::wrap_node(nid, st_snap.2, &mut vm.heap),
    };
    let tk = vm.heap.intern("type");
    let tv = vm.heap.intern(event_type);
    vm.heap.set_prop(ev, tk, Value::Str(tv));
    let bk = vm.heap.intern("bubbles");
    vm.heap.set_prop(ev, bk, Value::Bool(bubbles));
    let dpk = vm.heap.intern("defaultPrevented");
    vm.heap.set_prop(ev, dpk, Value::Bool(false));
    let targ_k = vm.heap.intern("target");
    vm.heap.set_prop(ev, targ_k, target_val);
    let pdk = vm.heap.intern("preventDefault");
    vm.heap.set_prop(ev, pdk, Value::NativeFunc(431));
    let spk = vm.heap.intern("stopPropagation");
    vm.heap.set_prop(ev, spk, Value::NativeFunc(432));
    let ev_val = Value::Obj(ev);
    let cur_k = vm.heap.intern("currentTarget");
    let stop_k = vm.heap.intern("__stopped");

    for (loc, funcs) in st_snap.3 {
        if vm
            .heap
            .get_prop(ev, stop_k)
            .is_some_and(|(v, _)| v.to_bool(&vm.heap))
        {
            break;
        }
        let loc_val = match loc {
            ListenerTarget::Window => Value::Obj(st_snap.0),
            ListenerTarget::Document => Value::Obj(st_snap.1),
            ListenerTarget::Node(nid) => {
                super::dom_runtime::wrap_node(nid, st_snap.2, &mut vm.heap)
            }
        };
        vm.heap.set_prop(ev, cur_k, loc_val);
        for func in funcs {
            vm.call_callback_with_this(func, loc_val, vec![ev_val]);
            if let Some(err) = vm.last_error.take() {
                return Err(err);
            }
        }
    }
    let prevented = vm
        .heap
        .get_prop(ev, dpk)
        .is_some_and(|(v, _)| v.to_bool(&vm.heap));
    Ok(!prevented)
}
