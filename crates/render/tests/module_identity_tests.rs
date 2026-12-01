//! Module identity across top-level module scripts (ECMA-262 §16.2.1.6).
//!
//! A realm has exactly one Module Record per resolved URL, so a dependency imported by two
//! `<script type="module">` elements is evaluated once and its module-level singletons are
//! shared. React 19 keeps its hook dispatcher in such a singleton (`ReactSharedInternals`),
//! and when `react-dom-client` and `react-core` end up holding different evaluations of it
//! `ReactSharedInternals.H` reads `null` mid-render, the throw becomes
//! `react.dev/errors/423` and the whole root is client-rendered. That was the blank
//! `https://github.com/` render: the SSR tree was discarded, not styled.
//!
//! The fixture reproduces the site's script topology offline (renderer first, components
//! second, both importing one shared module) and records the failure as observable text.

#![cfg(feature = "js")]

use std::path::{Path, PathBuf};

use megi_render::{RenderOptions, RenderOutput, Viewport, render_url};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .join("tests/fixtures/render")
}

fn fixture_url(name: &str) -> String {
    format!(
        "file://{}",
        fixture_dir()
            .join(name)
            .display()
            .to_string()
            .replace(' ', "%20")
    )
}

fn options() -> RenderOptions {
    RenderOptions {
        viewport: Viewport::new(640, 480).expect("viewport"),
        ..RenderOptions::default()
    }
}

fn render_fixture(name: &str) -> RenderOutput {
    render_url(&fixture_url(name), &options())
        .unwrap_or_else(|error| panic!("render fixture {name}: {error}"))
}

fn text_of(output: &RenderOutput, id: &str) -> String {
    let document = &output.document;
    let node = document
        .descendants(document.root())
        .find(|node_id| {
            document
                .node(*node_id)
                .as_element()
                .and_then(|element| element.get_attribute("id"))
                == Some(id)
        })
        .unwrap_or_else(|| panic!("fixture element #{id} missing"));
    document.text_content(node)
}

#[test]
fn shared_module_state_is_visible_to_every_top_level_script() {
    let output = render_fixture("module_identity.html");
    assert_eq!(
        output.stats.scripts_failed, 0,
        "{:?}",
        output.stats.warnings
    );
    assert_eq!(output.stats.console_errors, 0, "{:?}", output.stats.console);
    assert_eq!(
        text_of(&output, "result"),
        "ok:loads=1:reused=true",
        "the shared module was evaluated once per script, so the dispatcher installed by \
         the renderer was invisible to the components"
    );
}
