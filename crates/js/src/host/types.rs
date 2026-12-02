use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleEntry {
    pub level: String,

    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TargetKey {
    Node(u32),
    Window,
    Document,
    /// A plain `EventTarget` instance (or a subclass of one) outside the node tree.
    /// `u64` is the instance's realm-local id (`__megi_target_id`), used to reach the
    /// object back through `__megi_target_objects` (DOM §2.6: every `EventTarget`
    /// supports listeners, not just nodes and windows).
    Object(u64),
}

#[derive(Clone, Debug)]
pub(crate) struct Listener {
    pub target: TargetKey,
    pub event_type: String,
    pub capture: bool,
    pub once: bool,
    pub passive: bool,
    pub slot: u32,

    pub signal_id: Option<u32>,
}

#[derive(Clone, Debug)]
pub(crate) struct InlineHandler {
    pub target: TargetKey,
    pub event_type: String,
    pub slot: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DispatchState {
    pub prevent_default: bool,
    pub stop_propagation: bool,
    pub stop_immediate: bool,

    pub passive: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct TimerEntry {
    pub id: u64,
    pub due_ms: u64,
    pub interval_ms: Option<u64>,

    pub animation: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportInfo {
    /// Viewport width in CSS pixels (`window.innerWidth`).
    pub width: u32,
    /// Viewport height in CSS pixels (`window.innerHeight`).
    pub height: u32,

    pub device_pixel_ratio: f64,

    pub scroll_x: f64,

    pub scroll_y: f64,
}

impl Default for ViewportInfo {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            device_pixel_ratio: 1.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
        }
    }
}

/// History API action forwarded to the host provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryAction {
    /// `history.pushState(state, title, url)` (state is JSON; url already resolved).
    Push {
        state: String,
        url: Option<String>,
    },

    Replace {
        state: String,
        url: Option<String>,
    },

    Back,

    Forward,

    Go(i64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocationAction {
    Assign(String),
    Replace(String),
    Reload,
}

/// Which Web Storage area an operation refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageKind {
    Local,
    Session,
}

/// Viewport-space rectangle (CSS pixels) for one DOM node, as supplied by the host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutRect {
    pub border_box: (f32, f32, f32, f32),

    pub content_box: (f32, f32, f32, f32),
}

#[derive(Clone, Debug)]
pub struct FetchRequest {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub redirect: Option<String>,
}

#[derive(Clone, Debug)]
pub struct FetchResult {
    pub status: u16,
    pub status_text: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebSocketEvent {
    Open,

    Message(String),

    Binary(Vec<u8>),

    Close(u16),

    Error(String),
}

pub const MAX_WEBSOCKETS: usize = 16;

pub trait WebSocketTransport: Send {
    fn send(&mut self, text: &str) -> Result<(), crate::error::JsError>;
    /// Sends a binary message (WHATWG WebSockets §9.3 / RFC 6455 §5.6).
    fn send_binary(&mut self, bytes: &[u8]) -> Result<(), crate::error::JsError> {
        let _ = bytes;
        Err(crate::error::JsError::Runtime(
            "WebSocket binary send is not supported by this transport".to_owned(),
        ))
    }
    fn poll(&mut self) -> Vec<WebSocketEvent>;
    fn close(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SandboxFlags {
    pub allow_scripts: bool,
    pub allow_same_origin: bool,
    pub allow_forms: bool,
    pub allow_popups: bool,
    pub allow_top_navigation: bool,
}

impl Default for SandboxFlags {
    fn default() -> Self {
        Self {
            allow_scripts: true,
            allow_same_origin: true,
            allow_forms: true,
            allow_popups: true,
            allow_top_navigation: true,
        }
    }
}

impl SandboxFlags {
    pub fn from_attribute(tokens: &str) -> Self {
        let mut flags = Self {
            allow_scripts: false,
            allow_same_origin: false,
            allow_forms: false,
            allow_popups: false,
            allow_top_navigation: false,
        };
        for token in tokens.split_ascii_whitespace() {
            if token.eq_ignore_ascii_case("allow-scripts") {
                flags.allow_scripts = true;
            } else if token.eq_ignore_ascii_case("allow-same-origin") {
                flags.allow_same_origin = true;
            } else if token.eq_ignore_ascii_case("allow-forms") {
                flags.allow_forms = true;
            } else if token.eq_ignore_ascii_case("allow-popups") {
                flags.allow_popups = true;
            } else if token.eq_ignore_ascii_case("allow-top-navigation")
                || token.eq_ignore_ascii_case("allow-top-navigation-by-user-activation")
            {
                flags.allow_top_navigation = true;
            }
        }
        flags
    }
}

pub fn origin_for_url(url: &str, opaque: bool) -> String {
    if opaque {
        return "null".to_string();
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return "null".to_string();
    };
    let lower_scheme = scheme.to_ascii_lowercase();
    if !matches!(lower_scheme.as_str(), "http" | "https") {
        return "null".to_string();
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return "null".to_string();
    }
    let normalized = if let Some((host, port)) = authority.rsplit_once(':')
        && !authority.ends_with(']')
    {
        if (lower_scheme == "http" && port == "80") || (lower_scheme == "https" && port == "443") {
            host.to_ascii_lowercase()
        } else {
            format!("{}:{}", host.to_ascii_lowercase(), port)
        }
    } else {
        authority.to_ascii_lowercase()
    };
    format!("{lower_scheme}://{normalized}")
}

pub fn is_same_origin_url(parent_url: &str, child_url: &str, opaque: bool) -> bool {
    if opaque {
        return false;
    }
    if child_url == "about:blank" || child_url.is_empty() {
        return true;
    }
    let parent_scheme = parent_url
        .split_once("://")
        .map(|(s, _)| s.to_ascii_lowercase());
    let child_scheme = child_url
        .split_once("://")
        .map(|(s, _)| s.to_ascii_lowercase());
    match (parent_scheme.as_deref(), child_scheme.as_deref()) {
        (Some("file"), Some("file")) => true,
        (Some("http" | "https"), Some("http" | "https")) => {
            origin_for_url(parent_url, false) == origin_for_url(child_url, false)
        }
        _ => parent_url == child_url,
    }
}

pub struct StorageProvider {
    pub load: StorageLoadFn,
    pub save: StorageSaveFn,
}

pub struct CookieProvider {
    pub get: CookieGetFn,
    pub set: CookieSetFn,
}

/// A `<script>` element that a script inserted into the document and that the host still
/// has to prepare and run.
///
/// WHATWG HTML §4.12.1: the parser executes the scripts it creates, but a script-created
/// `<script>` is only run through the "prepare the script element" algorithm, which needs
/// the element to be connected and not already started. The network lives outside this
/// crate, so the runtime records the request and the host drains it after the current turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingScript {
    pub node: megi_core::NodeId,
    /// `src` attribute exactly as written (`None` for an inline script); the host resolves it
    /// against the document URL, which owns URL parsing here.
    pub src: Option<String>,

    pub text: String,
    /// `type="module"` (WHATWG HTML §8.1.3.1: an ES module graph root).
    pub is_module: bool,
    /// `crossorigin` attribute, forwarded to the fetch (WHATWG HTML §4.12.1).
    pub integrity: Option<String>,
}

pub(crate) const MAX_OBSERVERS: usize = 1024;

pub(crate) const MAX_OBSERVER_TARGETS: usize = 1024;

pub(crate) const MAX_OBSERVER_RECORDS: usize = 4096;

#[derive(Clone, Debug)]
pub(crate) struct MutationRecord {
    pub kind: MutationKind,
    pub target: NodeId,
    pub name: Option<String>,
    pub old_value: Option<String>,
    /// WHATWG DOM §4.3 `addedNodes`: nodes inserted by a `childList` mutation.
    pub added: Vec<NodeId>,
    /// WHATWG DOM §4.3 `removedNodes`: nodes removed by a `childList` mutation.
    pub removed: Vec<NodeId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MutationKind {
    ChildList,
    Attributes,
    CharacterData,
}

#[derive(Clone, Debug)]
pub(crate) struct ObserverRegistration {
    pub callback_slot: u32,
    pub object_slot: u32,
    pub targets: Vec<ObserverTarget>,
    pub records: Vec<MutationRecord>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ObserverTarget {
    pub node: NodeId,
    pub child_list: bool,
    pub attributes: bool,
    pub attribute_old_value: bool,
    pub character_data: bool,
    pub subtree: bool,
}

impl ObserverTarget {
    pub(crate) fn matches_kind(self, kind: MutationKind) -> bool {
        match kind {
            MutationKind::ChildList => self.child_list,
            MutationKind::Attributes => self.attributes,
            MutationKind::CharacterData => self.character_data,
        }
    }
}

/// Insertion-order-preserving key-value map for Web Storage (`localStorage`/`sessionStorage`)
/// so `storage.key(index)` is deterministic (#571).
#[derive(Clone, Debug, Default)]
pub struct StorageMap {
    values: HashMap<String, String>,

    order: Vec<String>,
}

impl StorageMap {
    pub fn get(&self, key: &str) -> Option<&String> {
        self.values.get(key)
    }

    pub fn insert(&mut self, key: String, value: String) -> Option<String> {
        if let Some(existing) = self.values.get_mut(&key) {
            return Some(std::mem::replace(existing, value));
        }
        self.order.push(key.clone());
        self.values.insert(key, value)
    }

    pub fn remove(&mut self, key: &str) -> Option<String> {
        let value = self.values.remove(key)?;
        if let Some(pos) = self.order.iter().position(|existing| existing == key) {
            self.order.remove(pos);
        }
        Some(value)
    }

    pub fn clear(&mut self) {
        self.values.clear();
        self.order.clear();
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.order.iter()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &String)> {
        self.order.iter().map(|key| (key, &self.values[key]))
    }
}

impl FromIterator<(String, String)> for StorageMap {
    fn from_iter<T: IntoIterator<Item = (String, String)>>(iter: T) -> Self {
        let mut map = Self::default();
        for (k, v) in iter {
            map.insert(k, v);
        }
        map
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostNotification {
    pub title: String,
    pub body: String,
    pub tag: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionGrant {
    pub name: String,
    pub state: String,
}

pub const MAX_CONSOLE_ENTRIES: usize = 4096;

/// Maximum UTF-8 bytes kept for a single captured console message (#2310).
pub const MAX_CONSOLE_MESSAGE_BYTES: usize = 8 * 1024;

/// Maximum UTF-8 bytes kept across the whole captured console buffer (#2310).
pub const MAX_CONSOLE_BYTES: usize = 1024 * 1024;

/// Cuts `text` to at most `limit` bytes without splitting a UTF-8 code point.
/// Returns the number of bytes removed.
pub(crate) fn truncate_utf8(text: &mut String, limit: usize) -> usize {
    if text.len() <= limit {
        return 0;
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let removed = text.len() - end;
    text.truncate(end);
    removed
}
