use std::sync::Arc;

use megi_core::{Document, NodeId};

use crate::host::{
    FetchRequest, FetchResult, HistoryAction, LayoutRect, LocationAction, StorageKind,
    ViewportInfo, WebSocketTransport,
};

/// Evaluates a CSS media query string (`window.matchMedia`).
pub type MediaProvider = Arc<dyn Fn(&str) -> bool + Send + Sync>;

pub type ViewportProvider = Arc<dyn Fn() -> ViewportInfo + Send + Sync>;

pub type ComputedStyleProvider =
    Arc<dyn Fn(&Document, NodeId) -> Vec<(String, String)> + Send + Sync>;

/// Forwards a History API action to the host.
pub type HistoryProvider = Arc<dyn Fn(HistoryAction) + Send + Sync>;

pub type LocationProvider = Arc<dyn Fn(LocationAction) + Send + Sync>;

pub type FetchProvider =
    Arc<dyn Fn(FetchRequest) -> Result<FetchResult, crate::error::JsError> + Send + Sync>;

/// Creates a WebSocket transport for a URL.
///
/// The transport itself stays boxed: it is owned by one JS handle and needs `&mut self`.
pub type WebSocketProvider =
    Arc<dyn Fn(&str) -> Result<Box<dyn WebSocketTransport>, crate::error::JsError> + Send + Sync>;

/// Loads the source text of a worker script URL.
pub type WorkerLoader = Arc<dyn Fn(&str) -> Result<String, crate::error::JsError> + Send + Sync>;

/// Loads HTML content for an external `<iframe src="...">` (`resolved_url`, `html`).
pub type FrameLoader = Arc<dyn Fn(&str) -> Result<(String, String), String> + Send + Sync>;

pub type LayoutProvider =
    Arc<dyn Fn(&megi_core::Document, NodeId) -> Option<LayoutRect> + Send + Sync>;

/// Resolves an ES module specifier against an importer URL.
pub type ModuleResolver =
    Arc<dyn Fn(&str, &str) -> Result<Option<String>, crate::error::JsError> + Send + Sync>;

/// Loads the source text of an already-resolved module URL.
pub type ModuleLoader = Arc<dyn Fn(&str) -> Result<String, crate::error::JsError> + Send + Sync>;

/// Loads the persisted entries of one Web Storage area.
pub type StorageLoadFn = Arc<dyn Fn(StorageKind) -> Vec<(String, String)> + Send + Sync>;

/// Saves the current entries of one Web Storage area (called after writes).
pub type StorageSaveFn = Arc<dyn Fn(StorageKind, &[(String, String)]) + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontFaceDescriptor {
    pub family: String,

    pub source: String,

    pub weight: String,

    pub style: String,
    /// The `unicode-range` descriptor as inclusive code point ranges; an empty vector
    /// means "not restricted", i.e. the CSS default `U+0-10FFFF`.
    pub unicode_ranges: Vec<(u32, u32)>,
}

/// Font pipeline facts behind `document.fonts` (CSS Font Loading §3–§4).
///
/// Megi's DAG forbids `js` from importing `fonts`/`render`, so the renderer injects this
/// pair of closures through [`crate::JsRuntime::set_font_provider`]. Both are read-only and
/// may re-enter JavaScript, so bindings clone them and drop the host borrow first.
#[derive(Clone)]
pub struct FontProvider {
    /// `@font-face` faces declared by the document, in document order (§4.2). They become
    /// the CSS-connected entries of the document's `FontFaceSet`.
    pub declared: Arc<dyn Fn() -> Vec<FontFaceDescriptor> + Send + Sync>,

    pub available: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

impl Default for FontProvider {
    fn default() -> Self {
        Self {
            declared: Arc::new(Vec::new),
            available: Arc::new(|_| false),
        }
    }
}

/// Reads the `document.cookie` header string for a document URL.
pub type CookieGetFn = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// Writes one `Set-Cookie`-style string for a document URL.
pub type CookieSetFn = Arc<dyn Fn(&str, &str) + Send + Sync>;

#[allow(dead_code)]
#[derive(Default)]
pub(crate) struct HostProviders {
    pub(crate) computed_style: Option<ComputedStyleProvider>,
    pub(crate) media: Option<MediaProvider>,
    pub(crate) viewport: Option<ViewportProvider>,
    pub(crate) history: Option<HistoryProvider>,
    pub(crate) location: Option<LocationProvider>,
    pub(crate) fetch: Option<FetchProvider>,
    pub(crate) websocket: Option<WebSocketProvider>,
    pub(crate) worker_loader: Option<WorkerLoader>,
    pub(crate) frame_loader: Option<FrameLoader>,
    pub(crate) layout: Option<LayoutProvider>,
    pub(crate) module_resolver: Option<ModuleResolver>,
    pub(crate) module_loader: Option<ModuleLoader>,
    pub(crate) storage_load: Option<StorageLoadFn>,
    pub(crate) storage_save: Option<StorageSaveFn>,
    pub(crate) cookie_get: Option<CookieGetFn>,
    pub(crate) cookie_set: Option<CookieSetFn>,
    pub(crate) font: Option<FontProvider>,
}

#[allow(dead_code)]
pub(crate) fn install_providers(context: &mut boa_engine::Context, providers: HostProviders) {
    let _ = context.insert_data(providers);
}

#[allow(dead_code)]
pub(crate) fn providers(context: &boa_engine::Context) -> Option<&HostProviders> {
    context.get_data::<HostProviders>()
}

#[allow(dead_code)]
pub(crate) fn providers_mut(context: &mut boa_engine::Context) -> Option<&mut HostProviders> {
    context.host_defined_mut().get_mut::<HostProviders>()
}
