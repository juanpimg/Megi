//! Script-inserted `<script>` elements (WHATWG HTML §4.12.1, "prepare the script element").
//!
//! The parser runs the scripts it parses. A `<script>` *created by script* is run by the
//! insertion steps instead, and modern bundles load almost everything that way (chunk
//! loaders, consent managers, `jQuery.getScript`). An engine that parses but never prepares
//! them renders the server HTML and silently drops every later feature — no exception, no
//! warning, just a page that stops after the first paint.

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

fn text_of(output: &megi_render::RenderOutput, id: &str) -> String {
    let document = &output.document;
    document
        .get_element_by_id(id)
        .map(|node| document.text_content(node))
        .unwrap_or_default()
}

#[test]
fn scripts_inserted_by_a_script_run_and_chain() {
    let path = fixture("dynamic_script_insertion.html");
    let options = RenderOptions {
        viewport: Viewport::new(400, 200).expect("viewport"),
        scripting: ScriptingMode::Enabled,
        no_network: true,
        ..RenderOptions::default()
    };
    let output = render_url(&format!("file://{}", path.display()), &options).expect("render");

    // Inline script-inserted script.
    assert_eq!(
        text_of(&output, "inline"),
        "inline",
        "an inserted inline script runs: {:#?}",
        output.stats.warnings
    );
    // External script-inserted script, fetched under the local-file policy.
    assert_eq!(
        text_of(&output, "external"),
        "external",
        "an inserted <script src> is fetched and run: {:#?}",
        output.stats.warnings
    );
    // `document.currentScript` is the inserted element while it runs.
    assert_eq!(
        text_of(&output, "current"),
        "SCRIPT",
        "document.currentScript is the inserted element"
    );
    // The child script inserts its own script: the queue keeps draining.
    assert_eq!(
        text_of(&output, "chained"),
        "chained",
        "a script inserted by an inserted script still runs"
    );
    // `nomodule` is the fallback for engines without module support; this one has it.
    assert_eq!(
        text_of(&output, "removed"),
        "-",
        "a nomodule script is never run"
    );
}
