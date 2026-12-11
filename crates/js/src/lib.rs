//! # Megi JavaScript (`js`) — embedded runtime with minimal DOM bindings
//!
//! Phase 6 (WP-6.1 + base of WP-6.2): an embedded **Boa 0.21** ECMAScript runtime bound to
//! one [`megi_core::Document`], with a small, auditable DOM bridge and anti-DoS budgets.
//!
//! ## What works today
//!
//! - `JsRuntime::eval(script, source_name)` on a persistent realm (globals survive across
//!   calls); the completion value is stringified for diagnostics.
//! - `console.log/info/warn/error` captured into a buffer (`JsRuntime::take_console`).
//! - `window`/`document` globals; `document.write/writeln`, `getElementById`,
//!   `getElementsByTagName`/`ClassName`, `querySelector(All)`, `createElement`,
//!   `createTextNode`, `documentElement`/`body`/`head`, `title`, `URL`.
//! - DOM wrappers for nodes: `tagName`, `id`, `className`, `textContent`, `innerHTML`,
//!   `outerHTML`, `setAttribute`/`getAttribute`/`removeAttribute`/`hasAttribute`,
//!   `appendChild`/`insertBefore`/`removeChild`/`replaceChild`, `children`,
//!   `parentNode`/`firstChild`/`nextSibling`, `style` (common CSS properties) and
//!   `classList` (`add`/`remove`/`contains`/`toggle`/`length`).
//! - Budgets: Boa runtime limits (loop iterations, recursion, VM stack) applied per
//!   `eval`; violations map to [`JsError::Budget`]. No network, filesystem, timers-with-
//!   wall-clock or event APIs are exposed.
//! - **EventTarget (WP-A)**: `addEventListener`/`removeEventListener`/`dispatchEvent` on
//!   nodes, `document` and `window`; `Event`/`CustomEvent` with `preventDefault`,
//!   `stopPropagation` and `stopImmediatePropagation`; capture listeners run
//!   window→document→ancestors→target and bubble listeners target→ancestors→document→
//!   window. Listeners are stored as rooted `JsValue`s in the realm.
//! - **Timers with an injectable clock (WP-A)**: `setTimeout(fn, ms, ...args)`,
//!   `setInterval`, `clearTimeout`/`clearInterval`; the host scheduler orders callbacks by
//!   `(due, insertion id)`. [`JsRuntime::run_tasks`] executes what the real clock made due,
//!   while [`JsRuntime::advance`] / [`JsRuntime::run_until`] move the virtual clock and run
//!   what became due (deterministic tests); [`JsRuntime::pending_timers`] reports the queue.
//!   [`JsRuntime::run_microtasks`] runs Boa promise jobs.
//!
//! ## Rust-facing APIs (block 0, used by the HTML harness)
//!
//! - [`JsRuntime::eval_on_document`] evaluates a script against a **borrowed**
//!   `&mut megi_core::Document` (temporary realm, applies [`Budget`], writes the document back
//!   even when the script fails).
//! - [`JsRuntime::dispatch_simple_event`] dispatches a synthetic DOM event from Rust
//!   (`Some(NodeId)` targets a node and bubbles; `None` targets `window`, useful for
//!   `DOMContentLoaded`/`load`), returning whether the default was not prevented.
//! - [`JsRuntime::dispatch_event`] takes an explicit [`JsEventTarget`] (`Window`,
//!   `Document` or `Node(NodeId)`); `document` is a full EventTarget in JS too
//!   (`document.addEventListener`/`dispatchEvent`).
//! - [`JsRuntime::take_document`] extracts the runtime's document (e.g. after an
//!   instance-level [`JsRuntime::eval`]).
//!
//! ## WP-B: CSSOM and DOM utilities
//!
//! - `element.style` is a `CSSStyleDeclaration`-like object: common camelCase properties
//!   as accessors, plus `cssText` (get/set), `length`, `item(i)`,
//!   `getPropertyValue`/`setProperty`/`removeProperty` for **any** CSS property; it writes
//!   the inline `style` attribute, so it stays coherent with `getAttribute("style")`.
//!   Arbitrary `style.fooBar = ...` assignments are not intercepted (no Proxy): use
//!   `setProperty('foo-bar', value)` (documented limitation).
//! - `window.getComputedStyle(element)` returns a read-only declaration object:
//!   `getPropertyValue`, `item`, `length`, `cssText` and kebab-case data properties. The
//!   host injects the values with [`JsRuntime::set_computed_style_provider`]
//!   (`Box<dyn Fn(&Document, NodeId) -> Vec<(String, String)> + Send + Sync>`); without a
//!   provider it falls back to the element's inline declarations.
//! - `children`/`querySelectorAll`/`getElementsByTagName`/`getElementsByClassName` return
//!   **snapshot** `NodeList` objects (`length`, index access, `item`, `forEach`).
//! - `matches(selector)`, `closest(selector)`, `insertAdjacentHTML(where, html)` and
//!   `insertAdjacentText(where, text)` are available on node wrappers.
//! - **Wrapper identity cache**: one JS object per `(realm, NodeId)`, so
//!   `el === document.getElementById(id)` and `querySelector(...) === el` hold.
//!
//! Limits (audited by the WPT-like `wpt_conformance_r233*` suites; marked as explicit
//! `documented_gap_*` tests so they cannot pass silently):
//!
//! - NodeLists/HTMLCollections are snapshots (not live); `Element.getElementsByTagName`/
//!   `getElementsByClassName` are not exposed (the `Document` variants return snapshots).
//! - `dataset` reads `data-*` attributes but is a snapshot object: writes/deletes do not
//!   reflect back to attributes (use `setAttribute`/`removeAttribute`).
//! - `getAttributeNode`/`removeAttributeNode` are supported for `Attr` objects (plain
//!   `{name, value}` objects, not live NamedNodeMap entries); `a.href`/`img.src` return
//!   the raw attribute, not absolute URLs.
//! - `getComputedStyle` named properties return `""` when absent (matching the spec) and
//!   depend entirely on the injected provider; declarations are read-only
//!   (`setProperty` throws a `TypeError`).
//! - Hierarchy violations (e.g. `appendChild(self)`) throw a `TypeError` instead of the
//!   spec `HierarchyRequestError` `DOMException`.
//!
//! ## Browser APIs (R95)
//!
//! - `window.matchMedia(query)` returns a `MediaQueryList` (`media`, `matches`) evaluated
//!   through [`JsRuntime::set_media_provider`] (`Box<dyn Fn(&str) -> bool + Send + Sync>`);
//!   `addListener`/`addEventListener` are accepted no-ops (no automatic `change` events).
//! - `window.innerWidth/innerHeight/devicePixelRatio` come from
//!   [`JsRuntime::set_viewport_provider`] (`Box<dyn Fn() -> ViewportInfo + Send + Sync>`,
//!   default 1280×720 @ DPR 1). `scrollTo`/`scrollBy` update host scroll offsets exposed
//!   as `pageXOffset/pageYOffset`; Rust reads them with [`JsRuntime::scroll_position`].
//! - `requestAnimationFrame(cb)`/`cancelAnimationFrame(id)` queue callbacks on the host
//!   scheduler 16 ms ahead of the **injected clock**; callbacks receive the virtual
//!   timestamp and [`JsRuntime::pending_animation_frames`] reports the queue.
//! - `document.onerror`/`window.onerror` run for uncaught exceptions in `eval`, timer
//!   callbacks and microtasks with `(message, source, lineno, colno, error)` and the error
//!   is also recorded in the console capture (`source` is `<timer>`/`<microtask>` for host
//!   callbacks). Other uncaught errors keep returning [`JsError`] from the host call.
//! - `document.readyState` starts at `loading`; the host sets it with
//!   [`JsRuntime::set_ready_state`]. `console.assert/debug/table` (and `dir`) map to the
//!   console capture levels.
//! - `window.getComputedStyle` provider format: `Vec<(String, String)>` with kebab-case CSS
//!   property names; it should cover color, background-color, font-size/family/weight/
//!   style, width/height, margin*/padding*, display, position, text-align, line-height,
//!   border-*-width/color/style and opacity (see the crate tests).
//!
//! ## Advanced events (R77)
//!
//! - `event.currentTarget` is the wrapper of the node/document/window currently visited in
//!   the capture or bubble leg (and `this` inside listeners matches it); `event.eventPhase`
//!   is 1/2/3 for capture/target/bubble and both reset to `null`/0 after dispatch.
//!   `event.target` stays the original target.
//! - `addEventListener(type, fn, { capture, once, passive })`: `once` listeners are removed
//!   after the first delivery; `passive` listeners cannot cancel the default action
//!   (`preventDefault` is ignored). `removeEventListener` now matches callback identity
//!   (and the optional capture flag). `signal`/`AbortSignal` is not supported.
//! - Inline handler properties `onclick`, `onload` and `onerror` exist on elements,
//!   `document` and `window`: assigning a function registers it (called with
//!   `this === element` and the event), assigning `null` removes it; the getter returns the
//!   current function (or `null`). Returning `false` does not cancel the default action
//!   (documented limitation; call `event.preventDefault()` instead).
//! - `document.close()` is a documented no-op (parsing is host-driven).
//! - `JsRuntime::estimated_heap_bytes()` returns a **rough** estimate of host-side memory
//!   (DOM nodes, wrapper tables, listeners, timers, console capture, strings); Boa 0.21 does
//!   not expose JS-heap statistics, which is a documented limitation.
//! - Dispatch robustness: `dispatchEvent` rejects non-`Event` arguments with a `TypeError`;
//!   ordinary exceptions thrown by listeners are reported to the console capture
//!   (`take_console`) and via `JsRuntime::last_event_error()` without interrupting the
//!   remaining listeners; budget errors (infinite loops) still abort the dispatch with
//!   [`JsError::Budget`].
//!
//! ## Host bridge
//!
//! There is no thread-local "current host". Each [`JsRuntime`] installs its shared
//! host cell in the Boa `Context`'s `HostDefined` data at construction; every native
//! binding borrows it from the `Context` it receives. Nested iframe/worker realms
//! therefore always resolve their own document/providers, even while a parent realm
//! is suspended inside a bridged call. The host cell is the only owner of that state.
//!
//! ## Feature layout
//!
//! The `native-vm` feature (default) provides the safe-Rust native runtime. The
//! `js` feature is a no-op compatibility flag kept for downstream crates that
//! still name it. With `--no-default-features` the crate compiles as a stub:
//! [`JsRuntime::new`] returns [`JsError::FeatureDisabled`] and the DOM bridge
//! is not compiled, which keeps the rest of the workspace buildable without
//! the JS engine.

#![forbid(unsafe_code)]

//! ## Round 24 browser APIs
//!
//! - `history.pushState/replaceState/back/forward/go` call an injectable
//!   `HistoryProvider`; without one they are a documented no-op. `history.length`/
//!   `state` reflect the latest push/replace.
//! - `location.href/pathname/search/hash/origin/protocol/host` derive from the
//!   document URL; `assign`/`replace`/`reload` call a `LocationProvider` and the host
//!   can dispatch `hashchange`/`popstate` via `dispatch_event`.
//! - `localStorage`/`sessionStorage`: per-realm maps, full Storage API, 1 MiB cap per
//!   realm (`QuotaExceededError`), optional `StorageProvider` persistence.
//! - `MutationObserver`: childList/attributes/characterData + subtree, disconnect,
//!   takeRecords; records are delivered when `run_microtasks` drains microtasks (in
//!   `render`, call it before the final re-render). `requestIdleCallback` is not
//!   implemented.
//!
//!
//! ## ES modules (Round 25)
//!
//! - `JsRuntime::eval_module(source, source_name, base_url, budget)` evaluates a module
//!   graph in the shared realm using an injected **resolver** (`specifier + importer URL →
//!   URL`) and **loader** (`URL → source text`); `js` never performs I/O.
//! - Subset: default/named/namespace/side-effect imports, `export
//!   const/let/var/function/class`, `export default`, `export { a as b }` and
//!   `import.meta.url`. Imports/exports must start their line; no dynamic `import()`, no
//!   top-level await, no re-exports (`export ... from`).
//! - Topological dependency order; **cycles are rejected** with
//!   `JsError::ModuleCycle`; missing modules/exports and malformed modules return typed
//!   errors (`ModuleNotFound`/`ModuleExport`/`ModuleSyntax`). `ModuleOutcome` exposes the
//!   entry URL and stringified exports. The host supplies all module text (docs/FUZZING).
//! - **Cycle semantics (#1372):** this is a deliberate gap of the line-based synchronous
//!   evaluator, which snapshots bindings in topological order. Use
//!   [`JsRuntime::eval_module_async`] (native Boa modules with live bindings) when the graph
//!   may contain cycles; both paths are covered by tests in `crates/js/tests`.
//! ## Round 27 DOM/JS gap APIs
//!
//! Implemented: `URL`/`URLSearchParams` subset (parse/install base, append/delete/get/
//! getAll/has/set/toString/forEach; no relative URL state sync), `dataset` (read-only
//! camelCase view of `data-*`; writes are not proxied), `innerText` (documented
//! `textContent` approximation), `attributes` NamedNodeMap (`length`/`item`/
//! `getNamedItem`/`removeNamedItem`), `normalize()`, `compareDocumentPosition` bits +
//! `Node` constants, `focus()`/`blur()` with `document.activeElement` (no focus/blur
//! event dispatch yet), `scrollIntoView()` no-op, `queueMicrotask`, deterministic
//! `requestIdleCallback`/`cancelIdleCallback` (timer with `timeRemaining()=50`),
//! `MouseEvent`/`PointerEvent` with `relatedTarget`/`pointerId`, `atob`/`btoa`,
//! `structuredClone` subset (plain objects/arrays/Date/Map/Set; no cycles/transferables).
//!
//! Remaining gaps (documented): `crypto.getRandomValues` (deliberately no real randomness),
//! `innerText` block layout, `Range`, `URLSearchParams` relative-state sync and live `NodeList`.
//! `fetch`, `XMLHttpRequest` (with `upload`, `getAllResponseHeaders`, sync-mode rejection),
//! `WebSocket`, and `getBoundingClientRect`/`offsetWidth`/`offsetHeight` (via the injected
//! layout provider) are implemented; their limitations are documented in their modules.
//!
#[cfg(feature = "native-vm")]
pub mod canvas;
pub mod error;
#[cfg(feature = "native-vm")]
pub mod host;
pub mod import_map;
#[cfg(feature = "native-js")]
pub mod native;
#[cfg(feature = "native-js")]
pub mod native_host;
#[cfg(feature = "native-vm")]
mod native_vm_runtime;
#[cfg(feature = "native-vm")]
pub mod providers;
#[cfg(feature = "native-js")]
pub(crate) mod runtime_native_host;
pub mod vm;

pub use error::JsError;

#[cfg(feature = "native-vm")]
mod script_source_cache;

/// Result of evaluating an ES module graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleOutcome {
    /// Resolved URL of the entry module.
    pub url: String,
    /// Exported bindings of the entry module (name → stringified value).
    pub exports: Vec<(String, String)>,
}
#[cfg(feature = "native-vm")]
pub use host::ConsoleEntry;
#[cfg(feature = "native-vm")]
pub use host::{
    CookieProvider, HostUsage, SandboxFlags, ViewportInfo, XrDeviceAdapter, XrFrameData, XrPose,
    XrSessionMode, XrViewSpec,
};
pub use import_map::ImportMap;
#[cfg(feature = "native-vm")]
pub use providers::{
    ComputedStyleProvider, CookieGetFn, CookieSetFn, FetchProvider, FontFaceDescriptor,
    FontProvider, FrameLoader, HistoryProvider, LayoutProvider, LocationProvider, MediaProvider,
    ModuleLoader, ModuleResolver, StorageLoadFn, StorageSaveFn, ViewportProvider,
    WebSocketProvider, WorkerLoader,
};
/// The Boa-free runtime runs every script natively: no engine allowlist (#1189).
#[cfg(feature = "native-vm")]
pub fn script_runs_natively(_script: &str, _source_name: &str) -> bool {
    true
}
#[cfg(feature = "native-vm")]
pub use script_source_cache::{
    DEFAULT_SOURCE_CACHE_BYTES, DEFAULT_SOURCE_CACHE_ENTRIES, ScriptSourceCache,
};

#[cfg(feature = "native-vm")]
pub use native_vm_runtime::{
    Budget, DecodedMediaView, JsEventTarget, JsRuntime, JsUiEventKind, MediaDecodeProvider,
    MediaFrameView, ModuleAsyncBudget, ModuleAsyncOutcome, MseMediaStore, MseSourceData,
    SwNavigationResponse, set_external_media_codecs,
};

/// Compatibility module matching the former Boa `runtime::` paths under `native-vm`.
#[cfg(feature = "native-vm")]
pub mod runtime {
    pub use crate::native_vm_runtime::{Budget, JsRuntime, MediaMetadata, ModuleAsyncBudget};
}

/// Event types module matching the former `crate::events::` paths under `native-vm`.
#[cfg(feature = "native-vm")]
pub mod events {
    pub use crate::native_vm_runtime::{JsEventTarget, JsUiEventKind};
}

/// Minimal stand-in types so the stub API keeps the same signatures without an engine.
#[cfg(not(feature = "native-vm"))]
pub mod runtime {
    /// Stub budget (no engine to configure).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Budget;
}

#[cfg(not(feature = "native-vm"))]
pub mod host {
    /// Stub module resolver type (never called in the feature-less build).
    pub type ModuleResolver =
        Box<dyn Fn(&str, &str) -> Result<Option<String>, crate::JsError> + Send + Sync>;
    /// Stub module loader type (never called in the feature-less build).
    pub type ModuleLoader = Box<dyn Fn(&str) -> Result<String, crate::JsError> + Send + Sync>;

    /// Mirrors `host::types::SandboxFlags` (which only exists with
    /// `native-vm`): the always-compiled `vm` frame bridge names the type
    /// and parses iframe sandbox attributes through it.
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
        /// Mirrors `host::types::SandboxFlags::from_attribute`: when the
        /// `sandbox` attribute is present (even empty), all capabilities
        /// start disabled and must be explicitly re-enabled by tokens.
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

    /// Mirrors `host::types::origin_for_url`: the serialized origin
    /// (`"scheme://host[:port]"` or `"null"` when opaque/non-network).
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
            if (lower_scheme == "http" && port == "80")
                || (lower_scheme == "https" && port == "443")
            {
                host.to_ascii_lowercase()
            } else {
                format!("{}:{}", host.to_ascii_lowercase(), port)
            }
        } else {
            authority.to_ascii_lowercase()
        };
        format!("{lower_scheme}://{normalized}")
    }
}

/// Stub runtime used when the crate is built without `native-vm`.
#[cfg(not(feature = "native-vm"))]
#[derive(Debug, Default)]
pub struct JsRuntime;

#[cfg(not(feature = "native-vm"))]
impl JsRuntime {
    /// Always fails: the engine was compiled out with `--no-default-features`.
    pub fn new() -> Result<Self, JsError> {
        Err(JsError::FeatureDisabled)
    }

    /// Always fails: the engine was compiled out.
    pub fn eval(&mut self, _script: &str, _source_name: &str) -> Result<String, JsError> {
        Err(JsError::FeatureDisabled)
    }

    /// Always fails: ES modules are compiled out with `--no-default-features`.
    pub fn eval_module(
        &mut self,
        _source: &str,
        _source_name: &str,
        _base_url: &str,
        _budget: &crate::runtime::Budget,
    ) -> Result<crate::ModuleOutcome, JsError> {
        Err(JsError::FeatureDisabled)
    }

    /// Accepted as a no-op in the feature-less stub.
    pub fn set_module_resolver(&mut self, _resolver: crate::host::ModuleResolver) {}

    /// Accepted as a no-op in the feature-less stub.
    pub fn set_module_loader(&mut self, _loader: crate::host::ModuleLoader) {}

    /// Accepted as a no-op in the feature-less stub.
    pub fn set_allow_eval(&self, _allow: bool) {}

    /// Always fails: import maps are compiled out with `--no-default-features`.
    pub fn set_import_map_json(&mut self, _source: &str) -> Result<(), JsError> {
        Err(JsError::FeatureDisabled)
    }

    /// Always fails: top-level await is not supported by the synchronous evaluator.
    pub fn eval_module_async(
        &mut self,
        _source: &str,
        _source_name: &str,
        _base_url: &str,
        _budget: &crate::runtime::Budget,
    ) -> Result<crate::ModuleOutcome, JsError> {
        Err(JsError::FeatureDisabled)
    }
}
