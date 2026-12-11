//! Host state shared between the Rust runtime and the Boa native callbacks.
//!
//! The bridge is deliberately small and auditable:
//!
//! - **One realm per runtime/document.** [`crate::JsRuntime`] owns a [`megi_core::Document`] and a
//!   Boa `Context`; a script mutates the document through native functions.
//! - **Side table `NodeId` ↔ JS handle.** JS wrappers carry a numeric handle (index into
//!   the host side table); the actual generation-checked [`NodeId`] stays in Rust. Every access
//!   revalidates it with [`megi_core::Document::try_node`], so stale/removed nodes raise a typed
//!   JS error instead of panicking (handles are never dereferenced blindly).
//! - **Context-installed host.** Boa native functions are plain `fn` pointers (no
//!   captures); the shared host cell is installed in the `Context`'s `HostDefined` data
//!   at construction. Every native function borrows it from the `Context` it receives,
//!   so a nested realm (iframe/worker) always reaches its own host without thread-local
//!   state. Tests run in parallel threads with independent runtimes.
//!
//! Limits documented for consumers: the side table keeps one entry per distinct node
//! handle ever exposed to JS (bounded by the DOM arena plus removed nodes until wrappers
//! are collected; a generational arena keeps the raw ids distinct). No network/FS APIs are
//! exposed to scripts.

use std::collections::HashMap;

// Provider aliases live in [`crate::providers`] as immutable `Arc<dyn Fn…>` closures.
// They are re-exported here so downstream `use crate::host::…` paths keep working;
// the authoritative slot is `HostProviders` in Boa mode or `NativeHostState` in VM mode.
//
// `NativeHostState` reuses these host/provider contract types without `Rc`/`RefCell`.
// The former Boa-specific submodules were deleted with the Boa engine; the native
// VM host state lives in `crate::vm::dom_host_state`.
//
// Contract invariants:
// - Host state mutations flow through documented host boundaries.
// - Pure-Rust contract types stay unconditionally available for both `js` and `native-vm`.
// - Provider closures use immutable `Arc` handles and never capture `Rc` or TLS globals.
// - Node handles validate against generational `Document::try_node` on every dereference.
pub use crate::providers::{
    ComputedStyleProvider, CookieGetFn, CookieSetFn, FetchProvider, FrameLoader, HistoryProvider,
    LayoutProvider, LocationProvider, MediaProvider, ModuleLoader, ModuleResolver, StorageLoadFn,
    StorageSaveFn, ViewportProvider, WebSocketProvider, WorkerLoader,
};

#[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
mod types;
mod usage;

pub use types::*;
pub use usage::HostUsage;

#[cfg(all(test, feature = "native-vm"))]
mod storage_tests {
    use super::*;

    #[test]
    fn storage_map_keeps_insertion_order_with_hash_lookup() {
        let mut map = StorageMap::default();
        assert_eq!(map.insert("b".into(), "1".into()), None);
        assert_eq!(map.insert("a".into(), "2".into()), None);
        assert_eq!(map.insert("b".into(), "3".into()), Some("1".into()));
        assert_eq!(
            map.keys().map(String::as_str).collect::<Vec<_>>(),
            ["b", "a"]
        );
        assert_eq!(map.get("a").map(String::as_str), Some("2"));
        assert_eq!(map.remove("b").as_deref(), Some("3"));
        assert_eq!(map.keys().map(String::as_str).collect::<Vec<_>>(), ["a"]);
        assert_eq!(map.iter().count(), 1);
    }
}

mod xr;
pub use xr::*;

mod url_resolve;
pub(crate) use url_resolve::resolve_url_against;
