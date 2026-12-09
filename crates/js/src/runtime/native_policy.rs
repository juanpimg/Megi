//! Which scripts the native engine may evaluate (#1189).
//!
//! The native realm implements a subset of the host bridges, and it does not
//! share globals with the Boa realm: a script that runs natively and a script
//! that runs on Boa cannot see each other's bindings. The engine choice is
//! therefore a document-level decision: callers pre-scan every script with
//! [`script_runs_natively`] and opt in through
//! [`JsRuntime::set_allow_native_engine`](crate::JsRuntime::set_allow_native_engine)
//! only when all of them pass. The first script that does not pass latches the
//! runtime back to Boa permanently.

/// Host globals whose native bindings are still partial (#1189). A script that
/// mentions any of them is evaluated on Boa so the production bar (AGENTS.md §0)
/// keeps holding while the native realm is filled in. Pure ECMAScript is the
// migration beachhead: it needs no host bridge and runs natively today.
const BOA_ONLY_TOKENS: &[&str] = &[
    // The native realm can build DOM nodes and dispatch window/document
    // events, but real-site documents still surface gaps (element class
    // reflection in the corpus), so documents using these globals stay on Boa
    // until the bridge is complete (#1189).
    // The native realm can build DOM nodes and dispatch window/document
    // events, but real-site documents still surface gaps (element class
    // reflection in the corpus), so documents using these globals stay on Boa
    // until the bridge is complete (#1189).
    "location",
    "history",
    "fetch",
    "WebSocket",
    "XMLHttpRequest",
    "postMessage",
    "dispatchEvent",
    "MutationObserver",
    "getComputedStyle",
    "customElements",
    "requestAnimationFrame",
    "cancelAnimationFrame",
    "MediaSource",
    "createObjectURL",
    "Worker",
    "setInterval",
    "navigator",
    "screen",
    "alert",
    "confirm",
    "prompt",
    "onmessage",
    "readyState",
    "devicePixelRatio",
    "innerWidth",
    "innerHeight",
    "pageXOffset",
    "pageYOffset",
    "scrollTo",
    "scrollBy",
    "getContext",
    "compareDocumentPosition",
    "addListener",
    "removeListener",
    "animationstart",
    "animationend",
    "animationiteration",
    "transitionrun",
    "transitionstart",
    "transitionend",
    "while (true)",
    "Image",
    "Audio",
    "FileReader",
    "FormData",
    "Headers",
    "Request",
    "Response",
    "EventTarget",
    "IntersectionObserver",
    "ResizeObserver",
    "requestIdleCallback",
    "DOMParser",
    "XMLSerializer",
    "Range",
    "getSelection",
    "CSS",
    "WebAssembly",
    "DOMException",
    "FontFace",
    "Intl",
    "URLSearchParams",
    "CSSStyleSheet",
    "Notification",
    "ShadowRoot",
    "WebGLRenderingContext",
    "NodeFilter",
    "Document",
    "HTMLMediaElement",
    "AbortSignal",
    "toLocaleTimeString",
    "toLocaleDateString",
    "Proxy",
    "Reflect",
    "Symbol",
    "WeakMap",
    "WeakSet",
    "yield",
    "defineProperties",
    "Object.freeze",
    "Object.seal",
    // Advanced ECMAScript semantics still incomplete in the native realm (#1189).
    "reportError",
    "open(",
    "close(",
    "focus(",
    "blur(",
    "print(",
];

/// Whether the native engine can run `script` on its own (#1189).
///
/// A document should opt into the native engine only when every one of its
/// scripts passes this check; see the module documentation.
pub fn script_runs_natively(script: &str, source_name: &str) -> bool {
    !source_name.contains("native-event")
        && !BOA_ONLY_TOKENS.iter().any(|token| script.contains(token))
}

/// Crate-internal alias used by the runtime when it picks an engine.
pub(crate) fn native_compatible(script: &str, source_name: &str) -> bool {
    script_runs_natively(script, source_name)
}
