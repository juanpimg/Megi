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

    pub fn set_font_provider(&mut self, _provider: FontProvider) {}
    pub fn set_frame_loader(&mut self, _loader: FrameLoader) {}
    pub fn set_worker_loader(&mut self, _loader: WorkerLoader) {}
    pub fn set_media_decode_provider(&mut self, p: MediaDecodeProvider) {
        self.media_decode = Some(p);
    }
    pub fn set_xr_device_adapter(&mut self, _adapter: Arc<dyn XrDeviceAdapter>) {}
    pub fn set_permission_grants(&mut self, grants: Vec<PermissionGrant>) {
        self.permission_grants = grants;
    }
    pub fn set_max_dom_nodes(&mut self, _max: usize) {}
    pub fn set_max_websockets(&mut self, _max: usize) {}
    pub fn set_opaque_origin(&mut self, _opaque: bool) {}
    pub fn set_sandbox_flags(&mut self, _flags: SandboxFlags) {}
    pub fn set_frame_depth(&mut self, _depth: usize) {}
    pub fn set_title(&mut self, _title: impl Into<String>) {}
    pub fn set_active_element(&mut self, _node: Option<NodeId>) {}
    pub fn set_current_script(&mut self, _node: Option<NodeId>) {}
    pub fn set_performance_profile(&mut self, _enabled: bool) {}
    pub fn init_connected_frames(&mut self) {}
    pub fn run_frame_tasks(&mut self, _max_steps: usize) -> Result<usize, JsError> {
        Ok(0)
    }
    pub fn snapshot_frame_documents(&self) -> Vec<(NodeId, Document, SandboxFlags, String)> {
        Vec::new()
    }
    pub fn set_frame_document(&mut self, iframe: NodeId, document: Document) -> u32 {
        self.frame_docs
            .insert(iframe, (document, SandboxFlags::default(), String::new()));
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
        0
    }
    pub fn run_worker_tasks(&mut self, _max_steps: usize) -> Result<usize, JsError> {
        Ok(0)
    }
    pub fn service_worker_navigation(&mut self, _url: &str) -> Option<SwNavigationResponse> {
        None
    }
    pub fn seed_media_metadata(&mut self, node: NodeId, metadata: MediaMetadata) {
        self.media_metadata.insert(node, metadata);
    }
    #[must_use]
    pub fn media_playback_positions(&self) -> HashMap<NodeId, f64> {
        HashMap::new()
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
        self.mse_media.clone()
    }
    pub fn take_notifications(&mut self) -> Vec<HostNotification> {
        std::mem::take(&mut self.notifications)
    }
    pub fn take_pending_scripts(&mut self) -> Vec<PendingScript> {
        std::mem::take(&mut self.pending_scripts)
    }
    #[must_use]
    pub fn print_requests(&self) -> u32 {
        self.print_requests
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
