//! A script inserted from a lifecycle listener runs with the realm's document installed.
//!
//! The pipeline captures the document after the lifecycle events so the caller owns it,
//! and then drains the scripts those listeners inserted (WHATWG HTML §4.12.1). The drain
//! used to run against the emptied placeholder the capture leaves behind, so every late
//! bundle saw `document.body` and `document.head` as null: MediaWiki's `addScript` died on
//! `document.head.appendChild` and Wikipedia lost its gadget bootstrap.

#![cfg(feature = "js")]

use std::path::PathBuf;

use megi_render::{RenderOptions, ScriptingMode, Viewport, render_url};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|path| path.parent())
        .expect("workspace root")
        .join("tests/fixtures/render")
        .join(name)
}

#[test]
fn a_script_inserted_from_load_runs_with_the_document_installed() {
    let path = fixture("late_inserted_script.html");
    let options = RenderOptions {
        viewport: Viewport::new(400, 200).expect("viewport"),
        scripting: ScriptingMode::Enabled,
        no_network: true,
        ..RenderOptions::default()
    };
    let output = render_url(&format!("file://{}", path.display()), &options).expect("render");
    let document = &output.document;
    let text = document
        .get_element_by_id("out")
        .map(|node| document.text_content(node))
        .unwrap_or_default();
    assert_eq!(
        text, "body:BODY head:HEAD",
        "warnings: {:?}",
        output.stats.warnings
    );
}
