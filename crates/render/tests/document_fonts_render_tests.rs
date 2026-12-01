//! `document.fonts` inside the render script stage.
//!
//! The measured shape of a real page (github.com's intro bundle): an `async` initialiser
//! awaits `document.fonts.ready` and only then starts its timeline. When `document.fonts`
//! did not exist the `await` threw `TypeError` inside the async function, the rejection was
//! unobserved and every statement after the await never ran, so elements stayed at
//! `opacity: 0`.
//!
//! CSS Font Loading §3.4: "the callbacks passed to the `ready` promise will always get
//! called, even when no font loads occur". §3.1: a font source with no entries is legal, so
//! the await resolves with no network and no font provider installed. The microtask
//! checkpoint between scripts is WHATWG HTML §8.1.7.1.

#![cfg(feature = "js")]

use std::path::PathBuf;

use megi_render::{RenderOptions, ScriptingMode, Viewport};

fn fixture_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("megi-fonts-{}-{name}", std::process::id()));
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
        // No font provider is injected here: the set must still be present and `ready` must
        // still fulfil, which is the whole point of the honest empty set (§3.1).
        no_network: true,
        ..RenderOptions::default()
    };
    megi_render::render_url(&format!("file://{}", document.display()), &options).expect("render")
}

#[test]
fn awaiting_document_fonts_ready_keeps_the_script_running() {
    let dir = fixture_dir("ready");
    let html = "<!DOCTYPE html><body>\
         <div id=\"hero\" style=\"opacity:0\">hero</div>\
         <script>\
           (async function () {\
             await document.fonts.ready;\
             document.body.setAttribute('data-ready', '1');\
             document.getElementById('hero').style.opacity = '1';\
           })();\
         </script></body>";
    let output = render_file(html, &dir);
    assert_eq!(
        body_attribute(&output, "data-ready").as_deref(),
        Some("1"),
        "the await after document.fonts.ready never resumed; warnings: {:?}",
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
fn document_fonts_reports_the_honest_empty_set() {
    let dir = fixture_dir("status");
    // §3.4/§3.1: `status` is "loaded" and `ready` is already fulfilled when there is nothing
    // to load, so a second await must also resume — a page can chain font waits.
    let html = "<!DOCTYPE html><body>\
         <script>\
           (async function () {\
             await document.fonts.ready;\
             await document.fonts.ready;\
             var report = [typeof document.fonts, document.fonts.status,\
                           document.fonts.size, document.fonts.check('16px Nope')].join('|');\
             document.body.setAttribute('data-fonts', report);\
           })();\
         </script></body>";
    let output = render_file(html, &dir);
    assert_eq!(
        body_attribute(&output, "data-fonts").as_deref(),
        Some("object|loaded|0|true"),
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
