//! M4#6: end-to-end WebAssembly fixture rendered through `render_url`.
//!
//! Spec: W3C WebAssembly Core 1.0 + WebAssembly JS Interface.

#![cfg(feature = "js")]

use megi_render::{RenderOptions, ScriptingMode, Viewport, render_url};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/render/wasm_min.html"
);

#[test]
fn wasm_min_renders_exported_answer_deterministically() {
    let path = std::fs::canonicalize(FIXTURE).expect("canonical wasm_min.html path");
    let url = format!("file://{}", path.display());
    let viewport = Viewport::new(400, 200).expect("viewport");

    let first = render_url(
        &url,
        &RenderOptions {
            viewport,
            no_network: true,
            ..RenderOptions::default()
        },
    )
    .expect("first wasm_min render");

    assert_eq!(
        first.stats.console_errors, 0,
        "wasm_min must execute without JS errors: warnings={:?} console={:?}",
        first.stats.warnings, first.stats.console
    );
    assert!(
        first
            .stats
            .console
            .iter()
            .any(|line| line.message.contains("WASM=42")),
        "expected WebAssembly output WASM=42 in console, got {:?}",
        first.stats.console
    );

    let second = render_url(
        &url,
        &RenderOptions {
            viewport,
            no_network: true,
            ..RenderOptions::default()
        },
    )
    .expect("second wasm_min render");
    assert_eq!(first.png, second.png, "wasm_min PNG must be deterministic");

    let unscripted = render_url(
        &url,
        &RenderOptions {
            viewport,
            scripting: ScriptingMode::Disabled,
            no_network: true,
            ..RenderOptions::default()
        },
    )
    .expect("unscripted render");
    assert_ne!(
        first.png, unscripted.png,
        "executed WASM script must visibly change rendered pixels from PENDING to WASM=42"
    );
}
