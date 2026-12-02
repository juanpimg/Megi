//! Forced synchronous layout for the measurement APIs (CSSOM View §3.3).
//!
//! A library that inserts a node and measures it in the same task — DataTables computes its
//! column widths exactly that way — must see the element it just created. A provider that
//! answers from a snapshot taken before scripting measured zero for every such node, so
//! every measurement-driven widget collapsed.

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

fn render(name: &str) -> megi_render::RenderOutput {
    let path = fixture(name);
    let options = RenderOptions {
        viewport: Viewport::new(600, 300).expect("viewport"),
        scripting: ScriptingMode::Enabled,
        no_network: true,
        ..RenderOptions::default()
    };
    render_url(&format!("file://{}", path.display()), &options).expect("render")
}

#[test]
fn an_element_inserted_and_measured_in_one_task_has_geometry() {
    let output = render("forced_layout_measurement.html");
    assert_eq!(
        text_of(&output, "box"),
        "250x30",
        "an inserted node must be measurable in the same task: {:#?}",
        output.stats.warnings
    );
    assert_eq!(
        text_of(&output, "late"),
        "180",
        "a second inserted node is measurable as well: {:#?}",
        output.stats.warnings
    );
    assert_eq!(
        text_of(&output, "style"),
        "137>91",
        "a style change is visible to the next measurement: {:#?}",
        output.stats.warnings
    );
}
