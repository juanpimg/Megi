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

use megi_core::NodeId;

/// Resolves `url` against `base` (WHATWG URL §4.3). Shared by the host realm
/// and the native VM's fetch bridge so relative URLs resolve identically in
/// both engines: `fetch('data.json')` must use the document's directory, not
/// be passed to the loader as a scheme-less URL.
pub(crate) fn resolve_url_against(base: &str, url: &str) -> String {
    if url.contains("://") || url.starts_with("data:") || url.starts_with("file:") {
        return url.to_owned();
    }
    if url.starts_with('#') {
        let without_hash = base.split('#').next().unwrap_or(base);
        return format!("{without_hash}{url}");
    }
    // #2151: scheme-relative URLs (`//host/path`) inherit the base scheme.
    if let Some(rest) = url.strip_prefix("//") {
        if let Some(scheme) = base.find("://") {
            return format!("{}:{rest}", &base[..scheme]);
        }
        return format!("https:{rest}");
    }
    if let Some(path) = url.strip_prefix('/') {
        if let Some(scheme) = base.find("://") {
            let rest = &base[scheme + 3..];
            let authority = rest.split('/').next().unwrap_or(rest);
            return format!("{}://{authority}/{path}", &base[..scheme]);
        }
        return url.to_owned();
    }
    let (base_without_fragment, _) = base.split_once('#').unwrap_or((base, ""));
    if let Some(query) = url.strip_prefix('?') {
        let path = base_without_fragment
            .split('?')
            .next()
            .unwrap_or(base_without_fragment);
        return format!("{path}?{query}");
    }
    match base_without_fragment.rsplit_once('/') {
        Some((prefix, _)) => format!("{prefix}/{url}"),
        None => format!("{base_without_fragment}/{url}"),
    }
}

// Provider aliases live in [`crate::providers`] as immutable `Arc<dyn Fn…>` closures.
// They are re-exported here so downstream `use crate::host::…` paths keep working;
// the authoritative slot is `HostProviders` in Boa mode or `NativeHostState` in VM mode.
//
// `NativeHostState` reuses these host/provider contract types without Boa or `Rc`/`RefCell`.
// Boa-specific submodules (`context`, `impl_host`, `state`) and `timer_queue` are gated below
// behind `#[cfg(feature = "js")]` so `--features native-vm` stays 100% pure Rust.
//
// Contract invariants:
// - Host state mutations flow through documented host boundaries.
// - Pure-Rust contract types stay unconditionally available for both `js` and `native-vm`.
// - Provider closures use immutable `Arc` handles and never capture `Rc` or TLS globals.
// - Node handles validate against generational `Document::try_node` on every dereference.
// - Test helpers below validate the Boa context bridge when `feature = "js"` is enabled.
pub use crate::providers::{
    ComputedStyleProvider, CookieGetFn, CookieSetFn, FetchProvider, FrameLoader, HistoryProvider,
    LayoutProvider, LocationProvider, MediaProvider, ModuleLoader, ModuleResolver, StorageLoadFn,
    StorageSaveFn, ViewportProvider, WebSocketProvider, WorkerLoader,
};

#[cfg_attr(not(feature = "js"), allow(dead_code))]
mod types;
mod usage;

pub use types::*;
pub use usage::HostUsage;

#[cfg(all(test, feature = "js"))]
mod context_host_tests {
    use super::*;
    use boa_engine::Context;

    /// A standalone host cell installed into a fresh context.
    fn demo_host() -> ContextHost {
        Rc::new(RefCell::new(Host::new(
            Document::new(),
            "about:blank".into(),
        )))
    }

    #[test]
    fn host_is_reachable_from_the_context() {
        let mut context = Context::default();
        install_host(&mut context, demo_host());
        assert!(host_ref(&context).is_ok());
        assert_eq!(host_ref(&context).unwrap().url, "about:blank");
    }

    #[test]
    fn host_cell_and_host_ref_observe_the_same_host() {
        let mut context = Context::default();
        install_host(&mut context, demo_host());
        host_cell(&mut context).unwrap().url = "https://example.com/".to_string();
        assert_eq!(host_ref(&context).unwrap().url, "https://example.com/");
    }

    #[test]
    fn missing_host_returns_a_typed_error() {
        let context = Context::default();
        assert!(host_ref(&context).is_err());
    }
}

#[cfg(feature = "js")]
use megi_core::Document;
#[cfg(feature = "js")]
use std::cell::{Ref, RefCell, RefMut};
#[cfg(feature = "js")]
use std::collections::VecDeque;
#[cfg(feature = "js")]
use std::rc::Rc;
#[cfg(feature = "js")]
use std::time::{Duration, Instant};

#[cfg(feature = "js")]
mod context;
#[cfg(feature = "js")]
mod impl_host;
#[cfg(feature = "js")]
mod intersection_types;
#[cfg(feature = "js")]
mod state;

#[cfg(feature = "js")]
pub(crate) use context::*;
#[cfg(feature = "js")]
pub(crate) use intersection_types::*;
#[cfg(feature = "js")]
pub(crate) use state::*;

#[cfg(all(test, feature = "js"))]
mod storage_and_console_tests {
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

    #[test]
    fn console_drops_oldest_at_cap_in_constant_time() {
        let mut host = Host::new(Document::new(), "about:blank".into());
        for i in 0..MAX_CONSOLE_ENTRIES + 3 {
            host.push_console(ConsoleEntry {
                level: "log".into(),
                message: i.to_string(),
            });
        }
        assert_eq!(host.console.len(), MAX_CONSOLE_ENTRIES);
        assert_eq!(host.console.front().expect("oldest").message, "3");
        assert_eq!(host.console.back().expect("newest").message, "4098");
    }

    #[test]
    fn console_message_caps_bytes_without_splitting_utf8() {
        let mut host = Host::new(Document::new(), "about:blank".into());
        host.push_console(ConsoleEntry {
            level: "log".into(),
            message: "€".repeat(10_000),
        });
        let entry = host.take_console().pop().expect("entry");
        // 8 KiB is not a multiple of the 3 bytes of `€`, so the last code point
        // must be dropped rather than cut in half (#2310).
        assert_eq!(entry.message.len(), 8190);
        assert!(entry.message.chars().all(|character| character == '€'));
    }

    #[test]
    fn console_aggregate_byte_cap_keeps_every_entry() {
        let mut host = Host::new(Document::new(), "about:blank".into());
        for i in 0..MAX_CONSOLE_ENTRIES + 8 {
            host.push_console(ConsoleEntry {
                level: "warn".into(),
                message: format!("{i:04}").repeat(MAX_CONSOLE_MESSAGE_BYTES / 4),
            });
        }
        let total: usize = host
            .console
            .iter()
            .map(|entry| entry.level.len() + entry.message.len())
            .sum();
        assert_eq!(host.console.len(), MAX_CONSOLE_ENTRIES);
        assert!(total <= MAX_CONSOLE_BYTES, "{total} bytes");
        assert_eq!(host.console_bytes, total);
        assert!(host.take_console().len() == MAX_CONSOLE_ENTRIES);
        assert_eq!(host.console_bytes, 0);
    }
}

#[cfg(all(test, feature = "js"))]
mod mutation_observer_index_tests {
    use super::*;
    use megi_core::Namespace;

    #[test]
    fn observer_index_updates_cleans_up_and_preserves_order() {
        let mut doc = Document::new();
        let parent = doc.create_element(Namespace::Html, "div", vec![]);
        let child = doc.create_element(Namespace::Html, "span", vec![]);
        let other = doc.create_element(Namespace::Html, "p", vec![]);
        assert!(doc.append_child(doc.root(), parent));
        assert!(doc.append_child(parent, child));
        assert!(doc.append_child(doc.root(), other));

        let mut host = Host::new(doc, "https://example.com".to_string());
        for slot in 0..3u32 {
            host.observers.push(ObserverRegistration {
                callback_slot: slot,
                object_slot: slot,
                targets: Vec::new(),
                records: Vec::new(),
            });
        }
        host.observe_target(
            0,
            ObserverTarget {
                node: parent,
                child_list: true,
                attributes: true,
                attribute_old_value: false,
                character_data: false,
                subtree: true,
            },
        )
        .expect("observe 0");
        host.observe_target(
            1,
            ObserverTarget {
                node: child,
                child_list: false,
                attributes: true,
                attribute_old_value: true,
                character_data: false,
                subtree: false,
            },
        )
        .expect("observe 1");
        host.observe_target(
            2,
            ObserverTarget {
                node: other,
                child_list: true,
                attributes: true,
                attribute_old_value: true,
                character_data: false,
                subtree: true,
            },
        )
        .expect("observe 2");
        assert_eq!(host.observer_index.len(), 3);

        host.observe_target(
            0,
            ObserverTarget {
                node: child,
                child_list: false,
                attributes: true,
                attribute_old_value: true,
                character_data: false,
                subtree: false,
            },
        )
        .expect("observe 0 child");

        host.record_mutation(MutationRecord {
            kind: MutationKind::Attributes,
            target: child,
            name: Some("data-x".to_string()),
            old_value: Some("before".to_string()),
            added: Vec::new(),
            removed: Vec::new(),
        });
        assert_eq!(host.observers[0].records.len(), 1);
        assert_eq!(
            host.observers[0].records[0].old_value.as_deref(),
            Some("before")
        );
        assert_eq!(host.observers[1].records.len(), 1);
        assert_eq!(
            host.observers[1].records[0].old_value.as_deref(),
            Some("before")
        );
        assert!(host.observers[2].records.is_empty());

        host.observe_target(
            0,
            ObserverTarget {
                node: child,
                child_list: false,
                attributes: true,
                attribute_old_value: false,
                character_data: false,
                subtree: false,
            },
        )
        .expect("re-observe 0 child");
        host.record_mutation(MutationRecord {
            kind: MutationKind::Attributes,
            target: child,
            name: Some("data-x".to_string()),
            old_value: Some("after".to_string()),
            added: Vec::new(),
            removed: Vec::new(),
        });
        assert_eq!(host.observers[0].records.len(), 2);
        assert_eq!(host.observers[0].records[1].old_value, None);
        assert_eq!(
            host.observers[1].records[1].old_value.as_deref(),
            Some("after")
        );

        host.disconnect_observer(0);
        assert!(!host.observer_index.contains_key(&parent));
        assert_eq!(host.observer_index.get(&child).map(Vec::len), Some(1));
        host.disconnect_observer(1);
        assert!(!host.observer_index.contains_key(&child));
        host.disconnect_observer(2);
        assert!(host.observer_index.is_empty());
    }

    #[test]
    fn record_mutation_terminates_on_cyclic_parent_chain() {
        let mut doc = Document::new();
        let a = doc.create_element(Namespace::Html, "div", vec![]);
        let b = doc.create_element(Namespace::Html, "span", vec![]);
        let unrelated = doc.create_element(Namespace::Html, "p", vec![]);
        doc.try_node_mut(a).expect("a").parent = Some(b);
        doc.try_node_mut(b).expect("b").parent = Some(a);

        let mut host = Host::new(doc, "https://example.com".to_string());
        host.observers.push(ObserverRegistration {
            callback_slot: 0,
            object_slot: 0,
            targets: Vec::new(),
            records: Vec::new(),
        });
        host.observe_target(
            0,
            ObserverTarget {
                node: unrelated,
                child_list: true,
                attributes: true,
                attribute_old_value: false,
                character_data: false,
                subtree: true,
            },
        )
        .expect("observe");

        host.record_mutation(MutationRecord {
            kind: MutationKind::ChildList,
            target: b,
            name: None,
            old_value: None,
            added: Vec::new(),
            removed: Vec::new(),
        });
        assert!(host.observers[0].records.is_empty());
    }
}

#[cfg(all(test, feature = "js"))]
mod frame_node_handle_tests {
    use super::*;

    fn fresh_host() -> Host {
        Host::new(Document::new(), "about:blank".into())
    }

    /// `frame_node` wrappers carry an opaque numeric handle; allocation belongs to the host.
    #[test]
    fn next_frame_node_handle_is_monotonic_from_one() {
        let mut host = fresh_host();
        assert_eq!(host.next_frame_node_handle(), 1);
        assert_eq!(host.next_frame_node_handle(), 2);
        assert_eq!(host.next_frame_node_handle(), 3);
    }

    #[test]
    fn next_frame_node_handle_wraps_at_u32_max() {
        let mut host = fresh_host();
        host.frame_node_next_handle = u32::MAX;
        assert_eq!(host.next_frame_node_handle(), u32::MAX);
        assert_eq!(host.next_frame_node_handle(), 0);
        assert_eq!(host.next_frame_node_handle(), 1);
    }

    #[test]
    fn next_frame_node_handle_preserves_js_observed_handles() {
        // The `__megi_frame_node` values JS reads back must match the legacy
        // seed-1 / `wrapping_add(1)` sequence, including the wraparound point.
        let mut host = fresh_host();
        let node = NodeId::from_index(0);
        let observed: Vec<u32> = (0..3)
            .map(|_| {
                let handle = host.next_frame_node_handle();
                host.frame_nodes.insert(handle, node);
                assert_eq!(host.frame_nodes.get(&handle), Some(&node));
                handle
            })
            .collect();
        assert_eq!(observed, [1, 2, 3]);

        host.frame_node_next_handle = u32::MAX - 1;
        let wrapped: Vec<u32> = (0..4).map(|_| host.next_frame_node_handle()).collect();
        assert_eq!(wrapped, [u32::MAX - 1, u32::MAX, 0, 1]);
    }
}

#[cfg(feature = "js")]
mod timer_queue;
#[cfg(feature = "js")]
pub(crate) use timer_queue::*;
mod xr;
pub use xr::*;

#[cfg(test)]
mod resolve_url_tests {
    use super::resolve_url_against;

    #[test]
    fn document_relative_url_uses_the_document_directory() {
        let base = "file:///tmp/fixtures/render/js_fetch_json.html";
        assert_eq!(
            resolve_url_against(base, "fetch_data.json"),
            "file:///tmp/fixtures/render/fetch_data.json"
        );
    }

    #[test]
    fn root_relative_url_uses_the_document_origin() {
        assert_eq!(
            resolve_url_against("https://example.com/a/b.html", "/c.json"),
            "https://example.com/c.json"
        );
    }
}
