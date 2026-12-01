//! E2E regression for the module preprocessor on bundler-shaped sources: a bundled module puts
//! several statements on one line, and a template literal inside that line spans lines
//! (Terser/Webpack output). The preprocessor must still lift the `import`/`export` declarations
//! and evaluate the rest, instead of merging them into the previous statement.
//!
//! WHATWG HTML §13.2.6.4.7 (module scripts) and ECMA-262 §16.2.1.5 (`import` declarations) /
//! §16.2.3 (`export` declarations). No network: every fixture is local.

#![cfg(feature = "js")]

use std::path::PathBuf;

use megi_render::{RenderOptions, ScriptingMode, Viewport};

fn fixture_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("megi-esm-spans-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn body_attribute(output: &megi_render::RenderOutput, name: &str) -> Option<String> {
    let document = &output.document;
    let body = document.body()?;
    document
        .try_node(body)
        .and_then(|node| node.as_element())
        .and_then(|element| element.get_attribute(name).map(str::to_owned))
}

fn render_file(html: &str, dir: &std::path::Path) -> megi_render::RenderOutput {
    let document = dir.join("index.html");
    std::fs::write(&document, html).expect("write document");
    let options = RenderOptions {
        viewport: Viewport::new(320, 200).expect("viewport"),
        scripting: ScriptingMode::Enabled,
        no_network: true,
        ..RenderOptions::default()
    };
    megi_render::render_url(&format!("file://{}", document.display()), &options).expect("render")
}

/// Padding that makes the module line long, the way a bundle does (`var a = <long literal>`).
fn long_literal() -> String {
    format!("'{}'", "abcdefghij".repeat(400))
}

#[test]
fn minified_import_after_a_multiline_template_evaluates() {
    // Webpack shape: the last statement of a 5 KB line is `import{...}from"./dep.js"`, and the
    // template literal that precedes it closes on that same line.
    let dir = fixture_dir("import");
    std::fs::write(dir.join("dep.js"), "export const tag = 'dep-loaded';\n").expect("write dep");
    let html = format!(
        "<!DOCTYPE html><body><script type=\"module\">\
         var pad={pad};var text=`line one\nline two`;import{{tag as t}}from\"./dep.js\";\
         document.body.setAttribute('data-tag', t);</script></body>",
        pad = long_literal()
    );
    let output = render_file(&html, &dir);
    assert_eq!(
        body_attribute(&output, "data-tag").as_deref(),
        Some("dep-loaded"),
        "warnings: {:?}",
        output.stats.warnings
    );
    assert_eq!(
        output.stats.scripts_failed, 0,
        "warnings: {:?}",
        output.stats.warnings
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn minified_export_after_a_multiline_template_evaluates() {
    let dir = fixture_dir("export");
    let html = format!(
        "<!DOCTYPE html><body><script type=\"module\">\
         var pad={pad};var text=`a\nb`;export const value='export-ok';\
         document.body.setAttribute('data-value', value);</script></body>",
        pad = long_literal()
    );
    let output = render_file(&html, &dir);
    assert_eq!(
        body_attribute(&output, "data-value").as_deref(),
        Some("export-ok"),
        "warnings: {:?}",
        output.stats.warnings
    );
    assert_eq!(
        output.stats.scripts_failed, 0,
        "warnings: {:?}",
        output.stats.warnings
    );
    let _ = std::fs::remove_dir_all(&dir);
}
