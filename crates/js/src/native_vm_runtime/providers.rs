//! Provider setters, host compatibility hooks, and diagnostics for native [`JsRuntime`].

use std::collections::HashMap;
use std::sync::{Arc, PoisonError};

use megi_core::{Document, NodeId};

use crate::canvas::CanvasSurface;
use crate::error::JsError;
use crate::host::{
    HostNotification, HostUsage, PendingScript, PermissionGrant, SandboxFlags, StorageProvider,
    XrDeviceAdapter,
};
use crate::import_map::ImportMap;
use crate::providers::{
    ComputedStyleProvider, FetchProvider, FontProvider, FrameLoader, HistoryProvider,
    LayoutProvider, LocationProvider, MediaProvider, ModuleLoader, ModuleResolver,
    ViewportProvider, WebSocketProvider, WorkerLoader,
};

use super::JsRuntime;
use super::types::{
    Budget, DecodedMediaView, MediaDecodeProvider, MediaMetadata, MseMediaStore,
    SwNavigationResponse,
};

impl JsRuntime {
    #[must_use]
    pub fn ready_state(&self) -> String {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .ready_state
            .clone()
    }

    pub fn set_ready_state(&mut self, state: impl Into<String>) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .ready_state = state.into();
    }

    #[must_use]
    pub fn scroll_position(&self) -> (f64, f64) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .scroll
    }

    #[must_use]
    pub fn canvas_surfaces(&self) -> HashMap<NodeId, CanvasSurface> {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .canvas_store
            .clone_surfaces()
    }

    pub fn set_allow_eval(&self, allow: bool) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .allow_eval = allow;
    }

    pub fn set_budget(&mut self, budget: Budget) {
        self.budget = budget;
    }

    pub fn set_computed_style_provider(&mut self, provider: ComputedStyleProvider) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .computed_style = Some(provider);
    }

    pub fn set_layout_provider(&mut self, provider: LayoutProvider) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .layout = Some(provider);
    }

    pub fn set_media_provider(&mut self, provider: MediaProvider) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .media = Some(provider);
    }

    pub fn set_viewport_provider(&mut self, provider: ViewportProvider) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .viewport = Some(provider);
    }

    pub fn set_history_provider(&mut self, provider: HistoryProvider) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .history = Some(provider);
    }

    pub fn set_location_provider(&mut self, provider: LocationProvider) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .location = Some(provider);
    }

    pub fn set_storage_provider(&mut self, provider: StorageProvider) {
        let h = self.host_lock();
        let mut st = h.lock().unwrap_or_else(PoisonError::into_inner);
        st.storage_load = Some(provider.load);
        st.storage_save = Some(provider.save);
    }

    pub fn set_cookie_provider(&mut self, provider: crate::host::CookieProvider) {
        let h = self.host_lock();
        let mut st = h.lock().unwrap_or_else(PoisonError::into_inner);
        st.cookie_get = Some(provider.get);
        st.cookie_set = Some(provider.set);
    }

    pub fn set_fetch_provider(&mut self, provider: FetchProvider) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fetch = Some(provider);
    }

    pub fn set_websocket_provider(&mut self, provider: WebSocketProvider) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .websocket = Some(provider);
    }

    pub fn set_module_resolver(&mut self, resolver: ModuleResolver) {
        self.module_resolver = Some(resolver);
    }

    pub fn set_module_loader(&mut self, loader: ModuleLoader) {
        self.module_loader = Some(loader);
    }

    pub fn set_import_map_json(&mut self, source: &str) -> Result<(), JsError> {
        self.import_map = Some(ImportMap::from_json(source)?);
        Ok(())
    }

    pub fn set_font_provider(&mut self, provider: FontProvider) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .font = Some(provider);
    }

    pub fn set_frame_loader(&mut self, loader: FrameLoader) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .frame_loader = Some(loader.clone());
        self.frame_loader = Some(loader);
    }

    pub fn set_worker_loader(&mut self, loader: WorkerLoader) {
        self.worker_loader = Some(loader);
    }

    pub fn set_media_decode_provider(&mut self, p: MediaDecodeProvider) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .media_decode = Some(p.clone());
        self.media_decode = Some(p);
    }

    pub fn set_xr_device_adapter(&mut self, _adapter: Arc<dyn XrDeviceAdapter>) {}

    pub fn set_permission_grants(&mut self, grants: Vec<PermissionGrant>) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .permission_grants = grants;
    }

    pub fn set_max_dom_nodes(&mut self, max: usize) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .max_dom_nodes = Some(max);
    }

    pub fn set_max_websockets(&mut self, max: usize) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .max_websockets = max;
    }

    pub fn set_opaque_origin(&mut self, opaque: bool) {
        self.opaque_origin = opaque;
    }

    pub fn set_sandbox_flags(&mut self, flags: SandboxFlags) {
        self.sandbox_flags = flags;
    }

    pub fn set_frame_depth(&mut self, depth: usize) {
        self.frame_depth = depth;
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        let text = title.into();
        let doc_arc = self.inner.document();
        let mut doc = doc_arc.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(&tid) = doc.get_elements_by_tag_name("title").first() {
            let _ = doc.set_text_content(tid, &text);
        } else if let Some(hid) = doc.head() {
            let tid = doc.create_element(megi_core::Namespace::Html, "title", Vec::new());
            let _ = doc.append_child(hid, tid);
            let _ = doc.set_text_content(tid, &text);
        }
    }

    pub fn set_active_element(&mut self, node: Option<NodeId>) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .active_element = node;
    }

    pub fn set_current_script(&mut self, node: Option<NodeId>) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .current_script = node;
    }

    pub fn set_performance_profile(&mut self, enabled: bool) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .performance_profile = enabled;
    }

    pub fn init_connected_frames(&mut self) {
        let doc_arc = self.inner.document();
        let doc = doc_arc.lock().unwrap_or_else(PoisonError::into_inner);
        super::frames::init_connected_frames(&self.host_lock(), &doc);
    }

    pub fn run_frame_tasks(&mut self, max_steps: usize) -> Result<usize, JsError> {
        let host_state = self.host_lock();
        let mut frames = {
            let mut st = host_state.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut st.child_frames)
        };
        let mut ran =
            super::frames::run_frame_tasks(&mut self.inner, &host_state, &mut frames, max_steps)?;
        {
            let mut st = host_state.lock().unwrap_or_else(PoisonError::into_inner);
            let mut restored = std::mem::take(&mut st.child_frames);
            restored.extend(frames);
            st.child_frames = restored;
        }
        while ran < max_steps {
            let queued = self
                .host_lock()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .message_queue
                .pop();
            if queued.is_none() {
                break;
            }
            self.dispatch_simple_event(None, "message", false)?;
            ran = ran.saturating_add(1);
        }
        Ok(ran)
    }

    #[must_use]
    pub fn snapshot_frame_documents(&self) -> Vec<(NodeId, Document, SandboxFlags, String)> {
        let host_state = self.host_lock();
        let st = host_state.lock().unwrap_or_else(PoisonError::into_inner);
        super::frames::snapshot_frame_documents(&st.child_frames)
    }

    pub fn set_frame_document(&mut self, iframe: NodeId, document: Document) -> u32 {
        let child =
            super::frames::make_frame(document, "about:blank".to_owned(), self.sandbox_flags);
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .child_frames
            .insert(iframe, child);
        1
    }

    #[must_use]
    pub fn has_websockets(&self) -> bool {
        !self
            .host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sockets
            .is_empty()
    }

    pub fn poll_websockets(&mut self) -> usize {
        use crate::host::WebSocketEvent;
        use crate::vm::{Value, prop_by_name};

        let batches: Vec<_> = {
            let h = self.host_lock();
            let mut st = h.lock().unwrap_or_else(PoisonError::into_inner);
            let sids: Vec<u32> = st.sockets.keys().copied().collect();
            let mut out = Vec::new();
            for sid in sids {
                let events = st
                    .sockets
                    .get_mut(&sid)
                    .map_or_else(Vec::new, |ws| ws.poll());
                if !events.is_empty()
                    && let Some(&obj) = st.socket_objs.get(&sid)
                {
                    out.push((obj, events));
                }
            }
            out
        };

        let mut count = 0_usize;
        for (obj, events) in batches {
            for ev in events {
                count = count.saturating_add(1);
                let (cb_name, arg) = match ev {
                    WebSocketEvent::Open => {
                        let rk = self.inner.vm.heap.intern("readyState");
                        self.inner.vm.heap.set_prop(obj, rk, Value::Int(1));
                        ("onopen", Value::Obj(self.inner.vm.heap.alloc_object(None)))
                    }
                    WebSocketEvent::Close(code) => {
                        let rk = self.inner.vm.heap.intern("readyState");
                        self.inner.vm.heap.set_prop(obj, rk, Value::Int(3));
                        let eobj = self.inner.vm.heap.alloc_object(None);
                        let ck = self.inner.vm.heap.intern("code");
                        self.inner
                            .vm
                            .heap
                            .set_prop(eobj, ck, Value::Int(i32::from(code)));
                        ("onclose", Value::Obj(eobj))
                    }
                    WebSocketEvent::Message(txt) => {
                        let eobj = self.inner.vm.heap.alloc_object(None);
                        let dk = self.inner.vm.heap.intern("data");
                        let dv = self.inner.vm.heap.intern(&txt);
                        self.inner.vm.heap.set_prop(eobj, dk, Value::Str(dv));
                        ("onmessage", Value::Obj(eobj))
                    }
                    WebSocketEvent::Binary(bytes) => {
                        let ab = self.inner.vm.heap.alloc_bytes(bytes, 0);
                        let eobj = self.inner.vm.heap.alloc_object(None);
                        let dk = self.inner.vm.heap.intern("data");
                        self.inner.vm.heap.set_prop(eobj, dk, Value::Obj(ab));
                        ("onmessage", Value::Obj(eobj))
                    }
                    WebSocketEvent::Error(msg) => {
                        let eobj = self.inner.vm.heap.alloc_object(None);
                        let mk = self.inner.vm.heap.intern("message");
                        let mv = self.inner.vm.heap.intern(&msg);
                        self.inner.vm.heap.set_prop(eobj, mk, Value::Str(mv));
                        ("onerror", Value::Obj(eobj))
                    }
                };
                if let Some(Value::Func(cb)) = prop_by_name(obj, cb_name, &self.inner.vm.heap) {
                    self.inner
                        .vm
                        .call_callback_with_this(cb, Value::Obj(obj), vec![arg]);
                    self.inner.vm.drain_pending_callbacks();
                }
            }
        }
        count
    }

    pub fn run_worker_tasks(&mut self, max_steps: usize) -> Result<usize, JsError> {
        super::workers::run_worker_tasks(
            &mut self.inner,
            self.worker_loader.as_ref(),
            &mut self.workers,
            max_steps,
        )
    }

    pub fn service_worker_navigation(&mut self, url: &str) -> Option<SwNavigationResponse> {
        let sw_url = self
            .host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sw_registrations
            .last()
            .cloned()?;
        super::service_worker::try_navigation(
            &sw_url,
            self.worker_loader.as_ref(),
            url,
            &self.sw_caches,
        )
    }

    pub fn seed_media_metadata(&mut self, node: NodeId, metadata: MediaMetadata) {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .media_store
            .seed_metadata(
                node,
                crate::vm::dom_media::MediaMetadata {
                    current_src: metadata.current_src.clone(),
                    duration: metadata.duration,
                    video_width: metadata.video_width,
                    video_height: metadata.video_height,
                    ready_state: metadata.ready_state,
                    has_audio: metadata.has_audio,
                    has_video: metadata.has_video,
                },
            );
        self.media_metadata.insert(node, metadata);
    }

    #[must_use]
    pub fn media_playback_positions(&self) -> HashMap<NodeId, f64> {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .media_store
            .playback_positions()
    }

    pub fn decode_media(
        &self,
        bytes: &[u8],
        mime: &str,
    ) -> Option<Result<DecodedMediaView, String>> {
        self.media_decode.as_ref().map(|p| p(bytes, mime))
    }

    #[must_use]
    pub fn mse_media(&self) -> MseMediaStore {
        let host_state = self.host_lock();
        let st = host_state.lock().unwrap_or_else(PoisonError::into_inner);
        let mut out = MseMediaStore::default();
        for (node, src) in st.mse_store.entries() {
            out.attach(
                node,
                super::types::MseSourceData {
                    current_src: src.current_src.clone(),
                    duration_secs: src.duration_secs,
                    width: src.width,
                    height: src.height,
                    frames: src
                        .frames
                        .iter()
                        .map(|f| super::types::MediaFrameView {
                            pts_secs: f.pts_secs,
                            width: f.width,
                            height: f.height,
                            rgba: f.rgba.clone(),
                        })
                        .collect(),
                    sample_rate: src.sample_rate,
                    channels: src.channels,
                    pcm: src.pcm.clone(),
                },
            );
        }
        out
    }

    pub fn take_notifications(&mut self) -> Vec<HostNotification> {
        std::mem::take(
            &mut self
                .host_lock()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .notifications,
        )
    }

    pub fn take_pending_scripts(&mut self) -> Vec<PendingScript> {
        std::mem::take(
            &mut self
                .host_lock()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pending_scripts,
        )
    }

    #[must_use]
    pub fn print_requests(&self) -> u32 {
        self.host_lock()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .print_requests
    }
    #[must_use]
    pub fn host_usage(&mut self) -> HostUsage {
        HostUsage {
            listeners: self
                .host_lock()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .listeners
                .values()
                .map(Vec::len)
                .sum(),
            console: self.inner.console_output().len(),
            ..HostUsage::default()
        }
    }
    pub fn collect_garbage(&mut self) {
        self.inner.vm.collect_garbage();
    }
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }
    #[must_use]
    pub fn last_event_error(&self) -> Option<String> {
        self.last_event_error.clone()
    }
    #[must_use]
    pub fn estimated_heap_bytes(&self) -> Option<usize> {
        Some(self.inner.vm.heap.live_object_count() * 64)
    }
}
